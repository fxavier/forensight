//! Análise: o pedido da aplicação, a saída do parser e o que o broker diz ao worker
//! (`docs/06-INTEGRATION-CONTRACTS.md`, secções 3 e 6).

use serde::{Deserialize, Serialize};

use crate::{
    session::Secret,
    values::{Id, Sha256Hex},
};

/// Analisa um objeto selado. Responde logo, com a identidade do módulo; a saída chega em eventos
/// com a mesma correlação. Pára-se com `ingest.cancel`, e `ingest.finished` leva o `jobId`.
pub const PARSE_START: &str = "parse.start";
/// Evento: um pedaço da saída do parser, por ordem.
pub const PARSE_OUTPUT: &str = "parse.output";
/// Evento: o parser acabou, e como. Depois só vem `ingest.finished`.
pub const PARSE_FINISHED: &str = "parse.finished";

/// Pedido do broker ao worker. A resposta vem depois da saída.
pub const PARSE_RUN: &str = "parse.run";
/// Pedido do worker ao broker, enquanto analisa. A resposta é um frame de dados.
pub const SEGMENT_READ: &str = "segment.read";

/// Conteúdo de cada segmento de um objeto, exceto o último, que pode ter menos.
pub const SEGMENT: u64 = 1024 * 1024;
/// Bytes de saída em cada mensagem. Em base64, cabem numa linha.
pub const OUTPUT_PART: usize = 512 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Parser {
    Sqlite,
    /// Property lists da Apple.
    Plist,
    Json,
    Xml,
    /// O que um Android respondeu a uma pergunta (`content://…`).
    Content,
    /// O EXIF de muitas imagens de uma vez. A que não se conseguir ler não pára as outras.
    Exif,
    /// Converte uma imagem em pontos de cor. Só serve a [`MEDIA_PREVIEW`](crate::MEDIA_PREVIEW).
    Image,
    /// O formato e os sinais de cifra de muitos ficheiros de uma vez. O que não se conseguir ler não pára os
    /// outros.
    Signature,
    /// O texto de muitos documentos de uma vez, e a lista do que um ZIP tem. Também aqui um não pára os outros.
    Documents,
    /// Um resumo de cada uma de muitas imagens, para as comparar. A que falhar não pára as outras.
    Likeness,
}

impl Parser {
    /// O texto do contrato, o mesmo do JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sqlite => "sqlite",
            Self::Plist => "plist",
            Self::Json => "json",
            Self::Xml => "xml",
            Self::Content => "content",
            Self::Exif => "exif",
            Self::Image => "image",
            Self::Signature => "signature",
            Self::Documents => "documents",
            Self::Likeness => "likeness",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartParseRequest {
    pub job_id: Id,
    pub case_id: Id,
    pub case_key_version: u32,
    /// Cópia do utilizador da sessão.
    pub wrapped_key: String,
    pub parser: Parser,
    /// Pela ordem que o parser espera: para `sqlite`, a base, o WAL e o `-journal`, ou `null` no que não veio;
    /// para `exif` e `likeness`, as imagens; para `signature` e `documents`, os ficheiros. Os outros leem um só.
    pub sources: Vec<Option<ParseSource>>,
    /// Só para o `Manifest.db` de um backup de iPhone, que é então a primeira fonte.
    pub backup: Option<OpenBackupRequest>,
    /// Só para uma cópia cifrada do WhatsApp, que é então a primeira fonte.
    pub copy: Option<OpenCopyRequest>,
}

/// Abrir uma cópia `crypt14` ou `crypt15` antes de ler a base que tem dentro. A chave não se guarda.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenCopyRequest {
    /// Os 64 algarismos que a pessoa escreveu.
    pub key: Option<Secret>,
    /// Um ficheiro de chave selado no mesmo caso. Conta antes da outra.
    pub key_file: Option<ParseSource>,
}

/// Abrir um backup de iPhone antes de ler a lista dos seus ficheiros.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenBackupRequest {
    /// O `Manifest.plist`, que diz se está cifrado e tem as chaves.
    pub manifest: ParseSource,
    /// A que a pessoa deu, se deu alguma. Não se guarda.
    pub password: Option<Secret>,
}

/// Um objeto selado, como o caso o registou.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParseSource {
    pub object_id: Id,
    pub size_bytes: u64,
    /// Só para um ficheiro de um backup cifrado: o parser recebe-o já decifrado.
    pub cipher: Option<BackupCipher>,
}

/// O que decifra um ficheiro de um backup de iPhone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackupCipher {
    /// As de [`OpenedBackup`]. `null` se são as da fonte cifrada anterior: são as mesmas para todo o backup, e
    /// num pedido com milhares de imagens não cabiam repetidas.
    pub keys: Option<String>,
    /// A chave do ficheiro, como está no backup, em hexadecimal.
    pub file_key: String,
}

