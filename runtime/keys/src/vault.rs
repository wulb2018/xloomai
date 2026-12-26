//! Vault backend for host-issued references. Errors contain no secret material.
mod identity;
mod ledger;
mod stores;
pub use identity::{principal, roots, Certificate, Principal};
pub use ledger::*;
pub use stores::*;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Failure {
    Denied,
    Locked,
    Unavailable,
    NoSession,
    Changed,
    Missing,
    Invalid,
    Uncertain,
}
pub type Result<T> = std::result::Result<T, Failure>;
