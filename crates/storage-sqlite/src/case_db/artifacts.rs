//! Mensagens e chamadas tiradas das linhas de uma análise.

use std::{
    collections::{HashMap, HashSet, hash_map::RandomState},
    hash::{BuildHasher, Hash as _, Hasher},
    ops::RangeInclusive,
};

use rusqlite::{
    OptionalExtension as _, Row, params,
    types::{Null, ValueRef},
};

use super::{
    CaseDb,
    analyses::{STILL_LIVE, VISIBLE, version},
    backups::ORIGINAL,
};
use crate::connection::StorageError;

/// Bytes de linhas de cada vez na memória.
const MAX_BYTES: usize = 16 << 20;

/// Uma linha lida, para tirar dela uma mensagem ou uma chamada.
#[derive(Debug)]
pub struct RawRow {
    pub id: i64,
    pub row_number: Option<i64>,
    pub truncated: bool,
    pub content: Vec<u8>,
}

/// O ficheiro de uma mensagem, como a aplicação do telefone o descreve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactMedia {
    pub kind: String,
    pub path: Option<String>,
    pub name: Option<String>,
    pub caption: Option<String>,
    pub mime: Option<String>,
    pub size: Option<u64>,
    /// Em hexadecimal.
    pub sha256: Option<String>,
    pub recovered: bool,
}

/// O ficheiro de uma mensagem, procurado no que está selado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaFile {
    Missing,
    /// Há vários com este nome, e são diferentes.
    Ambiguous,
    Found {
        object_id: String,
        path: String,
        /// Se o conteúdo é o que a mensagem diz. `None` se não se sabe.
        confirmed: Option<bool>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewArtifact {
    pub row_id: i64,
    /// `MESSAGE`, `CALL`, `MEMBER` ou `CONTACT`.
    pub kind: &'static str,
    pub lost: bool,
    pub direction: Option<&'static str>,
    pub state: Option<&'static str>,
    pub recently_deleted: bool,
    pub number: Option<String>,
    pub number_recovered: bool,
    pub service: Option<String>,
    pub time_raw: Option<String>,
    pub time_ms: Option<i64>,
    pub duration: Option<i64>,
    pub text: Option<String>,
    pub text_unreadable: bool,
    pub chat: Option<String>,
    pub chat_name: Option<String>,
    /// O que é igual em tudo o que o telefone mostrava junto.
    pub conversation: Option<String>,
    pub name: Option<String>,
    pub video: Option<bool>,
    pub media: Option<ArtifactMedia>,
    /// Os outros ficheiros, numa mensagem com vários.
    pub more: Vec<ArtifactMedia>,
    pub subject: Option<String>,
    /// Se foram várias, separadas por vírgulas.
    pub recipients: Option<String>,
    /// `RECOVERED`, `PARTIAL` ou `UNKNOWN`.
    pub text_note: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactNote {
    pub code: String,
    /// O nome da tabela, ou vazio.
    pub subject: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactCount {
    pub kind: String,
    pub lost: bool,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactRecord {
    pub id: i64,
    pub kind: String,
    pub direction: Option<String>,
    pub state: Option<String>,
    pub recently_deleted: bool,
    pub number: Option<String>,
    pub number_recovered: bool,
    pub service: Option<String>,
    pub time_raw: Option<String>,
    pub time_ms: Option<i64>,
    pub duration: Option<i64>,
    pub text: Option<String>,
    pub text_unreadable: bool,
    pub chat: Option<String>,
    pub chat_name: Option<String>,
    pub name: Option<String>,
    pub video: Option<bool>,
    pub media: Option<ArtifactMedia>,
    /// Os outros ficheiros, numa mensagem com vários.
    pub more: Vec<ArtifactMedia>,
    pub subject: Option<String>,
    pub recipients: Option<String>,
    pub text_note: Option<String>,
    pub table: String,
    pub origin: String,
    pub row_number: Option<i64>,
    pub page: u32,
    pub offset: u32,
    pub truncated: bool,
    /// Como em [`super::RowRecord`], e o mesmo para o que se segue.
    pub version: Option<(String, u64)>,
    pub still_live: Option<bool>,
}

/// O que se lê de um registo para saber se é o que se procura.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScannedArtifact<'a> {
    pub id: i64,
    pub lost: bool,
    pub time_ms: Option<i64>,
    /// Falta-lhe texto, ou pode faltar.
    pub incomplete: bool,
    pub outgoing: bool,
    pub incoming: bool,
    pub state: Option<&'a str>,
    /// O número veio de uma linha apagada.
    pub number_recovered: bool,
    /// Como em [`NewArtifact`].
    pub conversation: Option<&'a str>,
    pub number: Option<&'a str>,
    pub chat: Option<&'a str>,
    pub recipients: Option<&'a str>,
    pub name: Option<&'a str>,
    pub chat_name: Option<&'a str>,
    pub text: Option<&'a str>,
    pub subject: Option<&'a str>,
    /// O nome, o caminho e a legenda de cada ficheiro.
    pub files: Option<&'a str>,
}

impl<'a> ScannedArtifact<'a> {
    /// Tudo o que nele se pode ler.
    pub fn texts(&self) -> impl Iterator<Item = &'a str> {
        let all = [
            self.text,
            self.subject,
            self.files,
            self.name,
            self.chat_name,
            self.number,
            self.chat,
            self.recipients,
        ];
        all.into_iter().flatten()
    }
}

/// Os registos de uma análise entre duas datas, sem olhar para mais nada.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct DatedArtifacts {
    pub live: u64,
    pub lost: u64,
    /// Os sem data, que não se sabe se são de entre essas. Só se se pediram datas.
    pub undated: u64,
    /// A data e o `id` dos mais recentes; os sem data no fim.
    pub latest: Vec<(Option<i64>, i64)>,
}

/// O que se sabe de uma conversa.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConversationRecord {
    /// `None` junta as mensagens e chamadas sem conversa nem número.
    pub key: Option<String>,
    pub name: Option<String>,
    /// Os números que lá aparecem além de `key`, só os primeiros, e quantos são.
    pub people: Vec<String>,
    pub people_total: u64,
    pub messages: u64,
    pub calls: u64,
    pub lost_messages: u64,
    pub lost_calls: u64,
    /// Do que está na base; ou, se já não está lá nada, do resto. O nome e os números também.
    pub first_ms: Option<i64>,
    pub last_ms: Option<i64>,
}

/// Um nome que os contactos dão a um número.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactName {
    pub name: String,
    /// É o que a pessoa deu a si própria, e não o que lhe deu o dono do telefone.
    pub own: bool,
    /// O contacto foi apagado, ou não se sabe ao certo se o nome é deste número.
    pub uncertain: bool,
    /// A base de onde veio, como se chamava no telefone se se souber.
    pub path: String,
    /// Outra base da mesma importação dá-lhe o mesmo nome.
    pub elsewhere: bool,
}

/// Nomes que se mostram de cada número. [`CaseDb::contact_names`] dá mais um se houver mais.
pub const NAMES: usize = 4;

/// Quantos números de cada conversa se mostram na lista.
const PEOPLE: usize = 5;

/// O que está numa cópia e falta noutra.
#[derive(Debug, Default)]
pub struct MissingArtifacts {
    pub total: u64,
    /// Destas, quantas têm na outra uma igual em tudo menos no número ou na conversa.
    pub readdressed_total: u64,
    /// O `id` dessas, em `page`.
    pub readdressed: Vec<i64>,
    pub page: Vec<ArtifactRecord>,
}

type Key = [u64; 2];

pub(super) const ROWS_BETWEEN: &str = "SELECT id, row_number, truncated, content FROM parsed_row
     WHERE job_number = (SELECT number FROM processing_job WHERE id = ?1)
       AND table_position = ?2 AND lost = ?3 AND id > ?4 AND id < ?5 ORDER BY id LIMIT ?6";

