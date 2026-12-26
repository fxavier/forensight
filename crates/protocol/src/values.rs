//! Valores com formato fixo, validados uma só vez, ao entrar.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

/// Um campo opcional pode faltar, mas não pode ser `null`: os schemas não o permitem.
pub(crate) fn not_null<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// O texto não tem o formato exigido. Não inclui o texto, que pode ser sensível.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidValue(pub(crate) &'static str);

impl fmt::Display for InvalidValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid {}", self.0)
    }
}

impl std::error::Error for InvalidValue {}

/// Declara um texto validado por `$check`, com o padrão correspondente no schema.
macro_rules! text_value {
    ($(#[$doc:meta])* $name:ident, $what:literal, $pattern:literal, $check:expr) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        #[cfg_attr(test, derive(schemars::JsonSchema))]
        #[cfg_attr(test, schemars(with = "String", extend("pattern" = $pattern)))]
        pub struct $name(String);

        impl $name {
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = InvalidValue;

            fn try_from(text: String) -> Result<Self, Self::Error> {
                let check: fn(&str) -> bool = $check;
                if check(&text) { Ok(Self(text)) } else { Err(InvalidValue($what)) }
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }
    };
}

fn all(text: &str, allowed: fn(u8) -> bool) -> bool {
    !text.is_empty() && text.bytes().all(allowed)
}

fn is_hex_digest(text: &str) -> bool {
    text.len() == 64 && all(text, |b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

text_value!(
    /// Versão do protocolo. Só a versão maior 1 é aceite.
    ProtocolVersion,
    "protocol version",
    "^1\\.[0-9]+$",
    |text| text
        .strip_prefix("1.")
        .is_some_and(|minor| all(minor, |b| b.is_ascii_digit()))
);

impl ProtocolVersion {
    #[must_use]
    pub fn current() -> Self {
        Self("1.0".to_owned())
    }
}

text_value!(
    /// Tipo da mensagem, como `checkpoint.sign`.
    MessageType,
    "message type",
    "^[a-z]+(\\.[a-z_]+)?$",
    |text| {
        let (area, action) = text
            .split_once('.')
            .map_or((text, None), |(a, b)| (a, Some(b)));
        all(area, |b| b.is_ascii_lowercase())
            && action.is_none_or(|a| all(a, |b| b.is_ascii_lowercase() || b == b'_'))
    }
);

text_value!(
    /// Identificador de um provider, como `android.adb.usb`.
    ProviderId,
    "provider id",
    "^[a-z0-9]+(\\.[a-z0-9]+)+$",
    |text| {
        text.contains('.')
            && text
                .split('.')
                .all(|part| all(part, |b| b.is_ascii_lowercase() || b.is_ascii_digit()))
    }
);

text_value!(
    /// Referência local e opaca de um dispositivo. Nunca vazia.
    DeviceRef,
    "device ref",
    "^[\\s\\S]+$",
    |text| !text.is_empty()
);

impl DeviceRef {
    /// A referência que é este hash.
    pub(crate) fn of(hash: &Sha256) -> Self {
        Self(hash.as_str().to_owned())
    }
}

text_value!(
    /// SHA-256 com prefixo, como `sha256:9f86…`.
    Sha256,
    "hash",
    "^sha256:[0-9a-f]{64}$",
    |text| text.strip_prefix("sha256:").is_some_and(is_hex_digest)
);

text_value!(
    /// SHA-256 em hexadecimal, sem prefixo.
    Sha256Hex,
    "hash",
    "^[0-9a-f]{64}$",
    is_hex_digest
);

impl Sha256Hex {
    /// SHA-256 de `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self::from_digest(&<sha2::Sha256 as sha2::Digest>::digest(bytes).into())
    }

    /// `text` já tem o formato, por construção.
    pub(crate) fn trusted(text: String) -> Self {
        Self(text)
    }
}

impl Sha256 {
    pub(crate) fn from_hex(hash: &Sha256Hex) -> Self {
        Self(format!("sha256:{}", hash.as_str()))
    }
}

/// Identificador opaco: UUID em minúsculas e com hífenes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(with = "String", extend("pattern" = "^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$")))]
pub struct Id(Uuid);

impl Id {
    /// Identificador aleatório, do gerador do sistema operativo.
    #[must_use]
    pub fn random() -> Self {
        Self(Uuid::new_v4())
    }
}

impl TryFrom<String> for Id {
    type Error = InvalidValue;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        // `Uuid` aceita outras grafias; duas grafias do mesmo ID escapariam às comparações.
        Uuid::try_parse(&text)
            .ok()
            .filter(|id| id.to_string() == text)
            .map(Self)
            .ok_or(InvalidValue("id"))
    }
}

impl From<Id> for String {
    fn from(id: Id) -> Self {
        id.0.to_string()
    }
}

/// Instante em UTC, em RFC 3339 terminado em `Z`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(with = "String", extend("pattern" = "^[0-9-]{10}T[0-9:.]+Z$")))]
pub struct Timestamp(String);

impl Timestamp {
    /// Hora atual do sistema.
    ///
    /// # Errors
    /// Se o relógio estiver fora do que o RFC 3339 representa.
    pub fn now() -> Result<Self, InvalidValue> {
        OffsetDateTime::now_utc()
            .format(&Rfc3339)
            .map(Self)
            .map_err(|_| InvalidValue("timestamp"))
    }

    /// Se este instante já passou, pelo relógio do sistema.
    #[must_use]
    pub fn has_passed(&self) -> bool {
        // Só há valores que se conseguem ler; se não fosse assim, contava como passado.
        OffsetDateTime::parse(&self.0, &Rfc3339).map_or(true, |at| at <= OffsetDateTime::now_utc())
    }
}

impl TryFrom<String> for Timestamp {
    type Error = InvalidValue;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let canonical = text.ends_with('Z') && text.as_bytes().get(10) == Some(&b'T');
        if canonical && OffsetDateTime::parse(&text, &Rfc3339).is_ok() {
            Ok(Self(text))
        } else {
            Err(InvalidValue("timestamp"))
        }
    }
}

impl From<Timestamp> for String {
    fn from(value: Timestamp) -> Self {
        value.0
    }
}
