//! A licença (ADR-024): um ficheiro assinado, para uma instalação e até um dia.
//!
//! Protege contra o descuido, não contra quem controle o computador, que pode trocar a aplicação.

use domain_custody::canonical;
use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{Date, format_description::well_known::Iso8601};

use crate::{hex, unhex};

/// Separa esta assinatura de qualquer outro uso da mesma chave.
const DOMAIN: &str = "forensight/licence/v1";
/// Uma licença tem poucas centenas de bytes.
pub const MAX_LICENCE: u64 = 16 * 1024;
const MAX_CLIENT: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Licence {
    licence_version: LicenceVersion,
    client: String,
    /// Como a aplicação o mostra: ver [`installation`].
    installation: String,
    /// O último dia em que serve, `AAAA-MM-DD`, em UTC.
    valid_until: String,
    /// Ed25519, em hexadecimal.
    signature: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum LicenceVersion {
    #[serde(rename = "1.0")]
    V1,
}

impl Licence {
    /// Passa uma licença. `None` se o nome, o identificador ou o dia não servirem.
    #[must_use]
    pub fn issue(
        seed: &[u8; 32],
        client: &str,
        installation: &str,
        valid_until: &str,
    ) -> Option<Self> {
        let client = client.trim();
        if client.is_empty()
            || client.chars().count() > MAX_CLIENT
            || client.chars().any(char::is_control)
        {
            return None;
        }
        let mut licence = Self {
            licence_version: LicenceVersion::V1,
            client: client.to_owned(),
            installation: self::installation(installation)?,
            valid_until: valid_until.to_owned(),
            signature: String::new(),
        };
        licence.ends_ms()?;
        let message = licence.message()?;
        licence.signature = hex(&SigningKey::from_bytes(seed).sign(&message).to_bytes());
        Some(licence)
    }

    /// Lê uma licença. `None` se não for uma, se foi alterada ou se foi assinada com outra chave.
    #[must_use]
    pub fn read(text: &str, public_key: &str) -> Option<Self> {
        // O Bloco de Notas pode acrescentar esta marca ao guardar.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let licence: Self = serde_json::from_str(text).ok()?;
        let key = VerifyingKey::from_bytes(&unhex(public_key)?).ok()?;
        let signature = Signature::from_bytes(&unhex(&licence.signature)?);
        key.verify_strict(&licence.message()?, &signature).ok()?;
        licence.ends_ms()?;
        Some(licence)
    }

    #[must_use]
    pub fn client(&self) -> &str {
        &self.client
    }

    #[must_use]
    pub fn installation(&self) -> &str {
        &self.installation
    }

    #[must_use]
    pub fn valid_until(&self) -> &str {
        &self.valid_until
    }

    /// O primeiro instante em que já não serve, em milissegundos desde 1970: o fim do último dia.
    #[must_use]
    pub fn ends_ms(&self) -> Option<i64> {
        let day = Date::parse(&self.valid_until, &Iso8601::DATE).ok()?;
        let end = day.next_day()?.midnight().assume_utc();
        end.unix_timestamp().checked_mul(1000)
    }

    /// `domínio || "\0" || JCS([client, installation, validUntil])`.
    fn message(&self) -> Option<Vec<u8>> {
        let content = json!([self.client, self.installation, self.valid_until]);
        let content = canonical(&content).ok()?;
        Some([DOMAIN.as_bytes(), b"\0", content.as_bytes()].concat())
    }
}

/// O identificador de uma instalação, tal como a aplicação o mostra (`1A2B-3C4D-5E6F-7A8B-9C0D`),
/// mesmo que o tenham escrito com minúsculas, com espaços, sem traços ou com os do Word.
#[must_use]
pub fn installation(text: &str) -> Option<String> {
    let digits: String = text
        .chars()
        .filter(|letter| letter.is_alphanumeric())
        .collect();
    let bytes = unhex::<10>(&digits)?;
    let groups: Vec<_> = bytes
        .chunks(2)
        .map(|pair| hex(pair).to_uppercase())
        .collect();
    Some(groups.join("-"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::public_key;

    const SEED: [u8; 32] = [7; 32];
    const OWN: &str = "1A2B-3C4D-5E6F-7A8B-9C0D";

    /// LIC-002: só a que foi assinada, com esta chave e tal como foi assinada.
    #[test]
    fn only_a_licence_signed_with_this_key_is_read() {
        let good = Licence::issue(&SEED, " Polícia ", "1a2b 3c4d5e6f–7a8b9c0d", "2027-12-26");
        let good = good.unwrap();
        assert_eq!((good.client(), good.installation()), ("Polícia", OWN));
        // O dia todo, e nem mais um instante.
        assert_eq!(good.ends_ms(), Some(1_829_865_600_000));
        let text = serde_json::to_string(&good).unwrap();
        let key = public_key(&SEED);
        assert_eq!(
            Licence::read(&format!("\u{feff}{text}"), &key),
            Some(good.clone())
        );
        assert_eq!(Licence::read(&text, &key), Some(good));

        for wrong in [&*public_key(&[8; 32]), "", "zz", &key[2..]] {
            assert_eq!(Licence::read(&text, wrong), None, "{wrong}");
        }
        for (from, to) in [
            ("2027-12-26", "2028-12-26"),
            ("1A2B", "1A2C"),
            ("Polícia", "Policia"),
            ("\"1.0\"", "\"1.1\""),
            ("{", "{\"outro\":1,"),
        ] {
            let changed = text.replacen(from, to, 1);
            assert_ne!(changed, text);
            assert_eq!(Licence::read(&changed, &key), None, "{to}");
        }
        for text in ["", "{}", "null", "[]"] {
            assert_eq!(Licence::read(text, &key), None, "{text}");
        }
    }

    #[test]
    fn a_licence_needs_a_client_an_installation_and_a_day() {
        let issue =
            |client: &str, own: &str, day: &str| Licence::issue(&SEED, client, own, day).is_some();
        assert!(issue("Polícia", OWN, "2028-02-29"));
        for (client, own, day) in [
            (" ", OWN, "2027-12-26"),
            ("a\nb", OWN, "2027-12-26"),
            (&*"a".repeat(201), OWN, "2027-12-26"),
            ("Polícia", "1A2B-3C4D-5E6F-7A8B", "2027-12-26"),
            ("Polícia", "1A2B-3C4D-5E6F-7A8B-9C0Z", "2027-12-26"),
            ("Polícia", "1A2B-3C4D-5E6F-7A8B-9C0É", "2027-12-26"),
            ("Polícia", OWN, "2027-02-29"),
            ("Polícia", OWN, "26/12/2027"),
            ("Polícia", OWN, ""),
        ] {
            assert!(!issue(client, own, day), "{client} {own} {day}");
        }
    }
}