impl CaseDb {
    /// As linhas de uma tabela de uma análise que ainda corre, por ordem, a partir de `after`. Para antes
    /// de `limit` se já tiver muitos bytes, mas só vem vazio no fim.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn raw_rows(
        &self,
        id: &str,
        table: usize,
        lost: bool,
        after: i64,
        limit: u32,
    ) -> Result<Vec<RawRow>, StorageError> {
        self.rows_between(id, table, lost, (after, i64::MAX), limit)
    }

    /// O mesmo, só entre estas duas, sem as contar.
    pub(super) fn rows_between(
        &self,
        id: &str,
        table: usize,
        lost: bool,
        (after, until): (i64, i64),
        limit: u32,
    ) -> Result<Vec<RawRow>, StorageError> {
        let mut found = self.connection.prepare(ROWS_BETWEEN)?;
        let mut found = found.query(params![id, table, lost, after, until, limit])?;
        let (mut rows, mut bytes) = (Vec::new(), 0);
        while bytes < MAX_BYTES
            && let Some(row) = found.next()?
        {
            let content: Vec<u8> = row.get(3)?;
            bytes += content.len();
            rows.push(RawRow {
                id: row.get(0)?,
                row_number: row.get(1)?,
                truncated: row.get(2)?,
                content,
            });
        }
        Ok(rows)
    }

    /// Quantas linhas tem uma tabela, ou quantas não se sabe de que tabela são, numa análise que ainda
    /// corre.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn count_rows(&self, id: &str, table: Option<usize>) -> Result<u64, StorageError> {
        Ok(self.connection.query_row(
            "SELECT COUNT(*) FROM parsed_row
             WHERE job_number = (SELECT number FROM processing_job WHERE id = ?1)
               AND table_position IS ?2",
            params![id, table],
            |row| row.get(0),
        )?)
    }

    /// Escreve o que se tirou das linhas. Tudo ou nada em cada chamada.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se a análise já não estiver a correr; ou se a escrita falhar.
    pub fn add_artifacts(
        &mut self,
        id: &str,
        artifacts: &[NewArtifact],
        notes: &[ArtifactNote],
    ) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        let number: Option<i64> = transaction
            .query_row(
                "SELECT number FROM processing_job WHERE id = ?1 AND status = 'RUNNING'",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        let number = number.ok_or(StorageError::Conflict)?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO artifact (job_number, row_id, kind, lost, direction, state, number,
                   number_recovered, service, time_raw, time_ms, duration, text, text_unreadable,
                   recently_deleted, chat, chat_name, name, video, media_kind, media_path,
                   media_name, media_caption, media_mime, media_size, media_sha256, media_recovered,
                   conversation, subject, recipients, text_note)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                   ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31)",
            )?;
            let mut insert_file = transaction.prepare(
                "INSERT INTO artifact_file (artifact_id, position, kind, path, name, caption, mime,
                   size, sha256, recovered)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for new in artifacts {
                let media = new.media.as_ref();
                insert.execute(params![
                    number,
                    new.row_id,
                    new.kind,
                    new.lost,
                    new.direction,
                    new.state,
                    new.number,
                    new.number_recovered,
                    new.service,
                    new.time_raw,
                    new.time_ms,
                    new.duration,
                    new.text,
                    new.text_unreadable,
                    new.recently_deleted,
                    new.chat,
                    new.chat_name,
                    new.name,
                    new.video,
                    media.map(|media| &media.kind),
                    media.map(|media| &media.path),
                    media.map(|media| &media.name),
                    media.map(|media| &media.caption),
                    media.map(|media| &media.mime),
                    media.and_then(|media| media.size),
                    media.map(|media| &media.sha256),
                    media.is_some_and(|media| media.recovered),
                    new.conversation,
                    new.subject,
                    new.recipients,
                    new.text_note,
                ])?;
                let id = transaction.last_insert_rowid();
                for (index, media) in new.more.iter().enumerate() {
                    insert_file.execute(params![
                        id,
                        index + 1,
                        media.kind,
                        media.path,
                        media.name,
                        media.caption,
                        media.mime,
                        media.size,
                        media.sha256,
                        media.recovered,
                    ])?;
                }
            }
            let mut insert = transaction.prepare(
                "INSERT INTO artifact_note (job_number, code, subject, count)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for note in notes {
                insert.execute(params![number, note.code, note.subject, note.count])?;
            }
        }
        Ok(transaction.commit()?)
    }

    /// Quantas mensagens e chamadas tem uma análise.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn artifact_counts(&self, id: &str) -> Result<Vec<ArtifactCount>, StorageError> {
        let mut found = self.connection.prepare(&format!(
            "WITH job AS (SELECT j.number, j.status = 'RUNNING' AS running {VISIBLE} WHERE j.id = ?1)
             SELECT kind, lost, count FROM artifact_total
             WHERE job_number = (SELECT number FROM job WHERE NOT running)
             UNION ALL
             SELECT kind, lost, COUNT(*) FROM artifact
             WHERE job_number = (SELECT number FROM job WHERE running)
             GROUP BY kind, lost"
        ))?;
        let found = found.query_map([id], |row| {
            Ok(ArtifactCount {
                kind: row.get(0)?,
                lost: row.get(1)?,
                count: row.get(2)?,
            })
        })?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// O que ficou por dizer, ou de fora.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn artifact_notes(&self, id: &str) -> Result<Vec<ArtifactNote>, StorageError> {
        let mut found = self.connection.prepare(&format!(
            "SELECT code, subject, count FROM artifact_note
             WHERE job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1)
             ORDER BY code, subject"
        ))?;
        let found = found.query_map([id], |row| {
            Ok(ArtifactNote {
                code: row.get(0)?,
                subject: row.get(1)?,
                count: row.get(2)?,
            })
        })?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// As mensagens ou as chamadas, da mais recente para a mais antiga; as sem data no fim. As que
    /// não estão vivas vêm só se `lost`, e nunca com as outras.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn artifacts(
        &self,
        id: &str,
        kind: &str,
        lost: bool,
        skip: u32,
        limit: u32,
    ) -> Result<Vec<ArtifactRecord>, StorageError> {
        let mut found = self.connection.prepare(&artifacts_query())?;
        let found = found.query_map(params![id, kind, lost, skip, limit], artifact)?;
        self.with_files(found.collect::<Result<_, _>>()?)
    }

    /// Quantas conversas há, e uma página delas: primeiro as que têm alguma coisa na base, da mais
    /// recente para a mais antiga.
    ///
    /// ponytail: cada página volta a contar tudo. Com 500 mil mensagens são 2,5 segundos, quase todos a
    /// decifrar o índice; se for preciso mais depressa, guarda-se o resumo quando a análise acaba.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn conversations(
        &self,
        id: &str,
        skip: u32,
        limit: u32,
    ) -> Result<(u64, Vec<ConversationRecord>), StorageError> {
        let mut found = self.connection.prepare(&conversations_query())?;
        let mut rows = found.query(params![id, skip, limit])?;
        let (mut total, mut all) = (0, Vec::new());
        while let Some(row) = rows.next()? {
            total = row.get(7)?;
            all.push(ConversationRecord {
                key: row.get(0)?,
                messages: row.get(1)?,
                calls: row.get(2)?,
                lost_messages: row.get(3)?,
                lost_calls: row.get(4)?,
                first_ms: row.get(5)?,
                last_ms: row.get(6)?,
                ..ConversationRecord::default()
            });
        }
        // Só os da página: ir buscá-los é o que demora.
        let mut people = self.connection.prepare(&people_query())?;
        for one in &mut all {
            let lost = one.messages + one.calls == 0;
            // Sem o primeiro carácter, que diz o que é o resto.
            let address = one.key.as_deref().and_then(|key| key.get(1..));
            let mut seen = HashSet::new();
            let (mut chat_name, mut name) = (None, None);
            let mut rows = people.query(params![id, one.key, lost])?;
            while let Some(row) = rows.next()? {
                // Ao que está na base, uma linha apagada não dá um nome nem um número.
                if row.get(4)? {
                    continue;
                }
                let numbers: Option<String> = row.get(0)?;
                if chat_name.is_none() {
                    chat_name = row.get(1)?;
                }
                // Num grupo, o nome é o de quem escreveu, e não o da conversa.
                if name.is_none() && row.get(3)? {
                    name = row.get(2)?;
                }
                // Uma chamada pode ter várias pessoas.
                let recipients: Option<String> = row.get(5)?;
                let all = numbers.iter().chain(&recipients);
                for number in all.flat_map(|all| all.split(", ")) {
                    if Some(number) == address || seen.contains(number) {
                        continue;
                    }
                    if one.people.len() < PEOPLE {
                        one.people.push(number.to_owned());
                    }
                    seen.insert(number.to_owned());
                }
            }
            one.name = chat_name.or(name);
            one.people_total = seen.len() as u64;
        }
        Ok((total, all))
    }

    /// As mensagens e as chamadas de uma conversa, como em [`Self::artifacts`].
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn conversation(
        &self,
        id: &str,
        key: Option<&str>,
        lost: bool,
        skip: u32,
        limit: u32,
    ) -> Result<Vec<ArtifactRecord>, StorageError> {
        let mut found = self.connection.prepare(&conversation_query())?;
        let found = found.query_map(params![id, key, lost, skip, limit], artifact)?;
        self.with_files(found.collect::<Result<_, _>>()?)
    }

    /// As mensagens ou as chamadas que estão na base da análise `older` sem uma igual na base de `newer`.
    /// Iguais são as que têm o mesmo sentido, número, conversa, data, texto e tipo de ficheiro: o estado muda
    /// sem a mensagem mudar.
    ///
    /// ponytail: cada página volta a comparar tudo, em memória e sem um índice próprio. Com um milhão de
    /// mensagens são uns segundos; se for preciso mais depressa, guarda-se o resultado.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn missing_artifacts(
        &self,
        older: &str,
        newer: &str,
        kind: &str,
        skip: u64,
        limit: usize,
    ) -> Result<MissingArtifacts, StorageError> {
        let mut read = self.connection.prepare(&format!(
            "SELECT id, time_ms, time_raw, direction, text, text_unreadable, media_kind,
                    CASE WHEN kind = 'CONTACT' THEN json_array(name, state) END, number, chat
             FROM artifact
             WHERE job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1) AND kind = ?2 AND lost = 0
             ORDER BY time_ms DESC, id"
        ))?;
        // Duas chaves ao acaso: ninguém fabrica uma mensagem que esconda a falta de outra.
        let keys = [RandomState::new(), RandomState::new()];
        // Cada uma, com e sem o número e a conversa. Sem data, a segunda não diz nada.
        let mut each = |job: &str, visit: &mut dyn FnMut(i64, Key, Option<Key>)| {
            let mut rows = read.query([job, kind])?;
            while let Some(row) = rows.next()? {
                let mut state = keys.each_ref().map(BuildHasher::build_hasher);
                let mut add = |columns: RangeInclusive<usize>| {
                    for column in columns {
                        let value = row.get_ref(column)?;
                        for state in &mut state {
                            match value {
                                ValueRef::Integer(number) => (1, number).hash(state),
                                ValueRef::Text(text) => (2, text).hash(state),
                                // Não há outros nestas colunas.
                                _ => 0.hash(state),
                            }
                        }
                    }
                    Ok::<_, StorageError>(state.each_ref().map(Hasher::finish))
                };
                let content = add(1..=7)?;
                let whole = add(8..=9)?;
                let dated = row.get_ref(1)? != ValueRef::Null;
                visit(row.get(0)?, whole, dated.then_some(content));
            }
            Ok::<_, StorageError>(())
        };
        let (mut present, mut contents) = (HashSet::new(), HashSet::new());
        each(newer, &mut |_, whole, content| {
            present.insert(whole);
            contents.extend(content);
        })?;
        let mut missing = MissingArtifacts::default();
        let mut page = Vec::new();
        each(older, &mut |id, whole, content| {
            if present.contains(&whole) {
                return;
            }
            let shown = missing.total >= skip && page.len() < limit;
            missing.total += 1;
            if shown {
                page.push(id);
            }
            if content.is_some_and(|content| contents.contains(&content)) {
                missing.readdressed_total += 1;
                if shown {
                    missing.readdressed.push(id);
                }
            }
        })?;
        missing.page = self.artifacts_by_id(&page)?;
        Ok(missing)
    }

    /// Estes registos, por data. Quem os pede tem de ter tirado cada `id` de uma análise que se pode ver.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn artifacts_by_id(&self, ids: &[i64]) -> Result<Vec<ArtifactRecord>, StorageError> {
        let mut found = self.connection.prepare(&records_query(
            "SELECT value AS artifact_id FROM json_each(?1)",
            "a.id",
        ))?;
        let found = found.query_map([serde_json::json!(ids).to_string()], artifact)?;
        self.with_files(found.collect::<Result<_, _>>()?)
    }

    /// Conta os registos destes tipos de uma análise, e diz os `limit` mais recentes. Com `dates`, só os que são de
    /// entre elas: a primeira conta, e a segunda já não. Só lê o índice `artifact_time`; sem datas, nem se conta.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn dated_artifacts(
        &self,
        id: &str,
        kinds: &[&str],
        dates: (Option<i64>, Option<i64>),
        lost: bool,
        limit: usize,
    ) -> Result<DatedArtifacts, StorageError> {
        let inside = match dates {
            (None, None) => "1".to_owned(),
            // Antes da primeira data de todas não há nenhuma.
            (_, Some(i64::MIN)) => "0".to_owned(),
            (from, until) => format!(
                "time_ms BETWEEN {} AND {}",
                from.unwrap_or(i64::MIN),
                until.map_or(i64::MAX, |until| until.saturating_sub(1))
            ),
        };
        let query = |columns, inside: &str| {
            format!(
                "SELECT {columns} FROM artifact
                 WHERE job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1) AND kind = ?2
                   AND lost = ?3 AND {inside}"
            )
        };
        let mut found = DatedArtifacts::default();
        let counted = if dates == (None, None) {
            self.artifact_counts(id)?
        } else {
            Vec::new()
        };
        let counted = counted.iter().filter(|of| kinds.contains(&&*of.kind));
        for of in counted {
            *(if of.lost {
                &mut found.lost
            } else {
                &mut found.live
            }) += of.count;
        }
        let mut count = self.connection.prepare(&query("COUNT(*)", &inside))?;
        let mut undated = self
            .connection
            .prepare(&query("COUNT(*)", "time_ms IS NULL"))?;
        let order = "ORDER BY time_ms DESC, id DESC LIMIT ?4";
        let page = query("time_ms, id", &format!("{inside} {order}"));
        let mut page = self.connection.prepare(&page)?;
        for kind in kinds {
            if dates != (None, None) {
                let mut count = |lost| count.query_row(params![id, kind, lost], |row| row.get(0));
                let (live, gone): (u64, u64) = (count(false)?, count(true)?);
                found.live += live;
                found.lost += gone;
                for lost in [false, true] {
                    let more: u64 = undated.query_row(params![id, kind, lost], |row| row.get(0))?;
                    found.undated += more;
                }
            }
            let latest = page.query_map(params![id, kind, lost, limit], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
            for one in latest {
                found.latest.push(one?);
            }
        }
        found.latest.sort_unstable_by(|one, other| other.cmp(one));
        found.latest.truncate(limit);
        Ok(found)
    }

    /// Passa por todos os registos destes tipos de uma análise. Sem `contents`, só se sabe a data e se está vivo,
    /// e não se lê a tabela. Sem `texts`, não se sabe se `incomplete`, que custa a saber.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn scan_artifacts(
        &self,
        id: &str,
        kinds: &[&str],
        contents: bool,
        texts: bool,
        visit: &mut dyn FnMut(ScannedArtifact<'_>),
    ) -> Result<(), StorageError> {
        let mut found = self.connection.prepare(&scan_query(contents))?;
        for kind in kinds {
            let mut rows = if contents {
                found.query(params![id, kind, texts])?
            } else {
                found.query([id, kind])?
            };
            while let Some(row) = rows.next()? {
                visit(scanned(row, contents)?);
            }
        }
        Ok(())
    }

    /// Como [`Self::scan_artifacts`], com os textos, mas só passa por estes. Quem os pede tem de ter tirado cada `id` de
    /// uma análise que se pode ver.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn scan_some(
        &self,
        ids: &[i64],
        kinds: &[&str],
        visit: &mut dyn FnMut(ScannedArtifact<'_>),
    ) -> Result<(), StorageError> {
        let mut found = self.connection.prepare(&format!(
            "SELECT id, lost, time_ms {CONTENTS}, kind FROM artifact WHERE id = ?1"
        ))?;
        for id in ids {
            let mut rows = found.query(params![id, Null, true])?;
            while let Some(row) = rows.next()? {
                let kind = row.get_ref(17)?.as_str().map_err(rusqlite::Error::from)?;
                if kinds.contains(&kind) {
                    visit(scanned(row, true)?);
                }
            }
        }
        Ok(())
    }

    /// Os nomes que os contactos analisados da mesma importação que a análise `id` dão a cada um destes números,
    /// escritos como em `conversation`. Os certos vêm primeiro. De outra importação não: pode ser outro telefone.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn contact_names(
        &self,
        id: &str,
        keys: &[String],
    ) -> Result<Vec<Vec<ContactName>>, StorageError> {
        let mut found = self.connection.prepare(&names_query())?;
        let names = keys.iter().map(|key| {
            let found = found.query_map(params![id, key, NAMES + 1], |row| {
                Ok(ContactName {
                    name: row.get(0)?,
                    own: row.get(1)?,
                    uncertain: row.get(2)?,
                    path: row.get(3)?,
                    elsewhere: row.get(4)?,
                })
            })?;
            Ok(found.collect::<Result<_, _>>()?)
        });
        names.collect()
    }

    /// Junta a cada mensagem os ficheiros além do primeiro.
    fn with_files(
        &self,
        mut found: Vec<ArtifactRecord>,
    ) -> Result<Vec<ArtifactRecord>, StorageError> {
        let mut files = self.connection.prepare(
            "SELECT kind, path, name, caption, mime, size, sha256, recovered FROM artifact_file
             WHERE artifact_id = ?1 ORDER BY position",
        )?;
        for record in found.iter_mut().filter(|record| record.media.is_some()) {
            let more = files.query_map([record.id], |row| {
                Ok(ArtifactMedia {
                    kind: row.get(0)?,
                    path: row.get(1)?,
                    name: row.get(2)?,
                    caption: row.get(3)?,
                    mime: row.get(4)?,
                    size: row.get(5)?,
                    sha256: row.get(6)?,
                    recovered: row.get(7)?,
                })
            })?;
            record.more = more.collect::<Result<_, _>>()?;
        }
        Ok(found)
    }

    /// Procura os ficheiros destas mensagens no que está selado no caso: pelo conteúdo, e se não, pelo nome. Conta
    /// primeiro o que veio na mesma importação que a análise. Com `only`, só se procura nessas importações.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn media_files(
        &self,
        job_id: &str,
        wanted: &[&ArtifactMedia],
        only: Option<&[String]>,
    ) -> Result<Vec<MediaFile>, StorageError> {
        let only = only.map(|only| serde_json::json!(only).to_string());
        let mut found = vec![MediaFile::Missing; wanted.len()];
        let mut by_content = self.connection.prepare(&format!(
            "SELECT e.id, COALESCE({ORIGINAL}, e.source_path)
             FROM evidence_object AS e
             JOIN ingest_session AS s ON s.id = e.session_id AND s.voided_at IS NULL
             WHERE e.hash_value = ?2 AND e.state = 'SEALED' AND {CHOSEN}
             ORDER BY e.session_id = {OWN_IMPORT} DESC, e.id LIMIT 1"
        ))?;
        let mut names: HashMap<&str, Vec<(usize, &str)>> = HashMap::new();
        for (index, (media, found)) in wanted.iter().zip(&mut found).enumerate() {
            if let Some(sha256) = &media.sha256 {
                let same = by_content.query_row(params![job_id, sha256, only], |row| {
                    Ok(MediaFile::Found {
                        object_id: row.get(0)?,
                        path: row.get(1)?,
                        confirmed: Some(true),
                    })
                });
                if let Some(same) = same.optional()? {
                    *found = same;
                    continue;
                }
            }
            if let Some(path) = &media.path {
                let path = path.trim_start_matches('/');
                let name = path.rsplit('/').next().unwrap_or(path);
                if !name.is_empty() {
                    names.entry(name).or_default().push((index, path));
                }
            }
        }
        // Num backup cifrado, o que se selou é o ficheiro cifrado: o SHA-256 não se pode comparar.
        let mut named = self.connection.prepare(&media_query())?;
        // O SHA-256 do que se encontrou, e se veio na mesma importação.
        let mut best: HashMap<usize, (String, bool)> = HashMap::new();
        for (name, places) in &names {
            let mut named = named.query(params![job_id, name, only])?;
            while let Some(row) = named.next()? {
                let path: String = row.get(1)?;
                let path = path.replace('\\', "/");
                let (hash, own): (String, bool) = (row.get(3)?, row.get(5)?);
                for (index, wanted_path) in places {
                    let ends = path
                        .strip_suffix(wanted_path)
                        .is_some_and(|before| before.is_empty() || before.ends_with('/'));
                    let (Some(media), Some(file)) = (wanted.get(*index), found.get_mut(*index))
                    else {
                        continue;
                    };
                    if !ends {
                        continue;
                    }
                    match best.get(index) {
                        Some((_, true)) if !own => continue,
                        Some((known, known_own)) if *known_own == own => {
                            if *known != hash {
                                *file = MediaFile::Ambiguous;
                            }
                            continue;
                        }
                        _ => {}
                    }
                    best.insert(*index, (hash.clone(), own));
                    let encrypted: bool = row.get(4)?;
                    *file = MediaFile::Found {
                        object_id: row.get(0)?,
                        path: row.get(2)?,
                        // O mesmo conteúdo já se teria encontrado antes.
                        confirmed: (media.sha256.is_some() && !encrypted).then_some(false),
                    };
                }
            }
        }
        Ok(found)
    }
}

