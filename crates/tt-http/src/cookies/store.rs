//! The jars, what goes into a `Cookie` header, and the bytes of `cookies.bin`.

use serde::{Deserialize, Serialize};

use super::parse::{Target, domain_match, parse};
use super::{Cookie, MAX_COOKIE, MAX_PER_DOMAIN, MAX_PER_JAR};
use crate::assemble::Url;
use crate::store::trust::CollectionKey;

const VERSION: u32 = 1;
/// Further cookies stay out of a `Cookie` header longer than this.
const MAX_SENT: usize = 64 * 1024;

/// Which jar.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum JarKey {
    /// All unsaved requests.
    Unsaved,
    Collection {
        key: CollectionKey,
        /// Stem of the environment's file, `""` for none.
        environment: String,
    },
}

#[derive(Clone, Serialize, Deserialize)]
struct Jar {
    key: JarKey,
    cookies: Vec<Cookie>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    jars: Vec<Jar>,
}

/// Every jar. [`Jars::encode`] is what `LocalStore::save_cookies` encrypts.
#[derive(Clone, Default)]
pub struct Jars {
    jars: Vec<Jar>,
    /// Raised when a cookie is added or removed, so that positions read before are stale. Not
    /// stored.
    generation: u64,
}

impl std::fmt::Debug for Jars {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Jars(..)")
    }
}

fn same_place(a: &Cookie, b: &Cookie) -> bool {
    a.name == b.name && a.domain == b.domain && a.host_only == b.host_only && a.path == b.path
}

pub(super) fn path_match(path: &str, cookie: &str) -> bool {
    path.strip_prefix(cookie)
        .is_some_and(|rest| rest.is_empty() || cookie.ends_with('/') || rest.starts_with('/'))
}

/// An insecure response must not replace or shadow a secure cookie.
fn shadows_secure(cookies: &[Cookie], new: &Cookie) -> bool {
    cookies.iter().any(|old| {
        old.secure
            && old.name == new.name
            && (domain_match(&old.domain, &new.domain) || domain_match(&new.domain, &old.domain))
            && path_match(&new.path, &old.path)
    })
}

impl Jars {
    fn jar(&self, key: &JarKey) -> Option<&Jar> {
        self.jars.iter().find(|jar| jar.key == *key)
    }

    /// Takes one `Set-Cookie` value of a response from `url`. Call it for every hop. Returns
    /// whether the jars changed.
    pub fn store(&mut self, key: &JarKey, url: &Url, set_cookie: &str, now: i64) -> bool {
        let Some(cookie) = parse(url, set_cookie, now) else {
            return false;
        };
        let insecure = !Target::of(url).secure;
        self.insert(key, cookie, insecure, now)
    }

    /// Adds a cookie the user entered or pasted; one in the same place is replaced.
    pub fn put(&mut self, key: &JarKey, cookie: Cookie, now: i64) -> bool {
        self.insert(key, cookie, false, now)
    }

    fn insert(&mut self, key: &JarKey, mut cookie: Cookie, insecure: bool, now: i64) -> bool {
        self.generation += 1;
        let at = match self.jars.iter().position(|jar| jar.key == *key) {
            Some(at) => at,
            None => {
                self.jars.push(Jar {
                    key: key.clone(),
                    cookies: Vec::new(),
                });
                self.jars.len() - 1
            }
        };
        let cookies = &mut self.jars[at].cookies;
        cookies.retain(|old| !old.is_expired(now));
        if !cookie.secure && insecure && shadows_secure(cookies, &cookie) {
            return false;
        }
        let old = cookies.iter().position(|old| same_place(old, &cookie));
        let removed = old.map(|old| cookies.remove(old));
        if cookie.is_expired(now) {
            return removed.is_some();
        }
        if let Some(old) = &removed {
            cookie.created = old.created;
        }
        let domain = cookie.domain.clone();
        cookies.push(cookie);
        if cookies.iter().filter(|c| c.domain == domain).count() > MAX_PER_DOMAIN {
            evict(cookies, |c| c.domain == domain);
        }
        if cookies.len() > MAX_PER_JAR {
            evict(cookies, |_| true);
        }
        true
    }

    /// The `Cookie` value for a request: longer paths first, then older cookies.
    pub fn header(&self, key: &JarKey, url: &Url, now: i64) -> Option<String> {
        let mut found: Vec<&Cookie> = self
            .jar(key)?
            .cookies
            .iter()
            .filter(|c| c.sent_to(url, now))
            .collect();
        found.sort_by_key(|c| (std::cmp::Reverse(c.path.len()), c.created));
        let mut header = String::new();
        for cookie in found {
            let equals = if cookie.name.is_empty() { "" } else { "=" };
            let pair = format!("{}{equals}{}", cookie.name, cookie.value);
            if header.len() + pair.len() + 2 > MAX_SENT {
                break;
            }
            if !header.is_empty() {
                header.push_str("; ");
            }
            header.push_str(&pair);
        }
        Some(header).filter(|header| !header.is_empty())
    }

