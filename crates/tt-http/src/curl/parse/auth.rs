//! Which auth the options and headers of a command amount to.

use super::LeftOut;
use super::options::Command;
use crate::model::{Auth, Row, SecretValue};

pub(super) fn auth(
    command: &Command,
    user_info: Option<String>,
    headers: &mut Vec<Row>,
    left_out: &mut Vec<LeftOut>,
) -> Auth {
    let secret = |text: &str| SecretValue::Template(text.to_owned());
    let user = command.user.clone().or(user_info);
    if let Some(token) = &command.bearer {
        return Auth::Bearer {
            token: secret(token),
        };
    }
    let Some(user) = user else {
        if command.aws.is_some() {
            left_out.push(LeftOut::Option("--aws-sigv4".to_owned()));
        }
        return bearer_header(headers).map_or(Auth::Inherit, |token| Auth::Bearer {
            token: secret(&token),
        });
    };
    let (name, password) = user.split_once(':').unwrap_or_else(|| {
        left_out.push(LeftOut::Other("The password, which curl would ask for"));
        (user.as_str(), "")
    });
    if let Some(aws) = &command.aws {
        // provider1:provider2:region:service
        let mut parts = aws.split(':').skip(2);
        return Auth::Aws {
            access_key: secret(name),
            secret_key: secret(password),
            session_token: secret(&take_header(headers, "x-amz-security-token")),
            region: parts.next().unwrap_or("").to_owned(),
            service: parts.next().unwrap_or("").to_owned(),
        };
    }
    let user_name = name.to_owned();
    let password = secret(password);
    if command.digest {
        Auth::Digest {
            user_name,
            password,
        }
    } else {
        Auth::Basic {
            user_name,
            password,
        }
    }
}

fn take_header(headers: &mut Vec<Row>, name: &str) -> String {
    headers
        .iter()
        .position(|row| row.name.eq_ignore_ascii_case(name))
        .map_or_else(String::new, |at| headers.remove(at).value)
}

/// A single `Authorization: Bearer x` belongs to the Auth tab, where it is stored as a secret.
fn bearer_header(headers: &mut Vec<Row>) -> Option<String> {
    let mut all = headers
        .iter()
        .enumerate()
        .filter(|(_, row)| row.name.eq_ignore_ascii_case("authorization"));
    let (at, row) = all.next()?;
    let token = row.value.strip_prefix("Bearer ")?.to_owned();
    if all.next().is_some() || token.is_empty() || token.starts_with(' ') {
        return None;
    }
    headers.remove(at);
    Some(token)
}