/// A importação de onde veio a base que a análise `?1` leu.
const OWN_IMPORT: &str = "(
     SELECT own.session_id FROM processing_job AS j
     JOIN job_input AS i ON i.job_number = j.number AND i.role = 'DATABASE'
     JOIN evidence_object AS own ON own.id = i.object_id WHERE j.id = ?1)";

/// O objeto é de uma das importações de `?3`, ou qualquer uma serve.
const CHOSEN: &str = "(?3 IS NULL OR e.session_id IN (SELECT value FROM json_each(?3)))";

/// Os nomes de `?2` nos contactos da importação da análise `?1`.
fn names_query() -> String {
    format!(
        "SELECT COALESCE(a.name, a.chat_name) AS shown, a.name IS NULL AS own,
                -- O caminho é o da linha que tem este mínimo.
                MIN(a.lost OR a.number_recovered OR a.state IS NOT NULL) AS uncertain,
                (SELECT COALESCE({ORIGINAL}, e.source_path) {VISIBLE} WHERE j.number = a.job_number),
                COUNT(DISTINCT (SELECT i.object_id FROM job_input AS i
                                WHERE i.job_number = a.job_number AND i.role = 'DATABASE')) > 1
         FROM artifact AS a
         WHERE a.kind = 'CONTACT' AND a.conversation = ?2 AND shown IS NOT NULL
           AND a.job_number IN (SELECT j.number {VISIBLE} WHERE e.session_id = {OWN_IMPORT})
         GROUP BY shown, own ORDER BY uncertain, own, shown LIMIT ?3"
    )
}