    /// The unexpired cookies of a jar, for the Cookies tab.
    pub fn cookies(&self, key: &JarKey, now: i64) -> Vec<&Cookie> {
        self.jar(key)
            .map(|jar| jar.cookies.iter().filter(|c| !c.is_expired(now)).collect())
            .unwrap_or_default()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The unexpired cookies of a jar with their positions, which hold until `generation`
    /// changes.
    pub fn entries(&self, key: &JarKey, now: i64) -> Vec<(usize, &Cookie)> {
        self.jar(key)
            .map(|jar| {
                let all = jar.cookies.iter().enumerate();
                all.filter(|(_, c)| !c.is_expired(now)).collect()
            })
            .unwrap_or_default()
    }

    /// Whether `put` would replace one.
    pub fn holds(&self, key: &JarKey, cookie: &Cookie) -> bool {
        self.jar(key)
            .is_some_and(|jar| jar.cookies.iter().any(|old| same_place(old, cookie)))
    }

    /// Adds without replacing one of the same place, for a row being typed: its name may match
    /// another's on the way. `false` when the jar is full. `dedupe` settles it afterwards.
    pub fn append(&mut self, key: &JarKey, cookie: Cookie) -> bool {
        if cookie.name.len() + cookie.value.len() > MAX_COOKIE {
            return false;
        }
        if !self.jars.iter().any(|jar| jar.key == *key) {
            self.jars.push(Jar {
                key: key.clone(),
                cookies: Vec::new(),
            });
        }
        let jar = self.jars.iter_mut().find(|jar| jar.key == *key);
        let Some(jar) = jar.filter(|jar| jar.cookies.len() < MAX_PER_JAR) else {
            return false;
        };
        jar.cookies.push(cookie);
        self.generation += 1;
        true
    }

    /// Of cookies in one place the one added last stays, and none without name and value.
    pub fn dedupe(&mut self, key: &JarKey) -> bool {
        let Some(jar) = self.jars.iter_mut().find(|jar| jar.key == *key) else {
            return false;
        };
        let before = jar.cookies.len();
        let mut kept: Vec<Cookie> = Vec::with_capacity(before);
        for cookie in jar.cookies.drain(..).rev() {
            let empty = cookie.name.is_empty() && cookie.value.is_empty();
            if !empty && !kept.iter().any(|other| same_place(other, &cookie)) {
                kept.push(cookie);
            }
        }
        kept.reverse();
        jar.cookies = kept;
        let changed = jar.cookies.len() != before;
        self.generation += u64::from(changed);
        changed
    }

    /// Writes the cookie at a position of `entries`, as typed into the table. Refused above
    /// the size limit.
    pub fn edit(&mut self, key: &JarKey, at: usize, cookie: Cookie) -> bool {
        if cookie.name.len() + cookie.value.len() > MAX_COOKIE {
            return false;
        }
        let jar = self.jars.iter_mut().find(|jar| jar.key == *key);
        let Some(old) = jar.and_then(|jar| jar.cookies.get_mut(at)) else {
            return false;
        };
        *old = cookie;
        true
    }

    pub fn remove_at(&mut self, key: &JarKey, at: usize) {
        let jar = self.jars.iter_mut().find(|jar| jar.key == *key);
        if let Some(jar) = jar.filter(|jar| at < jar.cookies.len()) {
            jar.cookies.remove(at);
            self.generation += 1;
        }
    }

    /// `Delete cookie`: the one with the name, domain, path and kind of `cookie`.
    pub fn remove(&mut self, key: &JarKey, cookie: &Cookie) {
        self.generation += 1;
        for jar in self.jars.iter_mut().filter(|jar| jar.key == *key) {
            jar.cookies.retain(|c| !same_place(c, cookie));
        }
    }

    /// `Clear all for <environment>`.
    pub fn clear(&mut self, key: &JarKey) {
        self.generation += 1;
        self.jars.retain(|jar| jar.key != *key);
    }

    /// A shared environment was deleted: its jar goes in every collection.
    pub fn forget_environment(&mut self, id: &str) {
        self.jars.retain(
            |jar| !matches!(&jar.key, JarKey::Collection { environment, .. } if environment == id),
        );
    }

    /// An environment was renamed: its jar goes with it, replacing one left under the new name.
    pub fn renamed(&mut self, from: &JarKey, to: &JarKey) {
        if from == to || self.jar(from).is_none() {
            return;
        }
        self.clear(to);
        for jar in self.jars.iter_mut().filter(|jar| jar.key == *from) {
            jar.key = to.clone();
        }
    }

    pub fn encode(&self) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec(&Stored {
            version: VERSION,
            jars: self.jars.clone(),
        })
    }

    /// Empty bytes are no cookies. `None` for anything this version does not understand.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() {
            return Some(Self::default());
        }
        let stored: Stored = serde_json::from_slice(bytes).ok()?;
        if stored.version != VERSION {
            return None;
        }
        let mut jars = Self {
            jars: stored.jars,
            generation: 0,
        };
        for jar in &mut jars.jars {
            jar.cookies
                .retain(|c| c.name.len() + c.value.len() <= MAX_COOKIE);
            // Stored under a higher limit: the most recently set stay.
            if jar.cookies.len() > MAX_PER_JAR {
                jar.cookies.sort_by_key(|c| std::cmp::Reverse(c.updated));
                jar.cookies.truncate(MAX_PER_JAR);
            }
        }
        Some(jars)
    }
}

/// Drops the least recently set cookie that `among` picks.
fn evict(cookies: &mut Vec<Cookie>, among: impl Fn(&Cookie) -> bool) {
    let oldest = cookies
        .iter()
        .enumerate()
        .filter(|(_, c)| among(c))
        .min_by_key(|(_, c)| c.updated)
        .map(|(at, _)| at);
    if let Some(at) = oldest {
        cookies.remove(at);
    }
}
