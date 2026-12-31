//! The options of curl: which take a value, and which of them are brought over.

use super::LeftOut;

/// Every long option that takes a value, from curl's `tool_listhelp.c`.
const WITH_VALUE: &str = "abstract-unix-socket alt-svc aws-sigv4 cacert capath cert cert-type \
ciphers config connect-timeout connect-to continue-at cookie cookie-jar create-file-mode crlfile \
curves data data-ascii data-binary data-raw data-urlencode delegation dns-interface \
dns-ipv4-addr dns-ipv6-addr dns-servers doh-url dump-header ech egd-file engine etag-compare \
etag-save expect100-timeout form form-string ftp-account ftp-alternative-to-user ftp-method \
ftp-port ftp-ssl-ccc-mode happy-eyeballs-timeout-ms haproxy-clientip header help hostpubmd5 \
hostpubsha256 hsts httpsig-algo httpsig-headers httpsig-key httpsig-keyid interface ip-tos \
ipfs-gateway json keepalive-cnt keepalive-time key key-type knownhosts krb libcurl limit-rate \
local-port login-options mail-auth mail-from mail-rcpt max-filesize max-redirs max-time \
netrc-file noproxy oauth2-bearer output output-dir parallel-max parallel-max-host pass \
pinnedpubkey preproxy proto proto-default proto-redir proxy proxy-cacert proxy-capath \
proxy-cert proxy-cert-type proxy-ciphers proxy-crlfile proxy-header proxy-key proxy-key-type \
proxy-pass proxy-pinnedpubkey proxy-service-name proxy-tls13-ciphers proxy-tlsauthtype \
proxy-tlspassword proxy-tlsuser proxy-user proxy1.0 pubkey quote random-file range rate referer \
request request-target resolve retry retry-delay retry-max-time sasl-authzid service-name \
sigalgs socks4 socks4a socks5 socks5-gssapi-service socks5-hostname speed-limit speed-time \
ssl-sessions stderr telnet-option tftp-blksize time-cond tls-max tls13-ciphers tlsauthtype \
tlspassword tlsuser trace trace-ascii trace-config unix-socket upload-file upload-flags url \
url-query user user-agent variable vlan-priority write-out";

/// Every long option without a value.
const WITHOUT_VALUE: &str = "anyauth append basic ca-native cert-status compressed \
compressed-ssh create-dirs crlf digest disable disable-eprt disable-epsv \
disallow-username-in-url doh-cert-status doh-insecure dump-ca-embed fail fail-early \
fail-with-body false-start follow form-escape ftp-create-dirs ftp-pasv ftp-pret \
ftp-skip-pasv-ip ftp-ssl-ccc ftp-ssl-control get globoff haproxy-protocol head http0.9 http1.0 \
http1.1 http2 http2-prior-knowledge http3 http3-only ignore-content-length insecure ipv4 ipv6 \
junk-session-cookies location location-trusted mail-rcpt-allowfails manual metalink mptcp \
negotiate netrc netrc-optional next no-alpn no-buffer no-clobber no-keepalive no-npn \
no-progress-meter no-sessionid ntlm ntlm-wb out-null parallel parallel-immediate path-as-is \
post301 post302 post303 progress-bar proxy-anyauth proxy-basic proxy-ca-native proxy-digest \
proxy-http2 proxy-http3 proxy-insecure proxy-negotiate proxy-ntlm proxy-ssl-allow-beast \
proxy-ssl-auto-client-cert proxy-tlsv1 proxytunnel raw remote-header-name remote-name \
remote-name-all remote-time remove-on-error sasl-ir show-error show-headers silent \
skip-existing socks5-basic socks5-gssapi socks5-gssapi-nec ssl ssl-allow-beast \
ssl-auto-client-cert ssl-no-revoke ssl-reqd ssl-revoke-best-effort sslv2 sslv3 styled-output \
suppress-connect-headers tcp-fastopen tcp-nodelay tftp-no-options tls-earlydata tlsv1 tlsv1.0 \
tlsv1.1 tlsv1.2 tlsv1.3 tr-encoding trace-ids trace-time use-ascii verbose version xattr";

