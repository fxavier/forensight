//! Envelopes JSON trocados entre a aplicação e o broker.

use std::{fmt, num::NonZeroU64};

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{DeserializeOwned, IgnoredAny},
};

use crate::values::{Id, InvalidValue, MessageType, ProtocolVersion, Timestamp};

/// Conteúdo de uma mensagem, ainda por interpretar.
pub type Payload = serde_json::Map<String, serde_json::Value>;

/// Tipo da primeira mensagem de cada lado.
pub const HELLO: &str = "hello";
/// Tipo do sinal de vida do broker.
pub const HEARTBEAT: &str = "heartbeat";

/// Declara o valor fixo de `kind`, para que cada envelope só aceite o seu.
macro_rules! kind {
    ($name:ident, $variant:ident) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        #[cfg_attr(test, derive(schemars::JsonSchema), schemars(inline))]
        pub enum $name {
            $variant,
        }
    };
}

kind!(RequestKind, Request);
kind!(ResponseKind, Response);
kind!(EventKind, Event);
kind!(AckKind, Ack);

/// Pedido. Campos desconhecidos são rejeitados.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Request {
    pub protocol_version: ProtocolVersion,
    pub kind: RequestKind,
    #[serde(rename = "type")]
    pub message_type: MessageType,
    pub request_id: Id,
    pub correlation_id: Id,
    pub payload: Payload,
}

/// Resposta a um pedido, com o mesmo `requestId`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
// O `oneOf` gerado deixaria passar um `payload` inválido ao lado de um `error` válido.
#[cfg_attr(test, schemars(extend("not" = {"required": ["payload", "error"]})))]
pub struct Response {
    pub protocol_version: ProtocolVersion,
    pub kind: ResponseKind,
    #[serde(rename = "type")]
    pub message_type: MessageType,
    pub request_id: Id,
    #[serde(
        default,
        deserialize_with = "crate::values::not_null",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(test, schemars(with = "Id"))]
    pub correlation_id: Option<Id>,
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// Ou `payload` ou `error`, nunca os dois.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum Outcome {
    Payload(Payload),
    Error(Failure),
}

/// Falha de um pedido.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Failure {
    pub code: ErrorCode,
    pub retryable: bool,
    #[serde(
        default,
        deserialize_with = "crate::values::not_null",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(test, schemars(with = "ErrorDetail"))]
    pub detail: Option<ErrorDetail>,
}

/// Explicação curta. Nunca contém segredos, caminhos nem conteúdo de evidência.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(with = "String", inline, extend("maxLength" = 500)))]
pub struct ErrorDetail(String);

impl TryFrom<String> for ErrorDetail {
    type Error = InvalidValue;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        if text.chars().count() <= 500 {
            Ok(Self(text))
        } else {
            Err(InvalidValue("error detail"))
        }
    }
}

impl From<ErrorDetail> for String {
    fn from(detail: ErrorDetail) -> Self {
        detail.0
    }
}

/// Códigos estáveis de `docs/06-INTEGRATION-CONTRACTS.md`, secção 12.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum ErrorCode {
    DeviceNotFound,
    DeviceDisconnected,
    PermissionRequired,
    PermissionDenied,
    UnsupportedDevice,
    UnsupportedMethod,
    NotAuthenticated,
    NotAuthorized,
    ReauthenticationRequired,
    OutOfScope,
    PlanChanged,
    GrantInvalid,
    GrantConsumed,
    Cancelled,
    StorageFull,
    StorageUnavailable,
    KeyUnavailable,
    IntegrityCheckFailed,
    CustodyBroken,
    CheckpointRegression,
    ParserTimeout,
    ParserResourceLimit,
    ParserProtocolViolation,
    ProtocolVersionMismatch,
    ProtocolViolation,
    InternalError,
}

/// Evento. Campos desconhecidos são ignorados.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Event {
    pub protocol_version: ProtocolVersion,
    pub kind: EventKind,
    #[serde(rename = "type")]
    pub message_type: MessageType,
    pub correlation_id: Id,
    pub sequence: NonZeroU64,
    pub occurred_at: Timestamp,
    pub payload: Payload,
}

