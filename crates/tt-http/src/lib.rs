//! Pure logic of the HTTP Client: the request model, request files, variables, assembly, auth,
//! import and export. No Win32; the transport is `tt_win::http`.

pub mod assemble;
#[cfg(test)]
mod audit_tests;
pub mod auth;
pub mod capture;
pub mod cookies;
pub mod curl;
pub mod decode;
pub mod export;
pub mod import;
pub mod mask;
pub mod model;
pub mod multipart;
pub mod redirect;
pub mod sse;
pub mod store;
pub mod vars;
