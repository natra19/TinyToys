//! `state.toml`: open collections and settings of requests that belong to this PC.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::net::Ipv6Addr;

use serde::{Deserialize, Serialize};

use crate::store::names::RelPath;
use crate::store::trust::CollectionKey;

const VERSION: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CollectionState {
    pub path: String,
    /// Stem of the environment file.
    pub environment: Option<String>,
    /// Relative paths of expanded folders.
    pub expanded: Vec<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalProxy {
    None,
    /// `[http://]host:port`; `state.toml` is plain, so nothing with a user name is taken.
    Manual(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("The proxy must be host:port.")]
pub struct InvalidProxy;

/// What the transport accepts (`tt_win::http`), and nothing that could hold a password.
fn is_plain_proxy(address: &str) -> bool {
    let server = match address.get(..7) {
        Some(scheme) if scheme.eq_ignore_ascii_case("http://") => &address[7..],
        _ => address,
    };
    let Some((host, port)) = server.rsplit_once(':') else {
        return false;
    };
    let host_is_plain = match host.strip_prefix('[') {
        Some(rest) => rest
            .strip_suffix(']')
            .is_some_and(|ip| ip.parse::<Ipv6Addr>().is_ok()),
        None => {
            !host.is_empty()
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
        }
    };
    host_is_plain
        && port.bytes().all(|b| b.is_ascii_digit())
        && port.parse::<u16>().is_ok_and(|port| port > 0)
}

/// Settings of a request, or of a level that requests inherit from, on this PC only.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RequestLocal {
    /// `None`: the proxy of the settings.
    pub proxy: Option<LocalProxy>,
    /// Origins for which certificates are not checked.
    pub certificate_off: BTreeSet<String>,
    /// Origin to certificate thumbprint.
    pub client_certificates: BTreeMap<String, String>,
}

impl std::fmt::Debug for RequestLocal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RequestLocal(..)")
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct CollectionLocal {
    collection: CollectionKey,
    #[serde(default)]
    requests: BTreeMap<String, RequestLocal>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    version: u32,
    /// The shared environment of requests that are not saved yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsaved_environment: Option<String>,
    /// The open collections, in the order of the sidebar.
    pub open: Vec<CollectionState>,
    local: Vec<CollectionLocal>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "State({} open)", self.open.len())
    }
}

impl State {
    fn requests(&self, key: &CollectionKey) -> Option<&BTreeMap<String, RequestLocal>> {
        self.local
            .iter()
            .find(|local| local.collection == *key)
            .map(|local| &local.requests)
    }

    /// The settings of the request or folder at `rel`.
    pub fn request_local(&self, key: &CollectionKey, rel: &RelPath) -> Option<&RequestLocal> {
        self.requests(key)?.get(&rel.to_string())
    }

    /// Settings that are all empty are dropped.
    pub fn set_request_local(
        &mut self,
        key: &CollectionKey,
        rel: &RelPath,
        local: RequestLocal,
    ) -> Result<(), InvalidProxy> {
        if let Some(LocalProxy::Manual(address)) = &local.proxy
            && !is_plain_proxy(address)
        {
            return Err(InvalidProxy);
        }
        let at = self
            .local
            .iter()
            .position(|local| local.collection == *key)
            .unwrap_or_else(|| {
                self.local.push(CollectionLocal {
                    collection: key.clone(),
                    requests: BTreeMap::new(),
                });
                self.local.len() - 1
            });
        let requests = &mut self.local[at].requests;
        if local == RequestLocal::default() {
            requests.remove(&rel.to_string());
        } else {
            requests.insert(rel.to_string(), local);
        }
        Ok(())
    }

    fn rekey(&mut self, key: &CollectionKey, change: impl Fn(RelPath) -> Option<RelPath>) {
        for local in self.local.iter_mut().filter(|l| l.collection == *key) {
            local.requests = std::mem::take(&mut local.requests)
                .into_iter()
                .filter_map(|(rel, settings)| {
                    let new = change(RelPath::parse(&rel)?)?;
                    Some((new.to_string(), settings))
                })
                .collect();
        }
    }

    /// TinyToys renamed or moved a request or folder.
    pub fn moved(&mut self, key: &CollectionKey, from: &RelPath, to: &RelPath) {
        self.rekey(key, |rel| Some(rel.moved(from, to).unwrap_or(rel)));
    }

    /// Drops the settings of `rel` and below; true if there were any.
    pub fn removed(&mut self, key: &CollectionKey, rel: &RelPath) -> bool {
        let count = |state: &Self| state.requests(key).map_or(0, BTreeMap::len);
        let before = count(self);
        self.rekey(key, |other| (!other.starts_with(rel)).then_some(other));
        count(self) != before
    }

    /// Settings `Certificate exceptions`, `Forget`.
    pub fn forget_certificate_exceptions(&mut self) {
        for local in &mut self.local {
            for settings in local.requests.values_mut() {
                settings.certificate_off.clear();
            }
        }
    }

    pub(super) fn encode(&self) -> io::Result<String> {
        let mut state = self.clone();
        state.version = VERSION;
        toml::to_string(&state).map_err(|_| io::ErrorKind::InvalidData.into())
    }

    pub(super) fn decode(bytes: &[u8]) -> Option<Self> {
        let state: Self = toml::from_str(std::str::from_utf8(bytes).ok()?).ok()?;
        (state.version == VERSION).then_some(state)
    }
}