/// O nome no fim do caminho. Igual ao dos índices `evidence_object_name` e `backup_file_name`, ou não se usam.
pub(super) fn last_part(column: &str) -> String {
    let path = format!("replace({column}, '\\', '/')");
    format!("replace({path}, rtrim({path}, replace({path}, '/', '')), '')")
}

/// O que está selado no caso com o nome `?2`, para a análise `?1`.
fn media_query() -> String {
    let (sealed, listed) = (last_part("e.source_path"), last_part("f.path"));
    format!(
        "SELECT e.id, e.source_path, e.source_path, e.hash_value, 0, e.session_id = {OWN_IMPORT}
         FROM evidence_object AS e
         JOIN ingest_session AS s ON s.id = e.session_id AND s.voided_at IS NULL
         WHERE {sealed} = ?2 AND e.state = 'SEALED' AND {CHOSEN}
         UNION ALL
         SELECT e.id, f.path, f.domain || '/' || f.path, e.hash_value, b.keys IS NOT NULL,
                e.session_id = {OWN_IMPORT}
         FROM backup_file AS f JOIN backup AS b ON b.job_number = f.job_number
         JOIN evidence_object AS e ON e.id = f.object_id AND e.state = 'SEALED'
         JOIN ingest_session AS s ON s.id = e.session_id AND s.voided_at IS NULL
         WHERE {listed} = ?2 AND f.lost = 0 AND {CHOSEN}"
    )
}