/// Confirma todos os eventos da correlação até `sequence`, inclusive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Ack {
    pub protocol_version: ProtocolVersion,
    pub kind: AckKind,
    pub correlation_id: Id,
    pub sequence: NonZeroU64,
}

/// Qualquer mensagem do canal.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(title = "IPC envelope", extend("$id" = "forensight/ipc-envelope/1.0")))]
pub enum Message {
    Request(Request),
    Response(Response),
    Event(Event),
    Ack(Ack),
}

/// `hello` da aplicação.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HelloRequest {
    pub product_version: String,
    pub nonce: Id,
}

/// `hello` do broker. `peer_nonce` repete o da aplicação.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloResponse {
    pub product_version: String,
    pub nonce: Id,
    pub peer_nonce: Id,
}

/// Porque uma mensagem foi rejeitada. Nunca inclui o conteúdo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    Malformed,
    VersionMismatch,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Malformed => "malformed message",
            Self::VersionMismatch => "unsupported protocol version",
        })
    }
}

impl std::error::Error for DecodeError {}

/// O bastante para escolher o envelope e distinguir a versão errada do resto.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Head {
    protocol_version: String,
    kind: String,
    #[serde(default, deserialize_with = "present")]
    payload: bool,
    #[serde(default, deserialize_with = "present")]
    error: bool,
}

/// O campo existe, mesmo que seja `null`.
fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    IgnoredAny::deserialize(deserializer).map(|_| true)
}

impl Message {
    /// Interpreta uma mensagem recebida.
    ///
    /// # Errors
    /// Se a versão maior não for suportada ou se a mensagem não cumprir o contrato.
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        // O serde não valida o UTF-8 dos campos que ignora.
        let text = str::from_utf8(bytes).map_err(|_| DecodeError::Malformed)?;
        let head: Head = parse(text)?;
        ProtocolVersion::try_from(head.protocol_version)
            .map_err(|_| DecodeError::VersionMismatch)?;
        match head.kind.as_str() {
            "request" => parse(text).map(Self::Request),
            // O `flatten` ficaria com o primeiro dos dois e ignoraria o outro.
            "response" if head.payload && head.error => Err(DecodeError::Malformed),
            "response" => parse(text).map(Self::Response),
            "event" => parse(text).map(Self::Event),
            "ack" => parse(text).map(Self::Ack),
            _ => Err(DecodeError::Malformed),
        }
    }
}

fn parse<T: DeserializeOwned>(text: &str) -> Result<T, DecodeError> {
    serde_json::from_str(text).map_err(|_| DecodeError::Malformed)
}

/// Interpreta o conteúdo de uma mensagem.
///
/// # Errors
/// Se o conteúdo não corresponder a `T`.
pub fn from_payload<T: DeserializeOwned>(payload: Payload) -> Result<T, DecodeError> {
    serde_json::from_value(payload.into()).map_err(|_| DecodeError::Malformed)
}

/// Converte um valor no conteúdo de uma mensagem.
///
/// # Errors
/// Se `value` não for representado por um objeto JSON.
pub fn to_payload(value: &impl Serialize) -> Result<Payload, DecodeError> {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::Object(payload)) => Ok(payload),
        _ => Err(DecodeError::Malformed),
    }
}

impl Request {
    #[must_use]
    pub fn new(message_type: MessageType, correlation_id: Id, payload: Payload) -> Self {
        Self {
            protocol_version: ProtocolVersion::current(),
            kind: RequestKind::Request,
            message_type,
            request_id: Id::random(),
            correlation_id,
            payload,
        }
    }

    /// Resposta a este pedido.
    #[must_use]
    pub fn respond(&self, outcome: Outcome) -> Response {
        Response {
            protocol_version: ProtocolVersion::current(),
            kind: ResponseKind::Response,
            message_type: self.message_type.clone(),
            request_id: self.request_id,
            correlation_id: Some(self.correlation_id),
            outcome,
        }
    }

    /// Resposta de falha, sem detalhe e sem repetição.
    #[must_use]
    pub fn fail(&self, code: ErrorCode) -> Response {
        self.respond(Outcome::Error(Failure {
            code,
            retryable: false,
            detail: None,
        }))
    }
}
