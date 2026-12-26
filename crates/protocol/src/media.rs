//! Ver um ficheiro selado no ecrã (`docs/06-INTEGRATION-CONTRACTS.md`, secção 3, e ADR-025).

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};

use crate::{
    parse::{ParseSource, ParseStop},
    values::Id,
};

/// Converte uma imagem selada. Responde com a cópia, ou porque não há uma.
pub const MEDIA_PREVIEW: &str = "media.preview";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviewRequest {
    pub case_id: Id,
    pub case_key_version: u32,
    /// Cópia do utilizador da sessão.
    pub wrapped_key: String,
    pub source: ParseSource,
}

/// Só um dos dois.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewResponse {
    pub image: Option<PreviewImage>,
    pub failure: Option<PreviewFailure>,
}

/// Uma cópia feita pelo broker a partir de pontos de cor: não tem nenhum byte do ficheiro.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewImage {
    /// As medidas do original, e não as da cópia.
    pub width: u32,
    pub height: u32,
    /// Em base64.
    pub jpeg: String,
}

impl PreviewImage {
    /// O que cabe numa mensagem, com folga, depois de passar a base64.
    pub const MAX_JPEG: usize = 700_000;

    #[must_use]
    pub fn new(width: u32, height: u32, jpeg: &[u8]) -> Self {
        Self {
            width,
            height,
            jpeg: STANDARD.encode(jpeg),
        }
    }
}

/// Lê um pedaço de um vídeo ou de um áudio selado, tal como veio.
pub const MEDIA_READ: &str = "media.read";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaReadRequest {
    pub file: PreviewRequest,
    /// O primeiro byte que se quer. Quantos vêm é o broker que decide.
    pub offset: u64,
}

/// Só um dos dois.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaReadResponse {
    pub part: Option<MediaPart>,
    pub failure: Option<PreviewFailure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaPart {
    /// O tamanho do ficheiro todo.
    pub size: u64,
    /// Em base64. Vazio só a partir do fim.
    pub bytes: String,
}

impl MediaPart {
    /// O máximo de um pedaço.
    pub const MAX: usize = 512 * 1024;

    #[must_use]
    pub fn new(size: u64, bytes: &[u8]) -> Self {
        Self {
            size,
            bytes: STANDARD.encode(bytes),
        }
    }

    /// Os bytes, ou `None` se não cumprem o contrato.
    #[must_use]
    pub fn decode(&self) -> Option<Vec<u8>> {
        let bytes = STANDARD.decode(&self.bytes).ok()?;
        (bytes.len() <= Self::MAX).then_some(bytes)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PreviewFailure {
    /// Não é de um formato que se saiba converter, como o HEIC.
    UnknownFormat,
    Damaged,
    /// Precisa de mais memória ou de mais tempo do que se dá a uma imagem.
    TooLarge,
    /// O processo que converte não arrancou, ou não cumpriu o contrato.
    Failed,
    /// O objeto já não é o que foi selado.
    Altered,
    /// O objeto não está no cofre.
    Missing,
    /// O disco não o deixou ler.
    Unreadable,
    /// Não há chave para este ficheiro do backup.
    KeyMissing,
}

impl PreviewFailure {
    /// O texto do contrato, o mesmo do JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnknownFormat => "UNKNOWN_FORMAT",
            Self::Damaged => "DAMAGED",
            Self::TooLarge => "TOO_LARGE",
            Self::Failed => "FAILED",
            Self::Altered => "ALTERED",
            Self::Missing => "MISSING",
            Self::Unreadable => "UNREADABLE",
            Self::KeyMissing => "KEY_MISSING",
        }
    }
}

impl From<ParseStop> for PreviewFailure {
    fn from(stop: ParseStop) -> Self {
        match stop {
            // Só um ficheiro estragado ou feito para isso faz falhar o conversor.
            ParseStop::Crashed => Self::Damaged,
            ParseStop::Memory | ParseStop::Instructions | ParseStop::Time | ParseStop::Output => {
                Self::TooLarge
            }
            ParseStop::Altered => Self::Altered,
            ParseStop::Missing => Self::Missing,
            ParseStop::Unreadable => Self::Unreadable,
            ParseStop::KeyMissing => Self::KeyMissing,
            _ => Self::Failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MAX_MESSAGE, to_payload};

    #[test]
    fn the_largest_copy_fits_in_a_message() {
        let image = PreviewImage::new(u32::MAX, u32::MAX, &vec![0; PreviewImage::MAX_JPEG]);
        let response = to_payload(&PreviewResponse {
            image: Some(image),
            failure: None,
        });
        let size = serde_json::to_vec(&response.unwrap()).unwrap().len();
        assert!(size < MAX_MESSAGE - 4096, "{size}");

        let part = MediaPart::new(u64::MAX, &vec![0; MediaPart::MAX]);
        assert_eq!(part.decode().unwrap().len(), MediaPart::MAX);
        let response = to_payload(&MediaReadResponse {
            part: Some(part),
            failure: None,
        });
        let size = serde_json::to_vec(&response.unwrap()).unwrap().len();
        assert!(size < MAX_MESSAGE - 4096, "{size}");
    }

    #[test]
    fn the_text_of_a_failure_is_the_one_in_the_contract() {
        use PreviewFailure::*;
        for failure in [
            UnknownFormat,
            Damaged,
            TooLarge,
            Failed,
            Altered,
            Missing,
            Unreadable,
            KeyMissing,
        ] {
            assert_eq!(serde_json::to_value(failure).unwrap(), failure.as_str());
        }
    }
}