fn artifact(row: &Row<'_>) -> rusqlite::Result<ArtifactRecord> {
    Ok(ArtifactRecord {
        id: row.get(0)?,
        kind: row.get(33)?,
        subject: row.get(34)?,
        recipients: row.get(35)?,
        text_note: row.get(36)?,
        // Vêm de outra tabela.
        more: Vec::new(),
        direction: row.get(1)?,
        state: row.get(2)?,
        number: row.get(3)?,
        number_recovered: row.get(4)?,
        service: row.get(5)?,
        time_raw: row.get(6)?,
        time_ms: row.get(7)?,
        duration: row.get(8)?,
        text: row.get(9)?,
        text_unreadable: row.get(10)?,
        table: row.get(11)?,
        origin: row.get(12)?,
        row_number: row.get(13)?,
        page: row.get(14)?,
        offset: row.get(15)?,
        truncated: row.get(16)?,
        still_live: row.get(17)?,
        version: version(row.get(31)?, row.get(32)?),
        recently_deleted: row.get(18)?,
        chat: row.get(19)?,
        chat_name: row.get(20)?,
        name: row.get(21)?,
        video: row.get(22)?,
        media: match row.get(23)? {
            None => None,
            Some(kind) => Some(ArtifactMedia {
                kind,
                path: row.get(24)?,
                name: row.get(25)?,
                caption: row.get(26)?,
                mime: row.get(27)?,
                size: row.get(28)?,
                sha256: row.get(29)?,
                recovered: row.get(30)?,
            }),
        },
    })
}

/// Os resultados de uma análise acabada não mudam: saltar um número deles dá sempre a mesma página.
fn artifacts_query() -> String {
    records_query(
        &format!(
            "SELECT id AS artifact_id FROM artifact
           WHERE job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1)
             AND kind = ?2 AND lost = ?3
           ORDER BY time_ms DESC, id LIMIT ?5 OFFSET ?4"
        ),
        "a.id",
    )
}

/// O que se lê de um registo além da data, com `?3` a dizer se se quer saber se falta texto.
pub(super) const CONTENTS: &str =
    ", text_unreadable OR text_note IS NOT NULL AND text_note <> 'RECOVERED'
        OR ?3 AND EXISTS (SELECT 1 FROM parsed_row AS r INDEXED BY parsed_row_truncated
                          WHERE r.id = row_id AND r.truncated = 1),
      number, chat, recipients, name, chat_name, text, subject,
      CASE WHEN media_kind IS NOT NULL THEN
        concat_ws(char(10), media_name, media_path, media_caption,
          (SELECT group_concat(concat_ws(char(10), f.name, f.path, f.caption), char(10))
           FROM artifact_file AS f WHERE f.artifact_id = artifact.id)) END,
      direction IS 'OUTGOING', direction IS 'INCOMING', number_recovered, conversation, state";

/// Um registo com a data, e, com `contents`, com [`CONTENTS`].
pub(super) fn scanned<'a>(
    row: &'a Row<'_>,
    contents: bool,
) -> Result<ScannedArtifact<'a>, rusqlite::Error> {
    let dated = ScannedArtifact {
        id: row.get(0)?,
        lost: row.get(1)?,
        time_ms: row.get(2)?,
        ..ScannedArtifact::default()
    };
    if !contents {
        return Ok(dated);
    }
    let text = |column| {
        let text = row.get_ref(column)?.as_str_or_null();
        Ok::<_, rusqlite::Error>(text?)
    };
    Ok(ScannedArtifact {
        incomplete: row.get(3)?,
        number: text(4)?,
        chat: text(5)?,
        recipients: text(6)?,
        name: text(7)?,
        chat_name: text(8)?,
        text: text(9)?,
        subject: text(10)?,
        files: text(11)?,
        outgoing: row.get(12)?,
        incoming: row.get(13)?,
        number_recovered: row.get(14)?,
        conversation: text(15)?,
        state: text(16)?,
        ..dated
    })
}

fn scan_query(contents: bool) -> String {
    let contents = if contents { CONTENTS } else { "" };
    format!(
        "SELECT id, lost, time_ms {contents} FROM artifact
         WHERE job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1) AND kind = ?2"
    )
}

/// Só o índice `artifact_conversation`. As pessoas de um grupo não são mensagens dele.
fn conversations_query() -> String {
    format!(
        "WITH counted AS (
           SELECT conversation,
                  SUM(kind = 'MESSAGE' AND NOT lost) AS messages,
                  SUM(kind = 'CALL' AND NOT lost) AS calls,
                  SUM(kind = 'MESSAGE' AND lost) AS lost_messages,
                  SUM(kind = 'CALL' AND lost) AS lost_calls,
                  MIN(time_ms) FILTER (WHERE NOT lost) AS first_ms,
                  MAX(time_ms) FILTER (WHERE NOT lost) AS last_ms,
                  MIN(time_ms) AS lost_first, MAX(time_ms) AS lost_last
           FROM artifact
           WHERE job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1) AND kind IN ('MESSAGE', 'CALL')
           GROUP BY conversation)
         SELECT conversation, messages, calls, lost_messages, lost_calls,
                CASE WHEN messages + calls THEN first_ms ELSE lost_first END AS first_shown,
                CASE WHEN messages + calls THEN last_ms ELSE lost_last END AS last_shown,
                COUNT(*) OVER ()
         FROM counted
         ORDER BY messages + calls = 0, last_shown DESC, conversation LIMIT ?3 OFFSET ?2"
    )
}

fn people_query() -> String {
    format!(
        "SELECT number, chat_name, name, chat IS NULL OR number IS chat,
                number_recovered AND NOT lost, recipients
         FROM artifact
         WHERE job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1) AND kind IN ('MESSAGE', 'CALL')
           AND conversation IS ?2 AND lost = ?3
         ORDER BY time_ms DESC, id DESC"
    )
}

fn conversation_query() -> String {
    records_query(
        &format!(
            "SELECT id AS artifact_id FROM artifact
           WHERE job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1) AND kind IN ('MESSAGE', 'CALL')
             AND conversation IS ?2 AND lost = ?3
           ORDER BY time_ms DESC, id DESC LIMIT ?5 OFFSET ?4"
        ),
        // Com a mesma data, a que foi escrita depois é a mais recente.
        "a.id DESC",
    )
}

/// Os registos cujo `artifact_id` vem de `shown`, por data, e com a mesma data por `tie`.
fn records_query(shown: &str, tie: &str) -> String {
    format!(
        "WITH shown AS MATERIALIZED ({shown})
         SELECT a.id, direction, state, number, number_recovered, service, time_raw, time_ms,
                duration, text, text_unreadable,
                (SELECT name FROM parsed_table AS t
                 WHERE t.job_number = r.job_number AND t.position = r.table_position),
                origin, row_number, page, page_offset, truncated,
                CASE WHEN a.lost AND row_number IS NOT NULL THEN {STILL_LIVE} END,
                recently_deleted, chat, chat_name, a.name, video, media_kind, media_path, media_name,
                media_caption, media_mime, media_size, media_sha256, media_recovered,
                version_place, version_offset, a.kind, subject, recipients, text_note
         FROM shown CROSS JOIN artifact AS a ON a.id = artifact_id
         CROSS JOIN parsed_row AS r ON r.id = a.row_id
         ORDER BY time_ms DESC, {tie}"
    )
}

#[cfg(test)]
mod tests {
    use super::{
        super::analyses::tests::{COMPLETED, batch, end, started},
        super::{Batch, Bookmark, imports::tests::with_evidence, tests::event},
        *,
    };

    fn message(row_id: i64, lost: bool, time_ms: Option<i64>) -> NewArtifact {
        NewArtifact {
            row_id,
            kind: "MESSAGE",
            lost,
            direction: Some("INCOMING"),
            state: None,
            recently_deleted: false,
            number: Some("84".to_owned()),
            number_recovered: false,
            service: None,
            time_raw: Some("7".to_owned()),
            time_ms,
            duration: None,
            text: Some("Olá".to_owned()),
            text_unreadable: false,
            chat: None,
            chat_name: None,
            conversation: Some("84".to_owned()),
            name: None,
            video: None,
            media: None,
            more: Vec::new(),
            subject: None,
            recipients: None,
            text_note: None,
        }
    }

