//! Contas, perfis e chaves de utilizador: regras puras.

#![forbid(unsafe_code)]

mod account;
mod throttle;

pub use account::{DisplayName, Role, Username, is_acceptable_password, may_be_password};
pub use throttle::Throttle;
