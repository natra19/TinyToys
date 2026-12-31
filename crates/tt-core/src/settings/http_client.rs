//! `[http_client]`: defaults for new requests, history and the window. No URL, name, path of a
//! collection or secret is stored here.

use std::net::Ipv6Addr;
use std::ops::RangeInclusive;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

use super::values::ranged;
use crate::Hotkey;
use crate::hotkey::optional;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    #[default]
    System,
    None,
    Manual,
}

/// `[http_client]`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpClient {
    pub enabled: bool,
    #[serde(with = "optional")]
    pub open_hotkey: Option<Hotkey>,
    /// Where new collections go; empty means `Documents\TinyToys HTTP`.
    pub collections_folder: String,
    #[serde(deserialize_with = "timeout_seconds")]
    pub timeout_seconds: u16,
    pub follow_redirects: bool,
    pub proxy: ProxyMode,
    /// Used when `proxy` is `manual`; see [`HttpClient::takes_proxy_address`].
    #[serde(deserialize_with = "proxy_address")]
    pub proxy_address: String,
    pub history: bool,
    #[serde(deserialize_with = "history_entries")]
    pub history_entries: u16,
    pub history_bodies: bool,
    #[serde(deserialize_with = "window_width")]
    pub window_width: u16,
    #[serde(deserialize_with = "window_height")]
    pub window_height: u16,
    /// Share of the request part above the splitter, in percent.
    #[serde(deserialize_with = "split")]
    pub split: u8,
    pub sidebar: bool,
}

impl HttpClient {
    pub const TIMEOUT_SECONDS: RangeInclusive<u16> = 1..=3600;
    pub const HISTORY_ENTRIES: RangeInclusive<u16> = 50..=5000;
    /// Logical pixels; the smallest is the minimum window size.
    pub const WINDOW_WIDTH: RangeInclusive<u16> = 800..=u16::MAX;
    pub const WINDOW_HEIGHT: RangeInclusive<u16> = 520..=u16::MAX;
    /// Neither part can be dragged out of sight.
    pub const SPLIT: RangeInclusive<u8> = 10..=90;

    /// Whether `address` may be stored: empty (none yet), or what the transport takes as a
    /// manual proxy, `host:port` or `http://host:port` with an IPv6 host in brackets.
    /// Windows reads more in that place and would then go directly to the server, and a user
    /// name or password must not reach the settings file.
    pub fn takes_proxy_address(address: &str) -> bool {
        address.is_empty() || is_server_and_port(address)
    }
}

fn is_server_and_port(address: &str) -> bool {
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

fn proxy_address<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let address = String::deserialize(deserializer)?;
    if HttpClient::takes_proxy_address(&address) {
        Ok(address)
    } else {
        // never quoting it: it may hold a password
        Err(D::Error::custom("not a proxy address"))
    }
}

fn timeout_seconds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
    ranged(deserializer, HttpClient::TIMEOUT_SECONDS)
}

fn history_entries<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
    ranged(deserializer, HttpClient::HISTORY_ENTRIES)
}

fn window_width<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
    ranged(deserializer, HttpClient::WINDOW_WIDTH)
}

fn window_height<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
    ranged(deserializer, HttpClient::WINDOW_HEIGHT)
}

fn split<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    ranged(deserializer, HttpClient::SPLIT)
}

impl Default for HttpClient {
    fn default() -> Self {
        Self {
            enabled: true,
            open_hotkey: None,
            collections_folder: String::new(),
            timeout_seconds: 30,
            follow_redirects: true,
            proxy: ProxyMode::System,
            proxy_address: String::new(),
            history: true,
            history_entries: 500,
            history_bodies: false,
            window_width: 1100,
            window_height: 720,
            split: 50,
            sidebar: true,
        }
    }
}

#[cfg(test)]
mod tests;