    #[test]
    fn a_bookmark_keeps_its_history_and_needs_an_open_case() {
        let (_folder, mut db) = with_evidence();
        started(&mut db, "j1", "6").unwrap();
        db.add_parsed("j1", &batch()).unwrap();
        let row = db.raw_rows("j1", 0, false, 0, 1).unwrap()[0].id;
        db.add_artifacts("j1", &[message(row, false, None)], &[])
            .unwrap();
        let id = db.artifacts("j1", "MESSAGE", false, 0, 1).unwrap()[0].id;
        let new = |note: &str| Bookmark {
            note: Some(note.to_owned()),
            by_id: "1".to_owned(),
            by_name: "Rui (rui)".to_owned(),
            at: "2026-12-26T10:00:00Z".to_owned(),
        };
        db.bookmark(id, true, &new("a")).unwrap();
        db.bookmark(id, true, &new("b")).unwrap();
        assert_eq!(db.bookmarks().unwrap()[&id], new("b"));
        db.bookmark(id, false, &new("c")).unwrap();
        assert!(db.bookmarks().unwrap().is_empty());
        let count = "SELECT COUNT(*) FROM bookmark";
        let kept: u32 = db
            .connection
            .query_row(count, [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, 3);
        for change in [
            "UPDATE bookmark SET note = 'x'",
            "DELETE FROM bookmark",
            "INSERT OR REPLACE INTO bookmark SELECT * FROM bookmark",
        ] {
            assert!(db.connection.execute(change, []).is_err(), "{change}");
        }
        db.connection
            .execute("UPDATE case_info SET status = 'CLOSED'", [])
            .unwrap();
        let refused = db.bookmark(id, true, &new("d"));
        assert_eq!(refused, Err(StorageError::Conflict));
    }

    #[test]
    fn messages_come_by_date_with_the_place_they_came_from() {
        let (_folder, mut db) = with_evidence();
        started(&mut db, "j1", "6").unwrap();
        db.add_parsed("j1", &batch()).unwrap();
        let rows = |lost| -> Vec<_> {
            let rows = db.raw_rows("j1", 0, lost, 0, 9).unwrap();
            rows.iter().map(|row| row.id).collect()
        };
        let (live, lost) = (rows(false), rows(true));
        assert_eq!((live.len(), lost.len()), (2, 3));
        assert_eq!(db.count_rows("j1", Some(0)), Ok(5));
        assert_eq!(db.count_rows("j1", None), Ok(1));
        let call = NewArtifact {
            kind: "CALL",
            ..message(live[0], false, None)
        };
        let file = |path: &str| ArtifactMedia {
            kind: "IMAGE".to_owned(),
            path: Some(path.to_owned()),
            name: None,
            caption: None,
            mime: None,
            size: None,
            sha256: None,
            recovered: false,
        };
        let several = NewArtifact {
            media: Some(file("a")),
            more: vec![file("b"), file("c")],
            subject: Some("Assunto".to_owned()),
            recipients: Some("85, 86".to_owned()),
            text_note: Some("PARTIAL"),
            ..message(live[1], false, Some(5))
        };
        let new = [
            message(live[0], false, None),
            several,
            message(live[0], false, Some(9)),
            call,
            message(lost[0], true, Some(7)),
            message(lost[1], true, Some(6)),
        ];
        let note = ArtifactNote {
            code: "UNKNOWN_LAYOUT".to_owned(),
            subject: "calls".to_owned(),
            count: 1,
        };
        db.add_artifacts("j1", &new, std::slice::from_ref(&note))
            .unwrap();
        let rest = Batch::default();
        db.change_analysis(&end("j1", &rest, COMPLETED), &event("7"))
            .unwrap();

        let read = |lost, skip, limit| db.artifacts("j1", "MESSAGE", lost, skip, limit).unwrap();
        let times: Vec<_> = read(false, 0, 9)
            .iter()
            .map(|found| found.time_ms)
            .collect();
        assert_eq!(times, [Some(9), Some(5), None]);
        assert_eq!(read(false, 1, 1)[0].time_ms, Some(5));
        // Os ficheiros pela ordem em que estavam, e só na mensagem deles.
        let one = &read(false, 1, 1)[0];
        assert_eq!(one.subject.as_deref(), Some("Assunto"));
        assert_eq!(one.recipients.as_deref(), Some("85, 86"));
        assert_eq!(one.text_note.as_deref(), Some("PARTIAL"));
        // Quem mais a recebeu conta como pessoa da conversa.
        assert_eq!(
            db.conversations("j1", 0, 9).unwrap().1[0].people,
            ["84", "85", "86"]
        );
        assert_eq!(one.media, Some(file("a")));
        assert_eq!(one.more, [file("b"), file("c")]);
        assert!(read(false, 0, 1)[0].more.is_empty());
        let found = read(true, 0, 9);
        let states: Vec<_> = found
            .iter()
            .map(|found| (&*found.origin, found.still_live, &*found.table))
            .collect();
        assert_eq!(
            states,
            [
                ("RECOVERED", Some(true), "sms"),
                ("RECOVERED", Some(false), "sms")
            ]
        );
        assert_eq!((found[0].page, found[0].offset), (2, 100));
        let counts: Vec<_> = db
            .artifact_counts("j1")
            .unwrap()
            .into_iter()
            .map(|found| (found.kind, found.lost, found.count))
            .collect();
        assert_eq!(
            counts,
            [
                ("CALL".to_owned(), false, 1),
                ("MESSAGE".to_owned(), false, 3),
                ("MESSAGE".to_owned(), true, 2)
            ]
        );
        assert_eq!(db.artifact_notes("j1").unwrap(), [note]);

        // Acabada, não muda.
        let late = db.add_artifacts("j1", &new, &[]);
        assert_eq!(late, Err(StorageError::Conflict));
        for change in [
            "UPDATE artifact SET text = 'x'",
            "DELETE FROM artifact",
            "INSERT OR REPLACE INTO artifact SELECT * FROM artifact",
            "UPDATE artifact_file SET path = 'x'",
            "DELETE FROM artifact_file",
            "INSERT OR REPLACE INTO artifact_file SELECT * FROM artifact_file",
            "UPDATE artifact_note SET count = 0",
            "DELETE FROM artifact_note",
            "INSERT OR REPLACE INTO artifact_note SELECT * FROM artifact_note",
            "INSERT INTO artifact_note VALUES (1, 'x', '', 1)",
            "UPDATE artifact_total SET count = 9",
            "DELETE FROM artifact_total",
            "INSERT OR REPLACE INTO artifact_total SELECT * FROM artifact_total",
            "INSERT INTO artifact_total VALUES (1, 'x', 0, 1)",
        ] {
            assert!(db.connection.execute_batch(change).is_err(), "{change}");
        }
    }

    /// O WhatsApp muda o endereço de uma conversa inteira: isso não é apagar as mensagens dela.
    #[test]
    fn a_message_with_another_address_is_not_only_missing() {
        let (_folder, mut db) = with_evidence();
        let sent = |row, number: &str, text: &str, time_ms| NewArtifact {
            number: Some(number.to_owned()),
            text: Some(text.to_owned()),
            ..message(row, false, time_ms)
        };
        for (id, at) in [("j1", "6"), ("j2", "8")] {
            started(&mut db, id, at).unwrap();
            db.add_parsed(id, &batch()).unwrap();
            let row = db.raw_rows(id, 0, false, 0, 1).unwrap()[0].id;
            let new = if id == "j1" {
                vec![
                    sent(row, "258841@s.whatsapp.net", "mudou", Some(5)),
                    sent(row, "258841@s.whatsapp.net", "apagada", Some(6)),
                    // Sem data, o texto não chega para dizer que é a mesma.
                    sent(row, "1", "sem data", None),
                ]
            } else {
                vec![
                    sent(row, "77@lid", "mudou", Some(5)),
                    sent(row, "2", "sem data", None),
                ]
            };
            db.add_artifacts(id, &new, &[]).unwrap();
            let rest = Batch::default();
            db.change_analysis(&end(id, &rest, COMPLETED), &event(&format!("{at}1")))
                .unwrap();
        }
        let found = db.missing_artifacts("j1", "j2", "MESSAGE", 0, 9).unwrap();
        assert_eq!((found.total, found.readdressed_total), (3, 1));
        let moved = found
            .page
            .iter()
            .find(|item| item.id == found.readdressed[0]);
        assert_eq!(moved.unwrap().text.as_deref(), Some("mudou"));
        let next = db.missing_artifacts("j1", "j2", "MESSAGE", 2, 9).unwrap();
        assert_eq!(
            (next.total, next.page.len(), next.readdressed),
            (3, 1, vec![])
        );
    }

    #[test]
    fn a_number_has_the_names_of_the_contacts_of_its_import() {
        let (_folder, mut db) = with_evidence();
        let contact = |row, lost, name: Option<&str>, own: Option<&str>| NewArtifact {
            kind: "CONTACT",
            conversation: Some("+1".to_owned()),
            name: name.map(str::to_owned),
            chat_name: own.map(str::to_owned),
            time_raw: None,
            text: None,
            ..message(row, lost, None)
        };
        started(&mut db, "j1", "6").unwrap();
        db.add_parsed("j1", &batch()).unwrap();
        let row = |lost| db.raw_rows("j1", 0, lost, 0, 1).unwrap()[0].id;
        let (live, gone) = (row(false), row(true));
        let new = [
            contact(gone, true, Some("Ana"), None),
            contact(live, false, Some("Ana"), None),
            contact(gone, true, Some("Antiga"), None),
            contact(live, false, None, Some("aninha")),
            contact(live, false, None, None),
        ];
        db.add_artifacts("j1", &new, &[]).unwrap();
        // Um contacto não é uma conversa.
        assert_eq!(db.conversations("j1", 0, 9).unwrap().0, 0);
        let names = |id: &str| {
            let found = db.contact_names(id, &["+1".to_owned(), "+2".to_owned()]);
            let mut found = found.unwrap();
            assert_eq!(found.pop(), Some(Vec::new()));
            let found = found.pop().unwrap().into_iter();
            found
                .map(|one| (one.name, one.own, one.uncertain))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names("j1"),
            [
                ("Ana".to_owned(), false, false),
                ("aninha".to_owned(), true, false),
                ("Antiga".to_owned(), false, true),
            ]
        );
        assert_eq!(names("de outra importação"), []);
        let found = db.contact_names("j1", &["+1".to_owned()]).unwrap();
        assert!(
            found[0]
                .iter()
                .all(|one| !one.path.is_empty() && !one.elsewhere)
        );

        let plan = format!("EXPLAIN QUERY PLAN {}", names_query());
        let mut plan = db.connection.prepare(&plan).unwrap();
        let steps = plan.query_map(params!["j1", "+1", 4], |row| row.get::<_, String>(3));
        let steps: Vec<_> = steps.unwrap().map(Result::unwrap).collect();
        let step = "a USING INDEX artifact_contact (conversation=?)";
        assert!(steps.iter().any(|found| found.contains(step)), "{steps:#?}");
    }

    /// A migração 015 refaz as duas tabelas: nada se perde, e as regras voltam.
    #[test]
    fn what_was_read_before_contacts_survives_the_new_tables() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        let (before, after) = super::super::MIGRATIONS.split_at(14);
        for sql in before {
            db.execute_batch(sql).unwrap();
        }
        db.pragma_update(None, "foreign_keys", false).unwrap();
        db.execute_batch(
            "DROP TRIGGER artifact_once;
             DROP TRIGGER artifact_file_once;
             INSERT INTO artifact (id, job_number, row_id, kind, lost, recently_deleted, number,
               number_recovered, text_unreadable, conversation, subject, recipients, text_note)
               VALUES (3, 1, 2, 'MESSAGE', 0, 0, '84', 0, 0, '=84', 's', '1, 2', 'PARTIAL');
             INSERT INTO artifact_file VALUES (3, 1, 'IMAGE', 'p', 'n', 'c', 'm', 9, 'h', 0);",
        )
        .unwrap();
        for sql in after {
            db.execute_batch(sql).unwrap();
        }
        let row: String = db
            .query_row(
                "SELECT concat_ws('|', a.id, a.kind, number, conversation, subject, recipients, text_note,
                   f.position, f.kind, path, f.name, caption, mime, size, sha256)
                 FROM artifact AS a JOIN artifact_file AS f ON f.artifact_id = a.id",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(row, "3|MESSAGE|84|=84|s|1, 2|PARTIAL|1|IMAGE|p|n|c|m|9|h");
        let target: String = db
            .query_row(
                "SELECT \"table\" FROM pragma_foreign_key_list('artifact_file')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(target, "artifact");
        for change in [
            "UPDATE artifact SET number = 'x'",
            "DELETE FROM artifact",
            "UPDATE artifact_file SET name = 'x'",
            "DELETE FROM artifact_file",
            "INSERT INTO artifact_file VALUES (3, 2, 'IMAGE', 'p', 'n', 'c', 'm', 9, 'h', 0)",
        ] {
            let refused = db.execute_batch(change).unwrap_err();
            assert!(refused.to_string().contains("does not change"), "{change}");
        }
    }

    #[test]
    fn what_was_read_before_whatsapp_survives_the_new_table() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        for sql in &super::super::MIGRATIONS[..9] {
            db.execute_batch(sql).unwrap();
        }
        db.pragma_update(None, "foreign_keys", false).unwrap();
        db.execute_batch(
            "DROP TRIGGER artifact_once;
             INSERT INTO artifact VALUES
               (3, 1, 2, 'CALL', 1, 'INCOMING', 'MISSED', 0, '84', 1, 's', 'r', 5, 6, NULL, 0);",
        )
        .unwrap();
        db.execute_batch(super::super::MIGRATIONS[9]).unwrap();
        let row: String = db
            .query_row(
                "SELECT concat_ws('|', id, job_number, row_id, kind, lost, direction, state,
                   recently_deleted, number, number_recovered, service, time_raw, time_ms, duration,
                   text_unreadable, media_recovered) FROM artifact",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(row, "3|1|2|CALL|1|INCOMING|MISSED|0|84|1|s|r|5|6|0|0");
    }

