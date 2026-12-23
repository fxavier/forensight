//! Contas, perfis e chaves de utilizador: regras puras.

#![forbid(unsafe_code)]

mod account;
mod key_code;
mod throttle;

pub use account::{
    DisplayName, Role, Username, is_acceptable_password, may_be_password, visible_text,
};
pub use key_code::key_code;
pub use throttle::Throttle;
