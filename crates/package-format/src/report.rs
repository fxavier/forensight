//! `report.json`: o que se importou para um caso, com que método e resultado, o que se marcou, e a sua custódia.
//!
//! É JSON canónico (RFC 8785) e não diz quando foi feito: a mesma entrada dá os mesmos bytes. Para o
//! escrever de uma vez, sem uma segunda cópia em memória, **os campos de cada tipo estão por ordem
//! alfabética do seu nome em JSON**; um teste compara o resultado com a forma canónica.

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use serde_json::Value;

/// Um relatório inteiro.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(title = "Report", extend(
    "$id" = "forensight/report/1.3",
    "allOf" = [
        {
            "if": {"properties": {"reportVersion": {"const": "1.1"}}},
            "then": {"not": {"required": ["markedFiles"]}},
            "else": {"required": ["markedFiles"]}
        },
        {
            "if": {"properties": {"reportVersion": {"const": "1.3"}}},
            "then": {
                "required": ["hashLists"],
                "properties": {"markedFiles": {"items": {"required": ["hashComparison"]}}}
            },
            "else": {
                "not": {"required": ["hashLists"]},
                "properties": {"markedFiles": {"items": {"not": {"required": ["hashComparison"]}}}}
            }
        }
    ]
)))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Report {
    /// As análises de onde vêm os registos de `records`, e só essas.
    pub analyses: Vec<ReportAnalysis>,
    pub anchoring: ReportAnchoring,
    pub case: ReportCase,
    pub custody: ReportCustody,
    /// Importações do caso que não estão em `imports`, e porquê.
    pub excluded: Vec<ExcludedImport>,
    /// As listas de hashes em uso no caso, com que se compararam os ficheiros marcados, pela ordem em que entraram. Só
    /// a versão 1.3 tem este campo, e tem-no sempre.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(test, schemars(with = "Vec<ReportHashList>"))]
    pub hash_lists: Option<Vec<ReportHashList>>,
    pub imports: Vec<ReportImport>,
    pub limitations: Vec<Limitation>,
    /// Os ficheiros que alguém marcou, pela ordem em que entraram no caso. A versão 1.1 não tem este campo, e as
    /// outras têm-no sempre.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(test, schemars(with = "Vec<ReportMarkedFile>"))]
    pub marked_files: Option<Vec<ReportMarkedFile>>,
    /// Só o que alguém marcou. Primeiro o que está nas bases, e depois o que se recuperou; em cada parte, por data.
    pub records: Vec<ReportRecord>,
    pub report_version: ReportVersion,
    pub software: Software,
    /// Verificações da evidência já seladas, de todo o caso.
    pub verifications: Vec<ReportVerification>,
}

impl Report {
    /// Os bytes de `report.json`.
    ///
    /// # Errors
    /// Só se faltar memória: todos os tipos têm forma em JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Lê um relatório de qualquer versão, e só com os campos que ela tem.
    ///
    /// # Errors
    /// Se não for um relatório, ou se tiver um campo a mais ou a menos para a versão que diz ser.
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        let report: Self = serde_json::from_str(text)?;
        let version = report.report_version;
        if (version == ReportVersion::V1_1) == report.marked_files.is_some() {
            return Err(serde_json::Error::custom(
                "markedFiles does not agree with reportVersion",
            ));
        }
        let compared = version == ReportVersion::V1_3;
        let mut files = report.marked_files.iter().flatten();
        if report.hash_lists.is_some() != compared
            || files.any(|file| file.hash_comparison.is_some() != compared)
        {
            return Err(serde_json::Error::custom(
                "hash lists do not agree with reportVersion",
            ));
        }
        Ok(report)
    }
}