    /// Um caso pode ter centenas de milhares de ficheiros, e cada página procura até 50 nomes.
    #[test]
    fn a_file_is_found_by_its_name_through_the_indexes() {
        let (_folder, db) = with_evidence();
        let plan = format!("EXPLAIN QUERY PLAN {}", media_query());
        let mut plan = db.connection.prepare(&plan).unwrap();
        let steps = plan.query_map(["j1", "a.jpg", "[]"], |row| row.get::<_, String>(3));
        let steps: Vec<_> = steps.unwrap().map(Result::unwrap).collect();
        for step in [
            "e USING INDEX evidence_object_name (<expr>=?)",
            "f USING INDEX backup_file_name (<expr>=?)",
        ] {
            assert!(steps.iter().any(|found| found.contains(step)), "{steps:#?}");
        }
    }

    #[test]
    fn conversations_keep_the_deleted_ones_apart() {
        let (_folder, mut db) = with_evidence();
        started(&mut db, "j1", "6").unwrap();
        db.add_parsed("j1", &batch()).unwrap();
        let row = |lost| db.raw_rows("j1", 0, lost, 0, 1).unwrap()[0].id;
        let (live, gone) = (row(false), row(true));
        let of = |key: Option<&str>, lost, time_ms, number: &str| NewArtifact {
            conversation: key.map(str::to_owned),
            number: Some(number.to_owned()),
            ..message(if lost { gone } else { live }, lost, time_ms)
        };
        let group = |name: Option<&str>, lost, time_ms, number: &str| NewArtifact {
            chat: Some("g".to_owned()),
            chat_name: name.map(str::to_owned),
            name: Some("quem escreveu".to_owned()),
            ..of(Some("=g"), lost, time_ms, number)
        };
        let new = [
            of(Some("=+1"), false, Some(5), "1"),
            NewArtifact {
                kind: "CALL",
                name: Some("Ana".to_owned()),
                ..of(Some("=+1"), false, Some(6), "+1, 1, 2")
            },
            // De uma linha apagada: nem o nome nem o número são certos.
            NewArtifact {
                number_recovered: true,
                ..group(Some("nome apagado"), false, None, "11")
            },
            // Uma apagada mais recente não muda a conversa de lugar.
            of(Some("=+1"), true, Some(99), "outro"),
            of(Some("=só apagadas"), true, Some(100), "3"),
            group(None, false, None, "7"),
            group(None, false, Some(8), "8"),
            group(Some("nome apagado"), true, Some(9), "9"),
            // Uma pessoa do grupo não é uma mensagem.
            NewArtifact {
                kind: "MEMBER",
                ..of(Some("=g"), false, None, "10")
            },
            of(None, false, None, "x"),
        ];
        db.add_artifacts("j1", &new, &[]).unwrap();
        let rest = Batch::default();
        db.change_analysis(&end("j1", &rest, COMPLETED), &event("7"))
            .unwrap();

        let (total, found) = db.conversations("j1", 0, 9).unwrap();
        assert_eq!(total, 4);
        let seen: Vec<_> = found
            .iter()
            .map(|one| {
                let counts = [one.messages, one.calls, one.lost_messages, one.lost_calls];
                let people = one.people.join(" ");
                (
                    one.key.as_deref(),
                    one.name.as_deref(),
                    people,
                    counts,
                    one.last_ms,
                )
            })
            .collect();
        let people = |text: &str| text.to_owned();
        assert_eq!(
            seen,
            [
                (Some("=g"), None, people("8 7"), [3, 0, 1, 0], Some(8)),
                (
                    Some("=+1"),
                    Some("Ana"),
                    people("1 2"),
                    [1, 1, 1, 0],
                    Some(6)
                ),
                (None, None, people("x"), [1, 0, 0, 0], None),
                (
                    Some("=só apagadas"),
                    None,
                    people("3"),
                    [0, 0, 1, 0],
                    Some(100)
                ),
            ]
        );
        assert_eq!(db.conversations("j1", 1, 1).unwrap().1, found[1..2]);
        assert_eq!(db.conversations("outra", 0, 9).unwrap(), (0, vec![]));

        let read = |key, lost, skip| -> Vec<_> {
            let found = db.conversation("j1", key, lost, skip, 9).unwrap();
            found
                .into_iter()
                .map(|one| (one.kind, one.time_ms))
                .collect()
        };
        let (sms, call) = ("MESSAGE".to_owned(), "CALL".to_owned());
        let both = [(call, Some(6)), (sms.clone(), Some(5))];
        assert_eq!(read(Some("=+1"), false, 0), both);
        assert_eq!(read(Some("=+1"), false, 1), both[1..]);
        assert_eq!(read(Some("=+1"), true, 0), [(sms.clone(), Some(99))]);
        assert_eq!(read(None, false, 0), [(sms, None)]);

        // Pelo índice, sem abrir as mensagens; e sem as ordenar, se são as de uma conversa.
        for (query, count) in [
            (conversations_query(), 3),
            (people_query(), 3),
            (conversation_query(), 5),
        ] {
            let plan = format!("EXPLAIN QUERY PLAN {query}");
            let mut plan = db.connection.prepare(&plan).unwrap();
            let values = [const { rusqlite::types::Value::Null }; 5];
            let values = rusqlite::params_from_iter(values.into_iter().take(count));
            let steps = plan.query_map(values, |row| row.get::<_, String>(3));
            let steps: Vec<_> = steps.unwrap().map(Result::unwrap).collect();
            let index = "artifact USING COVERING INDEX artifact_conversation";
            assert!(
                steps.iter().any(|found| found.contains(index)),
                "{steps:#?}"
            );
            // Só as linhas da página se ordenam outra vez, depois de escolhidas.
            let mut choosing = steps
                .iter()
                .take_while(|step| !step.starts_with("SCAN shown"));
            let sorted = choosing.any(|step| step.contains("TEMP B-TREE"));
            assert!(!sorted || query == conversations_query(), "{steps:#?}");
        }
    }

