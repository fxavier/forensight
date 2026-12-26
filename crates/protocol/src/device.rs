//! Telefones ligados por USB: o que há neles, e como se pede (`docs/06-INTEGRATION-CONTRACTS.md`,
//! secção 3).

use serde::{Deserialize, Serialize};

use crate::{
    ingest::ReasonCode,
    session::Secret,
    values::{DeviceRef, Id, Sha256},
};

/// Pedido da aplicação: vê o que há no telefone ligado. Responde logo; o resultado pede-se em
/// partes com [`DEVICE_PART`].
pub const DEVICE_SCAN: &str = "device.scan";
/// Um pedaço do que já se viu no telefone. Quem deixa de o pedir desiste da procura.
pub const DEVICE_PART: &str = "device.part";

/// Pedido do broker ao worker: liga-se ao telefone. Espera por quem tem de aceitar no ecrã dele, e
/// enquanto espera envia frames de dados vazios.
pub const DEVICE_OPEN: &str = "device.open";
/// Pedido do broker ao worker: tudo o que há para ler, um [`FoundItem`] por linha.
pub const DEVICE_LIST: &str = "device.list";

/// `providerId` da extração de um Android por USB (ADR-016).
pub const ANDROID_PROVIDER: &str = "android.adb.usb";

/// Bytes de uma resposta a [`DEVICE_PART`]. Num JSON dentro de outro, cada carácter ocupa no máximo o dobro.
pub const SCAN_PART: usize = 256 * 1024;
/// Máximo do que se guarda de um telefone, como num plano.
pub const MAX_SCAN: usize = crate::MAX_PLAN;
/// Máximo de bytes de uma resposta do telefone, cujo tamanho não se sabe antes.
pub const MAX_ANSWER: u64 = 2 * 1024 * 1024 * 1024;

/// O que o telefone diz de si. Não é de confiança: serve para o descrever e para confirmar que é o
/// mesmo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceInfo {
    pub manufacturer: String,
    pub model: String,
    pub android_version: String,
    pub security_patch: String,
    pub serial: String,
    /// O relógio do telefone, em milissegundos desde 1970.
    pub clock_ms: Option<i64>,
}

impl DeviceInfo {
    /// A referência do telefone numa autorização. O número de série sozinho não chega: há telefones baratos
    /// que o repetem.
    #[must_use]
    pub fn reference(&self) -> DeviceRef {
        let Self {
            manufacturer,
            model,
            serial,
            ..
        } = self;
        let who = format!("{manufacturer}\n{model}\n{serial}");
        DeviceRef::of(&Sha256::of(who.as_bytes()))
    }
}

/// Porque não se conseguiu ver o telefone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DeviceFailure {
    /// Nenhum telefone ligado com a depuração USB ativa.
    NotFound,
    SeveralDevices,
    /// Ninguém aceitou no ecrã do telefone.
    NotAuthorised,
    /// Outro programa está a usá-lo.
    Busy,
    /// Falta a permissão ou o controlador USB.
    NoAccess,
    /// Desligou-se ou deixou de responder.
    Lost,
    /// Não é o telefone que se confirmou.
    OtherDevice,
    TooManyFiles,
    WorkerFailed,
}

impl DeviceFailure {
    /// O texto do contrato, o mesmo do JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "NOT_FOUND",
            Self::SeveralDevices => "SEVERAL_DEVICES",
            Self::NotAuthorised => "NOT_AUTHORISED",
            Self::Busy => "BUSY",
            Self::NoAccess => "NO_ACCESS",
            Self::Lost => "LOST",
            Self::OtherDevice => "OTHER_DEVICE",
            Self::TooManyFiles => "TOO_MANY_FILES",
            Self::WorkerFailed => "WORKER_FAILED",
        }
    }
}

/// O que há para ler no telefone: um ficheiro, ou uma resposta do sistema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FoundItem {
    pub path: String,
    /// Zero nas respostas, cujo tamanho só se sabe ao lê-las.
    pub size_bytes: u64,
    pub modified_at_ms: Option<i64>,
    pub rejected: Option<ReasonCode>,
}

