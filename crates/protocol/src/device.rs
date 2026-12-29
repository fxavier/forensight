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

/// Pedido do broker ao worker: um backup completo do iPhone. A resposta, [`DeviceBackedUp`], vem depois de
/// tudo o que ele enviar, em frames de dados com um [`BackupPiece`] cada um.
pub const DEVICE_BACKUP: &str = "device.backup";
/// Pedido do broker ao worker: põe ou tira a palavra-passe do backup do iPhone. Enquanto espera por quem tem de
/// escrever o código no ecrã, envia frames de dados vazios.
pub const DEVICE_PASSWORD: &str = "device.password";

/// `providerId` da extração de um Android por USB (ADR-016).
pub const ANDROID_PROVIDER: &str = "android.adb.usb";
/// `providerId` da extração de um iPhone por backup (ADR-026).
pub const IOS_PROVIDER: &str = "ios.backup.usb";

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
    /// Só num Android, tal como o seguinte.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub android_version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub security_patch: String,
    pub serial: String,
    /// O relógio do telefone, em milissegundos desde 1970.
    pub clock_ms: Option<i64>,
    /// Quantos utilizadores ou perfis tem um Android além do principal, que é o único que se lê. `None` se
    /// não se sabe.
    #[serde(
        default,
        deserialize_with = "crate::values::not_null",
        skip_serializing_if = "Option::is_none"
    )]
    pub other_users: Option<u32>,
    /// Quantas pastas de um Android se abriram e vieram sem nada, nem `.` nem `..`. O telefone responde assim a
    /// uma vazia, mas também a uma que não conseguiu ler: não são itens, e o número fica dito. Quais são está
    /// em [`DevicePlan::bare_folder_paths`].
    #[serde(
        default,
        deserialize_with = "crate::values::not_null",
        skip_serializing_if = "Option::is_none"
    )]
    pub bare_folders: Option<u64>,
    /// Só num iPhone.
    #[serde(
        default,
        deserialize_with = "crate::values::not_null",
        skip_serializing_if = "Option::is_none"
    )]
    pub iphone: Option<IphoneInfo>,
}

/// O que só um iPhone diz de si.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IphoneInfo {
    pub ios_version: String,
    /// O identificador do telefone, que dá o nome à pasta de um backup.
    pub udid: String,
    /// Se já tem uma palavra-passe do backup. `None` se ele não o disse.
    pub encrypts_backup: Option<bool>,
    /// Bytes ocupados no telefone. O backup costuma ter menos.
    pub used_bytes: Option<u64>,
}

impl IphoneInfo {
    /// O caminho, no caso, de um ficheiro do backup deste telefone.
    #[must_use]
    pub fn path(&self, file: &str) -> String {
        format!("iphone://{}/{file}", self.udid)
    }
}

/// O ficheiro que descreve o backup, escrito pelo worker com o que o iPhone diz de si, como faz o programa da
/// Apple. Só existe se o backup chegou ao fim, e é o item que se confirma no plano.
pub const BACKUP_INFO: &str = "Info.plist";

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
    /// Nenhum Android ligado, e falta neste computador o serviço da Apple que fala com um iPhone.
    AppleServiceMissing,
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
            Self::AppleServiceMissing => "APPLE_SERVICE_MISSING",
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
    /// Não é um item: é uma pasta que se abriu e veio sem nada. Ver [`DeviceInfo::bare_folders`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bare: bool,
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
    /// Em vez de ver o que há, tirar a este iPhone a palavra-passe que o programa lá pôs. O texto é só um
    /// [`PasswordChanged`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remove: Option<RemovePassword>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemovePassword {
    pub device_ref: DeviceRef,
    pub udid: String,
    pub password: Secret,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScanPartRequest {
    pub scan_id: Id,
    /// Bytes já recebidos.
    pub offset: usize,
}

/// Um pedaço de texto com um JSON por linha: primeiro o [`DeviceInfo`], depois cada [`FoundItem`]. Ou o que diz
/// [`ScanRequest::remove`].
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
    /// De onde saem as chaves com que um Android ou um iPhone reconhecem este computador: 32 bytes em
    /// hexadecimal. Não abrem nada do cofre.
    pub key: Secret,
    /// O telefone que se espera.
    pub device_ref: Option<DeviceRef>,
    /// Só este iPhone, a que já se ligou: a outro que lá esteja agora nem se fala.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub udid: Option<String>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackupRequest {
    /// O espaço que o iPhone pode ocupar neste computador.
    pub free_bytes: u64,
}

/// O que se conta por cada ficheiro de um iPhone, além do conteúdo: uma linha no caso e outras no journal.
pub const FILE_COST: u64 = 4096;

