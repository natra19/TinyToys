mod bruno_files;
mod hostile;
mod http_file_files;
mod openapi_files;
mod postman_files;
mod review;
mod round_trip;

use super::*;
use crate::model::{Auth, Body, Request, SecretValue, VariableValue};
use crate::store::files::render_new;

const SEED: Seed = [7; 16];
/// Every secret of the fixtures holds it.
const MARKER: &str = "s3cr3t-marker";

fn request<'a>(bundle: &'a Bundle, name: &str) -> &'a Request {
    bundle
        .requests()
        .into_iter()
        .find(|(_, r)| r.name == name)
        .unwrap_or_else(|| panic!("no request {name}"))
        .1
}

fn reported(bundle: &Bundle, part: &str) -> bool {
    bundle.report.left_out.iter().any(|l| l.what.contains(part))
}

/// The value behind a secret field.
fn stored<'a>(bundle: &'a Bundle, value: &SecretValue) -> &'a str {
    let SecretValue::Stored(key) = value else {
        panic!("not stored: {value:?}");
    };
    assert_eq!(key.len(), 16);
    &bundle
        .auth_secrets
        .iter()
        .find(|s| s.name == *key)
        .expect("a value for the key")
        .value
}

/// Everything that would become a file, and the report: none may hold a secret.
fn written(bundle: &Bundle) -> String {
    fn walk(items: &[Item], out: &mut Vec<u8>) {
        for item in items {
            match item {
                Item::Request(r) => out.extend(render_new(&**r).expect("request renders")),
                Item::Folder(f) => {
                    out.extend(render_new(&f.folder).expect("folder renders"));
                    walk(&f.items, out);
                }
            }
        }
    }
    let mut out = render_new(&bundle.collection).expect("collection renders");
    walk(&bundle.items, &mut out);
    for environment in &bundle.environments {
        out.extend(render_new(&environment.environment).expect("environment renders"));
    }
    out.extend(bundle.report.to_text().bytes());
    String::from_utf8(out).expect("UTF-8")
}