/// Short options and their long names.
const SHORT: [(char, &str); 49] = [
    ('A', "user-agent"),
    ('b', "cookie"),
    ('c', "cookie-jar"),
    ('C', "continue-at"),
    ('d', "data"),
    ('D', "dump-header"),
    ('e', "referer"),
    ('E', "cert"),
    ('F', "form"),
    ('H', "header"),
    ('h', "help"),
    ('K', "config"),
    ('m', "max-time"),
    ('o', "output"),
    ('P', "ftp-port"),
    ('Q', "quote"),
    ('r', "range"),
    ('t', "telnet-option"),
    ('T', "upload-file"),
    ('u', "user"),
    ('U', "proxy-user"),
    ('w', "write-out"),
    ('x', "proxy"),
    ('X', "request"),
    ('y', "speed-time"),
    ('Y', "speed-limit"),
    ('z', "time-cond"),
    ('a', "append"),
    ('f', "fail"),
    ('g', "globoff"),
    ('G', "get"),
    ('i', "show-headers"),
    ('I', "head"),
    ('j', "junk-session-cookies"),
    ('k', "insecure"),
    ('L', "location"),
    ('n', "netrc"),
    ('N', "no-buffer"),
    ('O', "remote-name"),
    ('p', "proxytunnel"),
    ('q', "disable"),
    ('R', "remote-time"),
    ('s', "silent"),
    ('S', "show-error"),
    ('v', "verbose"),
    ('Z', "parallel"),
    ('4', "ipv4"),
    ('6', "ipv6"),
    (':', "next"),
];

/// One `-d` and its relatives, in order.
pub(super) enum Data {
    Text(String),
    /// `@file`: the path.
    File(String),
}

#[derive(Default)]
pub(super) struct Command {
    pub url: Option<String>,
    pub method: Option<String>,
    pub headers: Vec<String>,
    pub data: Vec<Data>,
    pub json: bool,
    pub form: Vec<(bool, String)>,
    pub url_query: Vec<String>,
    pub user: Option<String>,
    pub bearer: Option<String>,
    pub aws: Option<String>,
    pub user_agent: Option<String>,
    pub referer: Option<String>,
    pub cookies: Vec<String>,
    pub digest: bool,
    pub get: bool,
    pub head: bool,
    pub follow: bool,
    pub insecure: bool,
    pub http11: bool,
}

struct Positional {
    text: String,
    /// It follows an unknown option and may be that option's value.
    doubtful: bool,
}

pub(super) fn read(arguments: &[String], left_out: &mut Vec<LeftOut>) -> Command {
    let mut command = Command::default();
    let mut positional = Vec::new();
    let mut arguments = arguments.iter();
    let mut after_unknown = false;
    let mut options = true;
    while let Some(argument) = arguments.next() {
        let doubtful = std::mem::take(&mut after_unknown);
        if options && argument == "--" {
            options = false;
        } else if options && argument.len() > 2 && argument.starts_with("--") {
            let (name, attached) = match argument[2..].split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (&argument[2..], None),
            };
            if has(WITH_VALUE, name) {
                match attached.or_else(|| arguments.next().cloned()) {
                    Some(value) => command.set(name, value, left_out),
                    None => left_out.push(LeftOut::MissingValue(format!("--{name}"))),
                }
            } else if has(WITHOUT_VALUE, name) {
                if name == "next" {
                    left_out.push(LeftOut::Option("--next".to_owned()));
                    break;
                }
                command.flag(name, left_out);
            } else {
                after_unknown = attached.is_none();
                left_out.push(LeftOut::Option(format!("--{name}")));
            }
        } else if options && argument.len() > 1 && argument.starts_with('-') {
            after_unknown = command.short(&argument[1..], &mut arguments, left_out);
        } else {
            positional.push(Positional {
                text: argument.clone(),
                doubtful,
            });
        }
    }
    command.choose_url(positional, left_out);
    command
}

fn has(list: &str, name: &str) -> bool {
    list.split_ascii_whitespace().any(|known| known == name)
}