/// Se este caminho é uma pergunta ao sistema do telefone e não um ficheiro.
#[must_use]
pub fn is_query(path: &str) -> bool {
    ["content://", "shell://"]
        .iter()
        .any(|scheme| path.starts_with(scheme))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScanRequest {
    pub scan_id: Id,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScanPartRequest {
    pub scan_id: Id,
    /// Bytes já recebidos.
    pub offset: usize,
}

/// Um pedaço de texto com um JSON por linha: primeiro o [`DeviceInfo`], depois cada [`FoundItem`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScanPart {
    /// Vazio se ainda não há mais.
    pub text: String,
    /// Já não vem mais nada.
    pub done: bool,
    /// Só com `done`: o texto recebido não serve.
    pub failure: Option<DeviceFailure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenDeviceRequest {
    /// De onde sai a chave com que o telefone reconhece este computador: 32 bytes em hexadecimal.
    /// Não abre nada do cofre.
    pub key: Secret,
    /// O telefone que se espera.
    pub device_ref: Option<DeviceRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceOpened {
    pub device: Option<DeviceInfo>,
    /// `null` se ficou ligado.
    pub failure: Option<DeviceFailure>,
}

/// Resposta do worker a [`DEVICE_LIST`], depois de enviar as linhas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceListed {
    pub failure: Option<DeviceFailure>,
}

/// O telefone de um plano, e o que se decidiu não extrair dele.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DevicePlan {
    pub device: DeviceInfo,
    /// O relógio deste computador quando se viu o do telefone.
    pub workstation_clock_ms: Option<i64>,
    pub omitted: Vec<OmittedArea>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OmittedArea {
    pub area: DeviceArea,
    pub files: u64,
    pub size_bytes: u64,
    /// Ficheiros e pastas que o telefone não deixa ler. Uma pasta pode ter de tudo lá dentro.
    pub rejected: u64,
}

/// As partes de um telefone que se escolhem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DeviceArea {
    /// Mensagens, chamadas, contactos e a descrição do telefone.
    Records,
    Whatsapp,
    /// Fotografias, vídeos e áudio.
    Media,
    Other,
}

impl DeviceArea {
    pub const ALL: [Self; 4] = [Self::Records, Self::Whatsapp, Self::Media, Self::Other];

    /// O texto do contrato, o mesmo do JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Records => "RECORDS",
            Self::Whatsapp => "WHATSAPP",
            Self::Media => "MEDIA",
            Self::Other => "OTHER",
        }
    }

    /// A parte a que este caminho pertence.
    #[must_use]
    pub fn of(path: &str) -> Self {
        const MEDIA: [&str; 25] = [
            "jpg", "jpeg", "png", "gif", "webp", "heic", "heif", "bmp", "dng", "tif", "tiff",
            "mp4", "3gp", "3gpp", "mkv", "webm", "mov", "avi", "mp3", "m4a", "aac", "amr", "ogg",
            "opus", "wav",
        ];
        if is_query(path) {
            return Self::Records;
        }
        let lower = path.to_lowercase();
        // O WhatsApp Business também: `com.whatsapp.w4b`.
        if lower.contains("/whatsapp") || lower.contains("/com.whatsapp") {
            return Self::Whatsapp;
        }
        let extension = lower.rsplit_once('.').map(|(_, extension)| extension);
        if extension.is_some_and(|extension| MEDIA.contains(&extension)) {
            Self::Media
        } else {
            Self::Other
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_path_has_an_area() {
        use DeviceArea as A;
        for (path, area) in [
            ("content://sms", A::Records),
            ("shell://getprop", A::Records),
            ("/storage/emulated/0/WhatsApp/Media/a.jpg", A::Whatsapp),
            (
                "/storage/emulated/0/Android/media/com.whatsapp.w4b/x.db.crypt14",
                A::Whatsapp,
            ),
            ("/storage/emulated/0/DCIM/Camera/1.JPG", A::Media),
            ("/storage/1234-ABCD/filme.mp4", A::Media),
            ("/storage/emulated/0/Download/a.pdf", A::Other),
            ("/storage/emulated/0/sem_extensao", A::Other),
        ] {
            assert_eq!(A::of(path), area, "{path}");
        }
    }

    #[test]
    fn names_are_written_as_the_contract_has_them() {
        use DeviceFailure as F;
        for area in DeviceArea::ALL {
            assert_eq!(serde_json::to_value(area).unwrap(), area.as_str());
        }
        for failure in [
            F::NotFound,
            F::SeveralDevices,
            F::NotAuthorised,
            F::Busy,
            F::NoAccess,
            F::Lost,
            F::OtherDevice,
            F::TooManyFiles,
            F::WorkerFailed,
        ] {
            assert_eq!(serde_json::to_value(failure).unwrap(), failure.as_str());
        }
    }
}