    /// SEARCH-003: ler menos dá o mesmo do que ler tudo.
    #[test]
    fn reading_less_finds_the_same() {
        let (_folder, mut db) = with_evidence();
        started(&mut db, "j1", "6").unwrap();
        db.add_parsed("j1", &batch()).unwrap();
        let row = db.raw_rows("j1", 0, false, 0, 1).unwrap()[0].id;
        let mut state = 7_u64;
        let mut dice = |limit: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            usize::try_from((state >> 33) % limit).unwrap()
        };
        let mut new = Vec::new();
        for _ in 0..2000 {
            // Muitos com a mesma data, e alguns sem nenhuma.
            let time = [None, Some(i64::MIN), Some(i64::MAX), Some(5)][dice(4)];
            let time = if dice(4) == 0 {
                time
            } else {
                Some(i64::try_from(dice(50)).unwrap())
            };
            new.push(NewArtifact {
                kind: ["MESSAGE", "CALL", "MEMBER", "CONTACT"][dice(4)],
                ..message(row, dice(3) == 0, time)
            });
        }
        db.add_artifacts("j1", &new, &[]).unwrap();

        let mut all: Vec<(Option<i64>, i64, bool)> = Vec::new();
        let talk = ["MESSAGE", "CALL"];
        let visit =
            &mut |found: ScannedArtifact<'_>| all.push((found.time_ms, found.id, found.lost));
        db.scan_artifacts("j1", &talk, true, true, visit).unwrap();
        all.sort_unstable_by(|one, other| other.cmp(one));
        let counted = db.artifact_counts("j1").unwrap();
        // A correr, conta-se; acabada, está guardado.
        for ended in [false, true] {
            if ended {
                let rest = Batch::default();
                db.change_analysis(&end("j1", &rest, COMPLETED), &event("7"))
                    .unwrap();
                let kept = "SELECT COUNT(*) FROM artifact_total";
                let kept: usize = db.connection.query_row(kept, [], |row| row.get(0)).unwrap();
                assert_eq!((kept, counted.len()), (8, 8));
                assert_eq!(db.artifact_counts("j1").unwrap(), counted);
            }
            let edges = [
                None,
                Some(i64::MIN),
                Some(0),
                Some(5),
                Some(20),
                Some(i64::MAX),
            ];
            for (from, until) in edges
                .iter()
                .flat_map(|from| edges.map(|until| (*from, until)))
            {
                let bounded = (from, until) != (None, None);
                let inside = |time: Option<i64>| match time {
                    Some(time) => {
                        from.is_none_or(|from| time >= from)
                            && until.is_none_or(|until| time < until)
                    }
                    None => !bounded,
                };
                for lost in [false, true] {
                    let found = db
                        .dated_artifacts("j1", &talk, (from, until), lost, 60)
                        .unwrap();
                    let count = |lost| {
                        all.iter()
                            .filter(|one| one.2 == lost && inside(one.0))
                            .count() as u64
                    };
                    assert_eq!(
                        (found.live, found.lost),
                        (count(false), count(true)),
                        "{from:?} {until:?}"
                    );
                    let undated = all.iter().filter(|one| bounded && one.0.is_none()).count();
                    assert_eq!(found.undated, undated as u64);
                    let page = all.iter().filter(|one| one.2 == lost && inside(one.0));
                    let page: Vec<_> = page.take(60).map(|one| (one.0, one.1)).collect();
                    assert_eq!(found.latest, page, "{from:?} {until:?}");
                }
            }
        }
    }

    /// A migração 022 conta o que as análises acabadas têm; uma interrompida continua a contar-se de cada vez.
    #[test]
    fn earlier_analyses_have_their_totals() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.pragma_update(None, "foreign_keys", false).unwrap();
        let (before, after) = super::super::MIGRATIONS.split_at(21);
        for sql in before {
            db.execute_batch(sql).unwrap();
        }
        db.execute_batch(
            "DROP TRIGGER artifact_once;
             INSERT INTO processing_job (number, id, status, stop_reason, parser_name, parser_version,
               parser_module_hash, wal, journal, started_by, started_by_name, started_at, finished_at)
               VALUES (1, 'a', 'INCOMPLETE', 'x', 'sqlite', '1', 'h', 'NONE', 0, 'u', 'u', 't', 't'),
                 (2, 'b', 'RUNNING', NULL, 'sqlite', '1', 'h', 'NONE', 0, 'u', 'u', 't', NULL);
             INSERT INTO artifact (job_number, row_id, kind, lost, recently_deleted, number_recovered,
               text_unreadable)
               VALUES (1, 1, 'MESSAGE', 0, 0, 0, 0), (1, 2, 'MESSAGE', 0, 0, 0, 0),
                 (1, 3, 'MESSAGE', 1, 0, 0, 0), (2, 4, 'CALL', 0, 0, 0, 0);",
        )
        .unwrap();
        for sql in after {
            db.execute_batch(sql).unwrap();
        }
        let mut kept = db
            .prepare("SELECT job_number || kind || lost || count FROM artifact_total ORDER BY 1")
            .unwrap();
        let kept = kept.query_map([], |row| row.get(0)).unwrap();
        let kept: Vec<String> = kept.map(Result::unwrap).collect();
        assert_eq!(kept, ["1MESSAGE02", "1MESSAGE11"]);
    }

    #[test]
    fn a_page_of_messages_goes_through_the_index() {
        let (_folder, db) = with_evidence();
        let plan = format!("EXPLAIN QUERY PLAN {}", artifacts_query());
        let mut plan = db.connection.prepare(&plan).unwrap();
        let steps = plan.query_map(params!["j1", "CALL", true, 0, 9], |row| {
            row.get::<_, String>(3)
        });
        let steps: Vec<_> = steps.unwrap().map(Result::unwrap).collect();
        let step =
            "artifact USING COVERING INDEX artifact_time (job_number=? AND kind=? AND lost=?)";
        assert!(steps.iter().any(|found| found.contains(step)), "{steps:#?}");
        assert!(!steps.iter().any(|found| found.starts_with("SCAN a ")));
    }
}