impl Command {
    /// A bundle such as `-skXPOST`. Returns whether an unknown letter ended it.
    fn short(
        &mut self,
        bundle: &str,
        arguments: &mut std::slice::Iter<String>,
        left_out: &mut Vec<LeftOut>,
    ) -> bool {
        for (at, letter) in bundle.char_indices() {
            let Some((_, name)) = SHORT.iter().find(|(short, _)| *short == letter) else {
                left_out.push(LeftOut::Option(format!("-{letter}")));
                return true;
            };
            if has(WITH_VALUE, name) {
                let rest = &bundle[at + letter.len_utf8()..];
                let value = match rest {
                    "" => arguments.next().cloned(),
                    rest => Some(rest.to_owned()),
                };
                match value {
                    Some(value) => self.set(name, value, left_out),
                    None => left_out.push(LeftOut::MissingValue(format!("-{letter}"))),
                }
                break;
            }
            self.flag(name, left_out);
        }
        false
    }

    fn flag(&mut self, name: &str, left_out: &mut Vec<LeftOut>) {
        match name {
            "get" => self.get = true,
            "head" => self.head = true,
            "location" => self.follow = true,
            "insecure" => self.insecure = true,
            "digest" => self.digest = true,
            "http1.1" => self.http11 = true,
            // TinyToys always asks for compression and never expands a URL pattern.
            "compressed" | "globoff" => {}
            _ => left_out.push(LeftOut::Option(format!("--{name}"))),
        }
    }

    fn set(&mut self, name: &str, value: String, left_out: &mut Vec<LeftOut>) {
        match name {
            "url" if value.starts_with('@') => left_out.push(LeftOut::File(value[1..].to_owned())),
            "url" if self.url.is_none() => self.url = Some(value),
            "url" => left_out.push(LeftOut::ExtraUrls(1)),
            "request" => self.method = Some(value),
            "header" => match value.strip_prefix('@') {
                Some(file) => left_out.push(LeftOut::File(file.to_owned())),
                None => self.headers.push(value),
            },
            "data" | "data-ascii" | "data-binary" => {
                self.data.push(match value.strip_prefix('@') {
                    Some(file) => Data::File(file.to_owned()),
                    None => Data::Text(value),
                })
            }
            "data-raw" => self.data.push(Data::Text(value)),
            "data-urlencode" => match super::body::urlencode(&value) {
                Ok(text) => self.data.push(Data::Text(text)),
                Err(file) => left_out.push(LeftOut::File(file)),
            },
            "json" => {
                self.json = true;
                self.data.push(match value.strip_prefix('@') {
                    Some(file) => Data::File(file.to_owned()),
                    None => Data::Text(value),
                });
            }
            "url-query" => match value.strip_prefix('+') {
                Some(as_is) => self.url_query.push(as_is.to_owned()),
                None => match super::body::urlencode(&value) {
                    Ok(text) => self.url_query.push(text),
                    Err(file) => left_out.push(LeftOut::File(file)),
                },
            },
            "form" => self.form.push((false, value)),
            "form-string" => self.form.push((true, value)),
            "user" => self.user = Some(value),
            "oauth2-bearer" => self.bearer = Some(value),
            "aws-sigv4" => self.aws = Some(value),
            "user-agent" => self.user_agent = Some(value),
            "referer" => self.referer = Some(value),
            // Without `=` it names a cookie file.
            "cookie" if value.contains('=') => self.cookies.push(value),
            "cookie" => left_out.push(LeftOut::File(value)),
            _ => left_out.push(LeftOut::Option(format!("--{name}"))),
        }
    }

    fn choose_url(&mut self, positional: Vec<Positional>, left_out: &mut Vec<LeftOut>) {
        let mut extra = 0;
        let (sure, doubtful): (Vec<_>, Vec<_>) =
            positional.into_iter().partition(|word| !word.doubtful);
        for word in sure {
            if self.url.is_none() {
                self.url = Some(word.text);
            } else {
                extra += 1;
            }
        }
        for word in doubtful {
            if self.url.is_none() && word.text.contains("://") {
                self.url = Some(word.text);
            } else {
                left_out.push(LeftOut::UnknownValue);
            }
        }
        if extra > 0 {
            left_out.push(LeftOut::ExtraUrls(extra));
        }
    }
}
