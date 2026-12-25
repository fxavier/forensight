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

mod backup;
mod case_key;
mod hpke;
mod kdf;
mod recovery;
mod temporary;
mod user_key;
mod whatsapp;

pub use backup::{BACKUP_BLOCK, BackupError, BackupFileKey, BackupKeys};
pub use case_key::{CaseCopy, CaseKey};
pub use recovery::{RecoveryKey, create_recovery_key, open_recovery_key};
pub use temporary::{IssuedPassword, check_password, issue_password};
pub use user_key::{KeyError, Owner, PrivateKey, UserKey, create, unlock};
pub use whatsapp::{CopyCipher, CopyHeader, CopyKey};

/// Bytes em grupos de quatro letras, para copiar à mão. Em hexadecimal não há letras que se
/// confundam com algarismos.
fn grouped(bytes: &[u8]) -> zeroize::Zeroizing<String> {
    let mut text = zeroize::Zeroizing::new(String::with_capacity(bytes.len() * 5 / 2));
    for (index, pair) in bytes.chunks(2).enumerate() {
        if index > 0 {
            text.push('-');
        }
        text.push_str(&zeroize::Zeroizing::new(hex::encode(pair)));
    }
    text
}
