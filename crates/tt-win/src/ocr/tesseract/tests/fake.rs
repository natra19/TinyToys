//! The plan of the tests, and the program that stands in for the engine.

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

use flate2::Compression;
use flate2::write::DeflateEncoder;

use super::super::download::sha256;
use super::super::plan::{Plan, PlanFile, Source};
use super::super::store::Tesseract;
use super::server::Server;
use crate::http::Proxy;

const PROGRAM: &str = r#"
use std::io::{Read, Write};
fn main() {
    let mode = std::fs::read_to_string("mode").unwrap();
    match mode.as_str() {
        "crash" => std::process::exit(3),
        "hang" => std::thread::sleep(std::time::Duration::from_secs(60)),
        "flood" => {
            let block = [b'a'; 65536];
            while std::io::stdout().write_all(&block).is_ok() {}
        }
        _ => {
            let mut bmp = Vec::new();
            std::io::stdin().read_to_end(&mut bmp).unwrap();
            let side = |at: usize| u32::from_le_bytes(bmp[at..at + 4].try_into().unwrap());
            let args: Vec<String> = std::env::args().skip(1).collect();
            // Set by cargo for every test run; it must not reach us.
            let clean = std::env::var_os("CARGO_MANIFEST_DIR").is_none();
            print!("Tiếng Việt\r\n{}x{} {}\r\n{}\r\n\x0c", side(18), side(22), args.join(" "),
                if clean { "clean" } else { "inherited" });
        }
    }
}
"#;

fn program() -> &'static [u8] {
    static BUILT: OnceLock<Vec<u8>> = OnceLock::new();
    BUILT.get_or_init(|| {
        let folder = tempfile::tempdir().expect("temp folder");
        let source = folder.path().join("fake.rs");
        let program = folder.path().join("fake.exe");
        std::fs::write(&source, PROGRAM).expect("source");
        let cargo = PathBuf::from(std::env::var_os("CARGO").expect("run by cargo"));
        let built = Command::new(cargo.with_file_name("rustc.exe"))
            .arg("--edition=2021")
            .arg("-o")
            .arg(&program)
            .arg(&source)
            .status()
            .expect("rustc runs");
        assert!(built.success(), "the fake program does not compile");
        std::fs::read(program).expect("the fake program")
    })
}

pub struct Setup {
    pub server: Server,
    files: Vec<PlanFile>,
    folder: tempfile::TempDir,
}

impl Setup {
    /// A server holding the fake program, which behaves as `mode` says: one package read by
    /// ranges of deflated entries, and one plain file, as the real plan.
    pub fn new(mode: &'static str) -> Self {
        let mut package = vec![7; 100];
        let mut entry = |content: &[u8]| {
            let mut packed = DeflateEncoder::new(Vec::new(), Compression::fast());
            packed.write_all(content).expect("deflate");
            let packed = packed.finish().expect("deflate");
            let range = (package.len() as u64, packed.len() as u64);
            package.extend_from_slice(&packed);
            range
        };
        let parts: [(&str, &[u8]); 3] = [
            ("fake.exe", program()),
            ("mode", mode.as_bytes()),
            ("licence-fake.txt", b"licence"),
        ];
        let ranges = parts.map(|(name, content)| (name, content, Some(entry(content))));
        let data: (&str, &[u8], Option<(u64, u64)>) = ("tessdata/vie.traineddata", b"model", None);
        let all = ranges.into_iter().chain([data]);
        let server = Server::start(HashMap::from([
            ("/package".to_owned(), package),
            ("/data".to_owned(), b"model".to_vec()),
        ]));
        let files = all
            .map(|(name, content, range)| PlanFile {
                name,
                source: Source {
                    https: false,
                    host: "127.0.0.1".to_owned(),
                    port: server.port,
                    target: if range.is_some() { "/package" } else { "/data" }.to_owned(),
                    range,
                    deflated: range.is_some(),
                },
                size: content.len() as u64,
                sha256: sha256(content),
            })
            .collect();
        Self {
            server,
            files,
            folder: tempfile::tempdir().expect("temp folder"),
        }
    }

    pub fn root(&self) -> PathBuf {
        self.folder.path().join("ocr")
    }

    pub fn plan(&self) -> Plan {
        Plan {
            files: self.files.clone(),
            program: "fake.exe",
            proxy: Proxy::None,
            runtime: &[],
        }
    }

    pub fn engine(&self) -> Tesseract {
        Tesseract::with_plan(self.root(), self.plan())
    }
}