/// Se o campo existe, tem de ter uma lista: um `null` também era um campo a mais num relatório 1.1.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(from: D) -> Result<Option<T>, D::Error> {
    T::deserialize(from).map(Some)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum ReportVersion {
    #[serde(rename = "1.1")]
    V1_1,
    /// Com `markedFiles`.
    #[serde(rename = "1.2")]
    V1_2,
    /// Com `hashLists` e, em cada ficheiro marcado, `hashComparison`.
    #[serde(rename = "1.3")]
    V1_3,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Software {
    pub product: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportCase {
    pub classification: String,
    pub created_at: String,
    pub id: String,
    pub number: String,
    pub process_number: Option<String>,
    pub reference: String,
    pub status: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportImport {
    /// Texto livre, nunca validado.
    pub authorization_reference: Option<String>,
    /// Pastas de um telefone que se abriram e vieram sem nada: vazias, ou que ele não conseguiu ler. Não são
    /// itens nem falhas. O número, também o das extrações sem ficheiros, está na custódia.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bare_folders: Vec<String>,
    /// `CONFIRMED`: por quem importou, e não por outra pessoa.
    pub clearance: String,
    pub counts: Counts,
    pub created_at: String,
    pub finished_at: Option<String>,
    /// Pela ordem do plano. Nenhum é omitido.
    pub items: Vec<ReportItem>,
    pub method: ImportMethod,
    pub operator: String,
    pub plan_hash: String,
    /// Texto livre, nunca validado.
    pub purpose: Option<String>,
    pub session_id: String,
    pub source_description: String,
    pub status: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Counts {
    pub acquired: u64,
    /// Tentados, ou recusados, sem serem adquiridos.
    pub failed: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportMethod {
    pub provider_id: String,
    pub provider_version: String,
    /// `IMPORT` ou `ACQUISITION`.
    pub source_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportItem {
    /// O mesmo nos ficheiros que só fazem sentido juntos, como uma base SQLite e o seu `-wal`.
    pub group_id: Option<String>,
    /// Milissegundos desde 1970, como o sistema de ficheiros o dizia ao planear.
    pub modified_at_ms: Option<i64>,
    pub object: Option<ReportObject>,
    pub outcome: String,
    /// Onde estava no computador que importou.
    pub path: String,
    pub plan_item_id: String,
    pub reason_code: Option<String>,
    /// Ao planear.
    pub size_bytes: u64,
}

/// O que ficou no cofre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportObject {
    pub acquired_at: String,
    /// `HOST_ONLY`: calculado só por quem importou.
    pub hash_origin: String,
    /// Todas as vezes em que não passou numa verificação.
    pub incidents: Vec<Incident>,
    pub object_id: String,
    /// `null` só em quarentena: o que se leu não é de confiança.
    pub sha256: Option<String>,
    pub size_bytes: Option<u64>,
    /// `SEALED` ou `QUARANTINED`.
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Incident {
    pub detected_at: String,
    pub detected_by: String,
    pub reason_code: String,
}

/// Uma importação que ficou de fora. Só se diz qual é, e não o que tem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExcludedImport {
    pub created_at: String,
    pub reason: Exclusion,
    pub session_id: String,
    pub source_description: String,
    pub total: u64,
    pub voided: Option<ReportVoid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Exclusion {
    /// Quem exportou não a escolheu.
    NotSelected,
    /// Ainda estava a decorrer.
    Running,
    /// Foi anulada por um responsável: nunca entra.
    Voided,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportVoid {
    pub at: String,
    pub by: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportVerification {
    pub checked: u32,
    pub failed: u32,
    pub finished_at: String,
    /// `null` se foi todo o caso.
    pub object_id: Option<String>,
    pub quarantined: u32,
    pub result: String,
    pub started_at: String,
    pub total: u32,
    pub verified_by: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportCustody {
    /// Onde a cadeia se parte. `null` se confere.
    pub broken: Option<BrokenAt>,
    /// Todos, por ordem.
    pub events: Vec<ReportEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrokenAt {
    pub kind: String,
    pub seq: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportEvent {
    pub event_hash: String,
    /// O conteúdo que o hash cobre. Se `withheld`, `detail` é só o seu hash: a cadeia confirma-se na mesma.
    pub payload: Value,
    pub prev_hash: String,
    pub seq: i64,
    /// O evento é de uma importação que ficou de fora.
    pub withheld: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportAnchoring {
    /// O último ponto de controlo que alguém declarou ter guardado fora do computador.
    pub last_anchor: Option<ReportAnchor>,
    /// Se a custódia ainda tem o que este computador assinou: `CONSISTENT`, `REGRESSED`,
    /// `DAMAGED` ou `UNKNOWN`.
    pub signed: String,
    /// Eventos depois dele.
    pub unanchored: u32,
    pub unanchored_since: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportAnchor {
    pub declared_at: String,
    pub declared_by: String,
    pub event_hash: String,
    /// Onde essa pessoa disse que ficou.
    pub location: String,
    /// Se a custódia ainda tem esse evento. Se não, não cobre nada.
    pub matches_custody: bool,
    pub public_key: String,
    pub seq: i64,
    pub signature: String,
}

/// Uma leitura de uma base de dados.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportAnalysis {
    /// Leu-se tudo, e não ficou nenhum aviso de que pode faltar alguma coisa.
    pub complete: bool,
    pub finished_at: Option<String>,
    pub id: String,
    /// Se houve um ficheiro `-journal`: `NONE`, `INCLUDED` ou `UNAVAILABLE`.
    pub journal: String,
    /// SHA-256 do módulo que leu a base.
    pub module_hash: String,
    /// O que se deve saber ao ler o que esta base tem.
    pub notes: Vec<ReportNote>,
    pub object_id: String,
    pub parser_name: String,
    pub parser_version: String,
    pub session_id: String,
    /// O nome que tinha no telefone, se se souber; senão, o do computador que importou.
    pub source_path: String,
    pub started_at: String,
    pub started_by: String,
    pub status: String,
    pub stop_reason: Option<String>,
    /// O mesmo que `journal`, para o `-wal`.
    pub wal: String,
}

/// Um aviso de uma análise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportNote {
    pub code: String,
    pub count: u64,
    /// O nome da tabela, ou vazio.
    pub subject: String,
}

/// Uma mensagem, uma chamada, um contacto ou uma pessoa de um grupo que alguém marcou, como está na base. `null` é
/// sempre «não se sabe».
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportRecord {
    pub analysis_id: String,
    /// `ANDROID`, `IPHONE` ou `WHATSAPP`.
    pub application: Option<String>,
    pub chat: Option<String>,
    pub chat_name: Option<String>,
    /// `INCOMING` ou `OUTGOING`.
    pub direction: Option<String>,
    /// `null` também se for impossível: 2^53 ou mais.
    pub duration_seconds: Option<i64>,
    pub files: Vec<ReportFile>,
    pub id: i64,
    /// `MESSAGE`, `CALL`, `MEMBER` ou `CONTACT`.
    pub kind: String,
    /// Está na base tal como ela se abre. Se não, foi recuperado, e pode ter erros.
    pub live: bool,
    pub mark: ReportMark,
    /// O nome que a própria base lhe dá.
    pub name: Option<String>,
    /// Os que os contactos da mesma importação dão aos números.
    pub names: Vec<ReportName>,
    pub number: Option<String>,
    /// O número veio de uma linha apagada, e pode não ser o certo.
    pub number_recovered: bool,
    /// `LIVE`, `WAL_ONLY`, `WAL_MODIFIED`, `SUPERSEDED` ou `RECOVERED`.
    pub origin: String,
    pub place: ReportPlace,
    /// Apagada no telefone, que ainda a guardava.
    pub recently_deleted: bool,
    pub recipients: Option<String>,
    pub service: Option<String>,
    pub state: Option<String>,
    /// Num recuperado, se ainda há na base uma linha com o mesmo número.
    pub still_live: Option<bool>,
    pub subject: Option<String>,
    pub table: String,
    pub text: Option<String>,
    /// `RECOVERED`, `PARTIAL` ou `UNKNOWN`.
    pub text_note: Option<String>,
    pub text_unreadable: bool,
    /// Milissegundos desde 1970, em UTC. `null` também se for impossível: 2^53 ou mais, para qualquer dos lados.
    pub time_ms: Option<i64>,
    /// `SECOND` ou `MILLISECOND`: a unidade em que a base a conta.
    pub time_precision: Option<String>,
    /// A data como está na base.
    pub time_raw: Option<String>,
    /// Falta uma parte da linha.
    pub truncated: bool,
    pub video: Option<bool>,
}

/// Se se leram os bytes de um ficheiro para saber o que é. Vale a última vez em que se conseguiu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Identification {
    /// Leram-se. O formato pode ser `UNKNOWN`.
    Read,
    /// Tentou-se, e nunca se conseguiu ler o ficheiro.
    Unreadable,
    /// Não há registo de se ter tentado.
    Pending,
}

/// Uma lista de hashes trazida de fora para o caso. Não é evidência. Os hashes dela não estão aqui.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportHashList {
    pub added_at: String,
    pub added_by: String,
    /// Quantos SHA-256 diferentes tem.
    pub hashes: u64,
    pub id: String,
    /// Linhas do ficheiro que não eram um SHA-256, e que não contam.
    pub invalid_lines: u64,
    pub name: String,
    /// De onde veio, segundo quem a trouxe.
    pub origin: String,
    /// Linhas com um hash que já lá estava.
    pub repeated: u64,
    /// O do ficheiro da lista, tal como se leu.
    pub sha256: String,
    pub size_bytes: u64,
    pub version: Option<String>,
}

/// Porque o hash de um ficheiro não serve para o comparar com uma lista.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum HashObstacle {
    /// É de um backup cifrado de iPhone: o hash é o do ficheiro cifrado.
    EncryptedBackup,
    /// É de um backup de iPhone por abrir: não se sabe se está cifrado.
    UnopenedBackup,
}

/// Um ficheiro marcado, comparado com as listas de `hashLists`. Estar numa lista não diz o que o ficheiro é, e não
/// estar em nenhuma não diz nada dele.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HashComparison {
    /// `null` se o hash se pode comparar.
    pub incomparable: Option<HashObstacle>,
    /// O `id` de cada lista onde está, pela ordem de `hashLists`.
    pub lists: Vec<String>,
}

/// Um ficheiro que alguém marcou. O conteúdo não está aqui. `encryption`, `format`, `nameMatch` e `partial` existem
/// todos se `identification` é `READ`, e senão são todos `null`, e `proof` também.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportMarkedFile {
    /// `ENCRYPTED`, só com a prova em `proof`; `POSSIBLE`, só num formato `UNKNOWN`; ou `NOT_SEEN`, que não quer dizer que não esteja cifrado.
    pub encryption: Option<String>,
    /// O que se reconheceu nos bytes, sem contar com o nome. `UNKNOWN` se não se reconheceu, `EMPTY` se está vazio.
    pub format: Option<String>,
    /// Só na versão 1.3, e então sempre.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(test, schemars(with = "HashComparison"))]
    pub hash_comparison: Option<HashComparison>,
    pub identification: Identification,
    pub mark: ReportMark,
    /// A extensão comparada com `format`: `MATCH`, `MISMATCH`, `NO_EXTENSION` ou `UNKNOWN`.
    pub name_match: Option<String>,
    /// O mesmo de `imports`, com o hash e o tamanho com que foi selado.
    pub object_id: String,
    /// O domínio e o caminho no telefone, se vem de um backup de iPhone já aberto.
    pub original_path: Option<String>,
    /// Reconheceu-se o formato, mas falta uma parte, ou não se leu tudo o que podia dizer mais.
    pub partial: Option<bool>,
    /// Onde estava quando se importou.
    pub path: String,
    /// O que na estrutura do ficheiro prova a cifra. Só com `ENCRYPTED`, e então sempre.
    pub proof: Option<String>,
    pub session_id: String,
    pub sha256: String,
    pub size_bytes: u64,
}

/// Quem marcou um registo ou um ficheiro, e o que escreveu. Não faz parte da evidência.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportMark {
    pub at: String,
    pub by: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportName {
    /// Outra base da mesma importação dá-lhe o mesmo nome.
    pub elsewhere: bool,
    /// O número tem mais nomes do que os que aqui estão.
    pub more: bool,
    pub name: String,
    pub number: String,
    /// É o que a pessoa deu a si própria, e não o que lhe deu o dono do telefone.
    pub own: bool,
    /// A base de contactos de onde veio.
    pub path: String,
    /// O contacto foi apagado, ou não se sabe ao certo se o nome é deste número.
    pub uncertain: bool,
}

/// Onde estava na base, para se poder confirmar com outro programa.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportPlace {
    pub offset: u32,
    pub page: u32,
    pub row_number: Option<String>,
    /// `BASE_REPLACED`, `WAL_OLD`, `WAL_UNCOMMITTED` ou `JOURNAL`, se a página é uma versão antiga.
    pub version: Option<String>,
    /// O byte desse ficheiro onde a página começa. `null` também se for impossível: 2^53 ou mais.
    pub version_offset: Option<u64>,
}

/// O ficheiro de uma mensagem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportFile {
    pub caption: Option<String>,
    /// Se o conteúdo é o que a mensagem diz.
    pub confirmed: Option<bool>,
    pub kind: String,
    pub mime: Option<String>,
    pub name: Option<String>,
    /// Só se `state` for `PRESENT`. O hash está em `imports`.
    pub object_id: Option<String>,
    /// Numa importação que ficou de fora há outro ficheiro com este nome, ou com o conteúdo que a
    /// mensagem diz. Se `state` for `AMBIGUOUS` ou `EXCLUDED`, é sempre `false`, e não quer dizer nada.
    pub other_excluded: bool,
    /// Onde a aplicação diz que está.
    pub path: Option<String>,
    /// O que aqui está veio de uma linha apagada, e pode não ser desta mensagem.
    pub recovered: bool,
    /// O que a mensagem diz. `null` também se for impossível: 2^53 ou mais.
    pub size_bytes: Option<u64>,
    /// `PRESENT`, `MISSING`, `AMBIGUOUS`, ou `EXCLUDED` se só numa importação que ficou de fora há algum com
    /// este nome, ou com o conteúdo que a mensagem diz.
    pub state: String,
}

/// O que o relatório não prova.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Limitation {
    pub code: String,
    pub text: String,
}

#[cfg(test)]
mod tests {
    use domain_custody::canonical;
    use serde_json::json;

    use super::*;

    fn text(value: &str) -> String {
        value.to_owned()
    }

    /// Com um de cada, para que todos os campos sejam comparados.
    fn report() -> Report {
        let void = ReportVoid {
            at: text("a"),
            by: text("b"),
            reason: text("Engano\n\"x\" \u{1f}\u{20ac}"),
        };
        Report {
            analyses: vec![ReportAnalysis {
                complete: true,
                finished_at: None,
                id: text("a"),
                journal: text("NONE"),
                module_hash: text("b"),
                notes: vec![ReportNote {
                    code: text("a"),
                    count: 1,
                    subject: text("b"),
                }],
                object_id: text("c"),
                parser_name: text("sqlite"),
                parser_version: text("d"),
                session_id: text("e"),
                source_path: text("f"),
                started_at: text("g"),
                started_by: text("h"),
                status: text("COMPLETED"),
                stop_reason: None,
                wal: text("NONE"),
            }],
            anchoring: ReportAnchoring {
                last_anchor: Some(ReportAnchor {
                    declared_at: text("a"),
                    declared_by: text("b"),
                    event_hash: text("c"),
                    location: text("d"),
                    matches_custody: true,
                    public_key: text("e"),
                    seq: 1,
                    signature: text("f"),
                }),
                signed: text("CONSISTENT"),
                unanchored: 1,
                unanchored_since: None,
            },
            case: ReportCase {
                classification: text("a"),
                created_at: text("b"),
                id: text("c"),
                number: text("d"),
                process_number: None,
                reference: text("e"),
                status: text("f"),
                title: text("g"),
            },
            custody: ReportCustody {
                broken: Some(BrokenAt {
                    kind: text("ALTERED"),
                    seq: 1,
                }),
                events: vec![ReportEvent {
                    event_hash: text("a"),
                    payload: json!({"id": "1", "detail": {"b": 1, "a": null}}),
                    prev_hash: text("b"),
                    seq: 1,
                    withheld: false,
                }],
            },
            excluded: vec![ExcludedImport {
                created_at: text("a"),
                reason: Exclusion::Voided,
                session_id: text("b"),
                source_description: text("c"),
                total: 2,
                voided: Some(void),
            }],
            hash_lists: Some(vec![ReportHashList {
                added_at: text("a"),
                added_by: text("b"),
                hashes: 1,
                id: text("c"),
                invalid_lines: 2,
                name: text("d"),
                origin: text("e"),
                repeated: 3,
                sha256: text("f"),
                size_bytes: 4,
                version: Some(text("g")),
            }]),
            imports: vec![ReportImport {
                authorization_reference: None,
                bare_folders: vec![text("/ação/")],
                clearance: text("a"),
                counts: Counts {
                    acquired: 1,
                    failed: 0,
                    total: 1,
                },
                created_at: text("b"),
                finished_at: None,
                items: vec![ReportItem {
                    group_id: None,
                    modified_at_ms: Some(-1),
                    object: Some(ReportObject {
                        acquired_at: text("a"),
                        hash_origin: text("HOST_ONLY"),
                        incidents: vec![Incident {
                            detected_at: text("a"),
                            detected_by: text("b"),
                            reason_code: text("c"),
                        }],
                        object_id: text("b"),
                        sha256: None,
                        size_bytes: Some(3),
                        state: text("c"),
                    }),
                    outcome: text("a"),
                    path: text("/ação"),
                    plan_item_id: text("b"),
                    reason_code: None,
                    size_bytes: 3,
                }],
                method: ImportMethod {
                    provider_id: text("a"),
                    provider_version: text("b"),
                    source_type: text("IMPORT"),
                },
                operator: text("c"),
                plan_hash: text("d"),
                purpose: None,
                session_id: text("e"),
                source_description: text("f"),
                status: text("g"),
            }],
            limitations: vec![Limitation {
                code: text("a"),
                text: text("b"),
            }],
            marked_files: Some(vec![ReportMarkedFile {
                encryption: Some(text("ENCRYPTED")),
                format: Some(text("ZIP")),
                hash_comparison: Some(HashComparison {
                    incomparable: Some(HashObstacle::EncryptedBackup),
                    lists: vec![text("c")],
                }),
                identification: Identification::Read,
                mark: ReportMark {
                    at: text("a"),
                    by: text("b"),
                    note: Some(text("c")),
                },
                name_match: Some(text("MATCH")),
                object_id: text("a"),
                original_path: Some(text("b")),
                partial: Some(false),
                path: text("c"),
                proof: Some(text("ZIP_ENTRY")),
                session_id: text("d"),
                sha256: text("e"),
                size_bytes: 1,
            }]),
            records: vec![ReportRecord {
                analysis_id: text("a"),
                application: None,
                chat: None,
                chat_name: None,
                direction: None,
                duration_seconds: Some(1),
                files: vec![ReportFile {
                    caption: None,
                    confirmed: None,
                    kind: text("IMAGE"),
                    mime: None,
                    name: None,
                    object_id: None,
                    other_excluded: false,
                    path: None,
                    recovered: false,
                    size_bytes: Some(1),
                    state: text("MISSING"),
                }],
                id: 1,
                kind: text("MESSAGE"),
                live: true,
                mark: ReportMark {
                    at: text("a"),
                    by: text("b"),
                    note: None,
                },
                name: None,
                names: vec![ReportName {
                    elsewhere: false,
                    more: false,
                    name: text("a"),
                    number: text("b"),
                    own: false,
                    path: text("c"),
                    uncertain: false,
                }],
                number: None,
                number_recovered: false,
                origin: text("LIVE"),
                place: ReportPlace {
                    offset: 1,
                    page: 2,
                    row_number: None,
                    version: None,
                    version_offset: Some(1),
                },
                recently_deleted: false,
                recipients: None,
                service: None,
                state: None,
                still_live: None,
                subject: None,
                table: text("sms"),
                text: Some(text("Olá 👍")),
                text_note: None,
                text_unreadable: false,
                time_ms: Some(1),
                time_precision: None,
                time_raw: None,
                truncated: false,
                video: None,
            }],
            report_version: ReportVersion::V1_3,
            software: Software {
                product: text("a"),
                version: text("b"),
            },
            verifications: vec![ReportVerification {
                checked: 1,
                failed: 0,
                finished_at: text("a"),
                object_id: None,
                quarantined: 0,
                result: text("b"),
                started_at: text("c"),
                total: 1,
                verified_by: text("d"),
            }],
        }
    }

    #[test]
    fn a_report_is_written_in_its_canonical_form() {
        let report = report();
        let json = report.to_json().unwrap();
        let value: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(canonical(&value).unwrap(), json);
        assert_eq!(Report::from_json(&json).unwrap(), report);
    }

    /// Cada versão só com os seus campos: o que foi acrescentado depois não passa por um relatório antigo.
    #[test]
    fn a_version_only_has_its_own_fields() {
        let new = report();
        let old = Report {
            hash_lists: None,
            marked_files: None,
            report_version: ReportVersion::V1_1,
            ..new.clone()
        };
        let written = old.to_json().unwrap();
        assert!(!written.contains("markedFiles"));
        assert_eq!(Report::from_json(&written).unwrap(), old);
        let value: Value = serde_json::from_str(&written).unwrap();
        assert_eq!(canonical(&value).unwrap(), written);

        let compared = serde_json::to_value(&new.marked_files).unwrap();
        let mut plain = compared.clone();
        plain[0].as_object_mut().unwrap().remove("hashComparison");
        let mut empty = compared.clone();
        empty[0]["hashComparison"] = Value::Null;
        let lists = serde_json::to_value(&new.hash_lists).unwrap();
        let (none, null) = (json!([]), Value::Null);
        for (version, files, lists, accepted) in [
            ("1.1", None, None, true),
            ("1.1", Some(&plain), None, false),
            ("1.1", Some(&none), None, false),
            ("1.1", Some(&null), None, false),
            ("1.1", None, Some(&none), false),
            ("1.2", Some(&plain), None, true),
            ("1.2", Some(&none), None, true),
            ("1.2", None, None, false),
            ("1.2", Some(&null), None, false),
            ("1.2", Some(&compared), None, false),
            ("1.2", Some(&empty), None, false),
            ("1.2", Some(&plain), Some(&lists), false),
            ("1.2", Some(&plain), Some(&none), false),
            ("1.2", Some(&plain), Some(&null), false),
            ("1.3", Some(&compared), Some(&lists), true),
            ("1.3", Some(&none), Some(&none), true),
            ("1.3", None, Some(&lists), false),
            ("1.3", Some(&compared), None, false),
            ("1.3", Some(&compared), Some(&null), false),
            ("1.3", Some(&plain), Some(&lists), false),
            ("1.3", Some(&empty), Some(&lists), false),
            ("1.4", Some(&compared), Some(&lists), false),
        ] {
            let mut changed = value.clone();
            changed["reportVersion"] = version.into();
            for (name, field) in [("markedFiles", files), ("hashLists", lists)] {
                if let Some(field) = field {
                    changed[name] = field.clone();
                }
            }
            let read = Report::from_json(&changed.to_string());
            assert_eq!(read.is_ok(), accepted, "{version} {files:?} {lists:?}");
        }
    }
}
