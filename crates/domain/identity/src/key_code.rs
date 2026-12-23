//! Código curto de uma chave pública, para duas pessoas o compararem.

use sha2::{Digest, Sha256};

/// 64 bits, em quatro grupos: `1a2b-3c4d-5e6f-7a8b`. Muda com o dono, a versão e a chave.
#[must_use]
pub fn key_code(user_id: &str, version: u32, public_key: &str) -> String {
    let hash = Sha256::new()
        .chain_update(b"forensight/key-code/v1\0")
        // O zero separa os campos: nenhum deles o contém.
        .chain_update(format!("{user_id}\0{version}\0{public_key}"))
        .finalize();
    let groups: Vec<_> = hash
        .chunks(2)
        .take(4)
        .map(|pair| {
            pair.iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        })
        .collect();
    groups.join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_is_short_stable_and_depends_on_everything() {
        let code = key_code("ana", 1, "aa");
        // Fixo: o código anotado numa versão tem de servir na seguinte.
        assert_eq!(code, "ca12-b2e8-ac0e-f3db");
        for other in [
            key_code("rui", 1, "aa"),
            key_code("ana", 2, "aa"),
            key_code("ana", 1, "ab"),
        ] {
            assert_ne!(code, other);
        }
    }
}
