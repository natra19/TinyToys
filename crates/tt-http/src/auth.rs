//! Authentication that needs computing. Everything is pure except [`loopback`]; the clock and
//! the random bytes come from the caller.

pub mod digest;
pub mod loopback;
pub mod oauth;
pub mod sigv4;

/// Lower-case hexadecimal.
pub(crate) fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    bytes
        .iter()
        .flat_map(|byte| [HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]])
        .map(char::from)
        .collect()
}
