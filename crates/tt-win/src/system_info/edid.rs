//! The model name and size from a monitor's EDID. The block also holds the monitor's serial
//! number (bytes 12 to 15 and a text descriptor), which is never looked at.

const BLOCK: usize = 128;
const MAGIC: [u8; 8] = [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0];
const DESCRIPTORS: [usize; 4] = [54, 72, 90, 108];
const DESCRIPTOR: usize = 18;
/// The descriptor that holds the model name.
const NAME_TAG: u8 = 0xFC;
const MM_PER_INCH: f32 = 25.4;

#[derive(Debug, Default, PartialEq)]
pub(super) struct Edid {
    pub(super) name: Option<String>,
    /// The diagonal, rounded to a tenth.
    pub(super) size_inches: Option<f32>,
}

pub(super) fn parse(raw: &[u8]) -> Option<Edid> {
    let block = raw.get(..BLOCK).filter(|b| b.starts_with(&MAGIC))?;
    Some(Edid {
        name: DESCRIPTORS
            .iter()
            .find_map(|&at| name(&block[at..at + DESCRIPTOR])),
        size_inches: size(block),
    })
}

fn name(descriptor: &[u8]) -> Option<String> {
    if descriptor[..3] != [0, 0, 0] || descriptor[3] != NAME_TAG {
        return None;
    }
    let text: String = descriptor[5..]
        .iter()
        .take_while(|&&b| b != b'\n' && b != 0)
        .filter(|b| b.is_ascii_graphic() || **b == b' ')
        .map(|&b| char::from(b))
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The millimetres of the preferred timing where they agree with the whole centimetres of the
/// header (some monitors put an aspect ratio there), else the centimetres.
fn size(block: &[u8]) -> Option<f32> {
    let (width_cm, height_cm) = (u32::from(block[21]), u32::from(block[22]));
    if width_cm == 0 || height_cm == 0 {
        return None;
    }
    let timing = &block[DESCRIPTORS[0]..DESCRIPTORS[0] + DESCRIPTOR];
    let width = u32::from(timing[12]) | u32::from(timing[14] >> 4) << 8;
    let height = u32::from(timing[13]) | u32::from(timing[14] & 0x0F) << 8;
    let detailed = timing[..2] != [0, 0]
        && width.abs_diff(width_cm * 10) <= 10
        && height.abs_diff(height_cm * 10) <= 10;
    let (width, height) = if detailed {
        (width, height)
    } else {
        (width_cm * 10, height_cm * 10)
    };
    let inches = (width as f32).hypot(height as f32) / MM_PER_INCH;
    Some((inches * 10.0).round() / 10.0)
}

#[cfg(test)]
mod tests;
