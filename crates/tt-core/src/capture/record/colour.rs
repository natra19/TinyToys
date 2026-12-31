//! The colour of the video: BT.709, studio range. The reference for the shaders.

/// Luma and the two chroma values of one sRGB colour.
pub fn yuv(red: u8, green: u8, blue: u8) -> (u8, u8, u8) {
    let [r, g, b] = [red, green, blue].map(|c| f32::from(c) / 255.0);
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let u = (b - y) / 1.8556;
    let v = (r - y) / 1.5748;
    let code = |value: f32| value.round().clamp(0.0, 255.0) as u8;
    (
        code(16.0 + 219.0 * y),
        code(128.0 + 224.0 * u),
        code(128.0 + 224.0 * v),
    )
}
