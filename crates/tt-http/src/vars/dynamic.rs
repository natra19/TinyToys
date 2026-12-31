//! `{{$uuid}}` and the other values made at Send: one value per name per Send.

use jiff::Timestamp;

/// The dynamic values of one Send. Time and randomness come from the caller.
#[derive(Clone, Debug)]
pub struct Dynamic {
    uuid: String,
    timestamp: String,
    iso_timestamp: String,
    random_int: String,
}

impl Dynamic {
    /// `random` must be fresh random bytes for each Send.
    pub fn new(unix_millis: i64, random: [u8; 20]) -> Self {
        let mut id = [0; 16];
        id.copy_from_slice(&random[..16]);
        let number = u32::from_le_bytes([random[16], random[17], random[18], random[19]]);
        // Out of range only for a clock set beyond year 9999.
        let time = Timestamp::from_millisecond(unix_millis).unwrap_or(Timestamp::UNIX_EPOCH);
        Self {
            uuid: uuid_v4(id),
            timestamp: time.as_second().to_string(),
            iso_timestamp: format!("{time:.3}"),
            random_int: (number % 1001).to_string(),
        }
    }

    /// `name` without the `$`; `None` for an unknown one.
    pub(crate) fn value(&self, name: &str) -> Option<&str> {
        match name {
            "uuid" | "guid" => Some(&self.uuid),
            "timestamp" => Some(&self.timestamp),
            "isoTimestamp" => Some(&self.iso_timestamp),
            "randomInt" => Some(&self.random_int),
            _ => None,
        }
    }
}

/// RFC 9562, version 4.
fn uuid_v4(mut bytes: [u8; 16]) -> String {
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    bytes
        .iter()
        .enumerate()
        .map(|(at, byte)| {
            let dash = if matches!(at, 4 | 6 | 8 | 10) {
                "-"
            } else {
                ""
            };
            format!("{dash}{byte:02x}")
        })
        .collect()
}