/// O que vai analisar. Fica com cada resultado (`PROC-001`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartParseResponse {
    pub parser_version: String,
    pub module_sha256: Sha256Hex,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParseOutput {
    pub job_id: Id,
    /// O bloco continua no evento seguinte: só se descodifica inteiro.
    pub more: bool,
    #[serde(with = "base64_text")]
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParseFinished {
    pub job_id: Id,
    /// `null` se o módulo chegou ao fim. Se a saída está completa, só ela o diz.
    pub stop: Option<ParseStop>,
    /// Só se se pediu para abrir um backup, e ele se abriu. Se o `Manifest.plist` não se percebeu, o
    /// `Manifest.db` lê-se à mesma, como uma base qualquer.
    pub backup: Option<OpenedBackup>,
    /// Só se se pediu para abrir uma cópia, e ela se abriu.
    pub copy: Option<OpenedCopy>,
}

/// A base que estava dentro de uma cópia: outra ferramenta com a mesma chave tem de chegar à mesma.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedCopy {
    pub sha256: Sha256Hex,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedBackup {
    /// As chaves das classes, cifradas para o broker as abrir outra vez neste caso. `None` se o backup
    /// não está cifrado.
    pub keys: Option<String>,
}

/// Porque uma análise parou antes do fim. O que já tinha saído continua a servir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ParseStop {
    /// O parser falhou.
    Crashed,
    Memory,
    Instructions,
    Time,
    Output,
    /// O processo que o corre acabou, ou não cumpriu o contrato.
    WorkerFailed,
    Cancelled,
    /// O objeto já não é o que foi selado.
    Altered,
    /// O objeto não está no cofre.
    Missing,
    /// O disco não o deixou ler.
    Unreadable,
    /// As chaves do `Manifest.plist` não são as de um backup de iPhone que se saiba ler.
    NotABackup,
    /// O backup está cifrado, e não se deu a palavra-passe.
    PasswordNeeded,
    PasswordWrong,
    /// Não há chave para este ficheiro do backup.
    KeyMissing,
    /// É uma cópia cifrada do WhatsApp, e não se deu a chave.
    CopyKeyNeeded,
    /// A chave não abre a cópia, ou a cópia está estragada: não se distinguem.
    CopyKeyWrong,
    /// Não é uma cópia que se saiba ler.
    NotACopy,
    /// O disco não deixou guardar o que era preciso para a ler.
    NotStored,
}

impl ParseStop {
    /// O texto do contrato, o mesmo do JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Crashed => "CRASHED",
            Self::Memory => "MEMORY",
            Self::Instructions => "INSTRUCTIONS",
            Self::Time => "TIME",
            Self::Output => "OUTPUT",
            Self::WorkerFailed => "WORKER_FAILED",
            Self::Cancelled => "CANCELLED",
            Self::Altered => "ALTERED",
            Self::Missing => "MISSING",
            Self::Unreadable => "UNREADABLE",
            Self::NotABackup => "NOT_A_BACKUP",
            Self::PasswordNeeded => "PASSWORD_NEEDED",
            Self::PasswordWrong => "PASSWORD_WRONG",
            Self::KeyMissing => "KEY_MISSING",
            Self::CopyKeyNeeded => "COPY_KEY_NEEDED",
            Self::CopyKeyWrong => "COPY_KEY_WRONG",
            Self::NotACopy => "NOT_A_COPY",
            Self::NotStored => "NOT_STORED",
        }
    }
}

/// O worker nunca sabe que objetos são: só o tamanho de cada um.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunParseRequest {
    pub parser: Parser,
    pub sizes: Vec<Option<u64>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadSegmentRequest {
    /// Posição em `sizes`.
    pub source: usize,
    pub index: u32,
}

/// Resposta do worker a [`PARSE_RUN`], depois da saída.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParseRan {
    pub stop: Option<ParseStop>,
}

mod base64_text {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use serde::{Deserialize as _, Deserializer, Serializer, de::Error as _};

    pub fn serialize<S: Serializer>(data: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(data))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        STANDARD
            .decode(text)
            .map_err(|_| D::Error::custom("invalid base64"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MAX_MESSAGE, from_payload, to_payload};

    #[test]
    fn a_full_part_of_the_output_fits_in_a_message() {
        let output = ParseOutput {
            job_id: Id::random(),
            more: true,
            data: (0..OUTPUT_PART).map(|i| (i % 256) as u8).collect(),
        };
        let payload = to_payload(&output).unwrap();
        assert!(serde_json::to_vec(&payload).unwrap().len() < MAX_MESSAGE * 3 / 4);
        assert_eq!(from_payload::<ParseOutput>(payload).unwrap(), output);
    }

    #[test]
    fn the_name_of_a_parser_is_the_one_in_the_contract() {
        use Parser::{Documents, Exif, Image, Json, Likeness, Plist, Signature, Sqlite, Xml};
        for parser in [
            Sqlite, Plist, Json, Xml, Exif, Image, Signature, Documents, Likeness,
        ] {
            assert_eq!(serde_json::to_value(parser).unwrap(), parser.as_str());
        }
    }

    #[test]
    fn the_text_of_a_stop_is_the_one_in_the_contract() {
        for stop in [
            ParseStop::Crashed,
            ParseStop::Memory,
            ParseStop::Instructions,
            ParseStop::Time,
            ParseStop::Output,
            ParseStop::WorkerFailed,
            ParseStop::Cancelled,
            ParseStop::Altered,
            ParseStop::Missing,
            ParseStop::Unreadable,
            ParseStop::NotABackup,
            ParseStop::PasswordNeeded,
            ParseStop::PasswordWrong,
            ParseStop::KeyMissing,
            ParseStop::CopyKeyNeeded,
            ParseStop::CopyKeyWrong,
            ParseStop::NotACopy,
            ParseStop::NotStored,
        ] {
            assert_eq!(serde_json::to_value(stop).unwrap(), stop.as_str());
        }
    }
}