/// Resposta do worker a [`DEVICE_BACKUP`], depois de enviar tudo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceBackedUp {
    /// `null` se o iPhone disse que acabou.
    pub failure: Option<ReasonCode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChangePasswordRequest {
    pub password: Secret,
    /// `true` para a pôr num iPhone que não tenha nenhuma; `false` para tirar esta.
    pub set: bool,
}

/// Resposta do worker a [`DEVICE_PASSWORD`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PasswordChanged {
    pub change: PasswordChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PasswordChange {
    /// O iPhone disse que sim.
    Done,
    /// Disse que não, ou não se lhe pediu: nada mudou.
    Refused,
    /// Não respondeu, e pode ter mudado; ou, ao tirá-la, disse que estava bloqueado.
    Unknown,
    /// Não a tirou, mas diz que já não tem nenhuma.
    Absent,
}

/// O que vai chegando de um backup. Cada ficheiro é [`Self::File`], depois o conteúdo e [`Self::End`], sem nada de
/// outro pelo meio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupPiece<'a> {
    /// Ainda se espera pelo iPhone.
    Waiting,
    /// Quanto já se fez, em décimas de milésimo.
    Progress(u16),
    /// Começa um ficheiro, com o caminho que tem dentro da pasta do backup.
    File(&'a str),
    Content(&'a [u8]),
    /// `true` se o ficheiro veio inteiro.
    End(bool),
}

impl<'a> BackupPiece<'a> {
    #[must_use]
    pub fn encode(self) -> Vec<u8> {
        match self {
            Self::Waiting => Vec::new(),
            Self::Progress(done) => [&b"p"[..], &done.to_be_bytes()].concat(),
            Self::File(path) => [b"f", path.as_bytes()].concat(),
            Self::Content(bytes) => [b"c", bytes].concat(),
            Self::End(whole) => vec![b'e', u8::from(whole)],
        }
    }

    /// `None` se não for um destes.
    #[must_use]
    pub fn decode(piece: &'a [u8]) -> Option<Self> {
        let Some((tag, rest)) = piece.split_first() else {
            return Some(Self::Waiting);
        };
        Some(match (tag, rest) {
            (b'p', _) => Self::Progress(u16::from_be_bytes(rest.try_into().ok()?)),
            (b'f', _) => Self::File(str::from_utf8(rest).ok()?),
            (b'c', _) => Self::Content(rest),
            (b'e', [0]) => Self::End(false),
            (b'e', [1]) => Self::End(true),
            _ => return None,
        })
    }
}

/// O telefone de um plano, e o que se decidiu não extrair dele.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DevicePlan {
    pub device: DeviceInfo,
    /// O relógio deste computador quando se viu o do telefone.
    pub workstation_clock_ms: Option<i64>,
    pub omitted: Vec<OmittedArea>,
    /// Quem extrai aceitou pôr no iPhone, só durante o backup, uma palavra-passe gerada pelo programa.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub temporary_password: bool,
    /// As pastas de [`DeviceInfo::bare_folders`], se se escolheu alguma parte com ficheiros. A custódia só leva o
    /// número: elas estão no plano, e o hash dele prende-as.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bare_folder_paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OmittedArea {
    pub area: DeviceArea,
    pub files: u64,
    pub size_bytes: u64,
    /// Ficheiros e pastas que não se podem ler. Uma pasta pode ter de tudo lá dentro.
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
    fn pieces_of_a_backup_come_back_as_they_were() {
        use BackupPiece as P;
        for piece in [
            P::Waiting,
            P::Progress(10_000),
            P::File("3d/3d0d"),
            P::Content(&[0, 255]),
            P::Content(&[]),
            P::End(true),
            P::End(false),
        ] {
            assert_eq!(P::decode(&piece.encode()), Some(piece));
        }
        for bad in [&b"p1"[..], b"f\xff", b"e", b"e\x02", b"e\x01\x01", b"?"] {
            assert_eq!(P::decode(bad), None, "{bad:?}");
        }
    }

    /// Um plano de um Android tem o mesmo texto que tinha antes de haver iPhones.
    #[test]
    fn an_android_is_described_as_before() {
        let text = r#"{"manufacturer":"a","model":"b","androidVersion":"13","securityPatch":"x","serial":"s","clockMs":1}"#;
        let info: DeviceInfo = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_string(&info).unwrap(), text);
    }

    #[test]
    fn names_are_written_as_the_contract_has_them() {
        use DeviceFailure as F;
        for area in DeviceArea::ALL {
            assert_eq!(serde_json::to_value(area).unwrap(), area.as_str());
        }
        for failure in [
            F::NotFound,
            F::AppleServiceMissing,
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
