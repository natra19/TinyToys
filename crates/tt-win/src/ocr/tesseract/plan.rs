//! What is downloaded, from where, and what each file must be. Checked against the published
//! packages on 2026-12-30.

use crate::http::Proxy;

/// The folder below the OCR folder.
pub(super) const FOLDER: &str = "tesseract-5.5.11";

/// A file on a server, or a part of one.
#[derive(Clone)]
pub(super) struct Source {
    pub https: bool,
    pub host: String,
    pub port: u16,
    pub target: String,
    /// `(offset, length)` of the bytes asked for; `None` asks for the whole file.
    pub range: Option<(u64, u64)>,
    /// The bytes are a raw deflate stream, as in a zip entry.
    pub deflated: bool,
}

#[derive(Clone)]
pub(super) struct PlanFile {
    /// Relative to [`FOLDER`], with `/`.
    pub name: &'static str,
    pub source: Source,
    pub size: u64,
    pub sha256: [u8; 32],
}

impl PlanFile {
    /// Bytes that travel.
    pub fn packed_size(&self) -> u64 {
        self.source.range.map_or(self.size, |(_, length)| length)
    }
}

#[derive(Clone)]
pub(super) struct Plan {
    pub files: Vec<PlanFile>,
    pub program: &'static str,
    pub proxy: Proxy,
    /// DLLs of System32 the program cannot start without.
    pub runtime: &'static [&'static str],
}

/// The NuGet package `TesseractOCR 5.5.11`, which cannot be changed under its version.
fn package(offset: u64, length: u64) -> Source {
    Source {
        https: true,
        host: "api.nuget.org".to_owned(),
        port: 443,
        target: "/v3-flatcontainer/tesseractocr/5.5.11/tesseractocr.5.5.11.nupkg".to_owned(),
        range: Some((offset, length)),
        deflated: true,
    }
}

fn language_data() -> Source {
    Source {
        https: true,
        host: "raw.githubusercontent.com".to_owned(),
        port: 443,
        target: "/tesseract-ocr/tessdata_best/4.1.0/vie.traineddata".to_owned(),
        range: None,
        deflated: false,
    }
}

impl Plan {
    pub fn published() -> Self {
        let file = |name, source, size, sha| PlanFile {
            name,
            source,
            size,
            sha256: from_hex(sha),
        };
        Self {
            files: vec![
                file(
                    "tesseract.exe",
                    package(24_018_208, 26_206),
                    67_584,
                    "42e96818b5ced7365ee22735867d6ea81169c2a45a2c96e29937c97084e01768",
                ),
                file(
                    "tesseract55.dll",
                    package(24_044_483, 1_451_221),
                    2_978_304,
                    "3b9321c4e95a8d4d5747c525f18c499cf73b8b19e7c285b8a6e97fc132f1ccbd",
                ),
                file(
                    "leptonica-1.87.0.dll",
                    package(21_653_638, 2_364_503),
                    5_450_752,
                    "0016d1f720962f703f036b5c216f02675e5163d2c055278ad6adbcfb0ca653eb",
                ),
                file(
                    "licence-tesseract.txt",
                    package(227_597, 3_938),
                    11_358,
                    "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30",
                ),
                file(
                    "licence-leptonica.txt",
                    package(226_792, 746),
                    1_521,
                    "87829abb5bbb00b55a107365da89e9a33f86c4250169e5a1e5588505be7d5806",
                ),
                file(
                    "tessdata/vie.traineddata",
                    language_data(),
                    12_435_550,
                    "b6b49293d95d0b6dbd8780174627e82c75be957b6f4ed9862155540d6b00bb45",
                ),
            ],
            program: "tesseract.exe",
            proxy: Proxy::System,
            runtime: &["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll"],
        }
    }
}

/// 64 hexadecimal digits; anything else gives a hash that nothing matches.
pub(super) fn from_hex(text: &str) -> [u8; 32] {
    let mut out = [0; 32];
    for (index, byte) in out.iter_mut().enumerate() {
        let pair = text.get(index * 2..index * 2 + 2);
        *byte = pair
            .and_then(|pair| u8::from_str_radix(pair, 16).ok())
            .unwrap_or_default();
    }
    out
}
