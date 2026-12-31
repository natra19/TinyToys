//! For a GIF: the captured pixels as BGRA, with the click rings, scaled later.

use tt_core::capture::gif::draw_rings;
use tt_core::capture::tone_map::tone_map;

use super::Render;
use crate::grab::GrabError;

pub(crate) struct Plain {
    size: (u32, u32),
    /// The frames are scRGB half floats with this SDR white level.
    sdr_white: Option<f32>,
}

impl Plain {
    pub(crate) fn bgra(size: (u32, u32)) -> Self {
        Self {
            size,
            sdr_white: None,
        }
    }

    pub(crate) fn hdr(size: (u32, u32), sdr_white: f32) -> Self {
        Self {
            size,
            sdr_white: Some(sdr_white),
        }
    }
}

impl Render for Plain {
    fn convert(&mut self, pixels: &[u8], rings: &[(i32, i32)]) -> Result<Vec<u8>, GrabError> {
        let (width, height) = self.size;
        let mut picture = match self.sdr_white {
            Some(white) => tone_map(width, height, pixels, white)
                .map_err(|_| GrabError::Memory)?
                .into_bgra(),
            None => {
                if pixels.len() != width as usize * height as usize * 4 {
                    return Err(GrabError::Empty);
                }
                pixels.to_vec()
            }
        };
        draw_rings(&mut picture, width, rings);
        Ok(picture)
    }
}
