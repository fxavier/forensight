//! Hierarquia de chaves e recuperação.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

mod kdf;
mod user_key;

pub use user_key::{KeyError, Owner, PrivateKey, UserKey, create, unlock};
