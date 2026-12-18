//! SOAP protocol tests

#![allow(unused_crate_dependencies)]
// All modules are test code whose dependencies are dev-dependencies; the
// plain lib target must stay empty for `cargo check/clippy --all-targets`.
#![cfg(test)]

mod soap_attachment;
mod soap_envelope;
mod soap_fault;
mod ws_addressing;
mod ws_security;
