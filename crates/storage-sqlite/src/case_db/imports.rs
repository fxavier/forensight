//! Importações e evidência de um caso.

use rusqlite::{OptionalExtension as _, Transaction, params};

use super::{
    CaseDb, CustodyEvent, DocumentTotals, FileIdentity, FileTotals, IncidentRecord,
    backups::ORIGINAL,
    bookmarks::{Bookmark, MARK, MARKS, file_mark},
    catalog::{IDENTITY, UNREADABLE, file_identity, latest_identity},
};
use crate::connection::StorageError;

/// Uma importação que o operador acabou de confirmar.
#[derive(Debug)]
pub struct NewImport<'a> {
    pub session_id: &'a str,
    pub plan_id: &'a str,
    pub clearance_id: &'a str,
    pub source_description: &'a str,
    pub purpose: Option<&'a str>,
    pub authorization_reference: Option<&'a str>,
    pub plan_jcs: &'a str,
    pub plan_hash: &'a str,
    pub provider_id: &'a str,
    pub provider_version: &'a str,
    /// Identificador e descrição, em JSON, de cada item, pela ordem do plano.
    pub items: &'a [(String, String)],
    pub grant_hash: &'a str,
    pub expires_at: &'a str,
    /// A palavra-passe temporária que se vai pôr no iPhone.
    pub backup_password: Option<&'a str>,
}

/// Um objeto do cofre e o item do plano de que veio.
#[derive(Debug, Clone, Copy)]
pub struct NewEvidence<'a> {
    pub object_id: &'a str,
    pub session_id: &'a str,
    pub plan_item_id: &'a str,
    pub key_version: u32,
    /// Hash do conteúdo e tamanho. `None` se falhou a verificação: fica em quarentena.
    pub sealed: Option<(&'a str, u64)>,
}

/// Mudança numa importação. Fica na custódia, na mesma transação.
#[derive(Debug)]
pub enum ImportChange<'a> {
    Confirmed(NewImport<'a>),
    /// O broker aceitou a autorização, que não volta a servir.
    Started {
        session_id: &'a str,
    },
    Cancelling {
        session_id: &'a str,
    },
    /// Itens de que só se soube durante a importação. Cada um é `(id, descritor)`, como os do plano.
    Found {
        session_id: &'a str,
        items: &'a [(String, String)],
    },
    /// O que aconteceu à palavra-passe temporária.
    BackupPassword {
        session_id: &'a str,
        state: &'a str,
    },
    Sealed(NewEvidence<'a>),
    /// Um item que não foi adquirido, com o objeto em quarentena se o houver.
    ItemFailed {
        plan_item_id: &'a str,
        outcome: &'a str,
        reason_code: &'a str,
        quarantined: Option<NewEvidence<'a>>,
    },
    Finished {
        session_id: &'a str,
        status: &'a str,
    },
    /// Uma importação interrompida, já com tudo o que ficou no cofre apurado; ou uma falhada, de
    /// que afinal havia um objeto selado.
    Reconciled {
        session_id: &'a str,
        status: &'a str,
    },
    /// Foi feita por engano: o conteúdo deixa de se poder abrir. O resultado fica como estava.
    Voided {
        session_id: &'a str,
        reason: &'a str,
    },
    /// Afinal não foi engano.
    Restored {
        session_id: &'a str,
    },
}

/// O que o caso sabe de um objeto que ficou por confirmar no cofre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectRecord {
    /// Já está registado: só falta dizê-lo ao cofre.
    Recorded,
    /// O item ainda não tem resultado.
    Open,
    /// O item falhou por causa do disco, e o objeto pode afinal estar completo.
    StorageFailed,
    /// O item já tem outro resultado, sem este objeto.
    Settled,
    /// O caso não tem este item, de uma extração em que eles só se conhecem ao chegar.
    Unannounced,
    /// O caso não tem este item.
    Unknown,
}

/// Importações por fechar: as que ficaram a meio, e as falhadas que afinal têm objetos selados.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsettledImport {
    pub session_id: String,
    pub status: String,
    pub acquired: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRecord {
    pub session_id: String,
    pub source_description: String,
    pub purpose: Option<String>,
    pub authorization_reference: Option<String>,
    pub operator_name: String,
    pub status: String,
    pub created_at: String,
    pub finished_at: Option<String>,
    pub plan_hash: String,
    /// `IMPORT` ou `ACQUISITION`.
    pub source_type: String,
    pub provider_id: String,
    pub provider_version: String,
    /// `CONFIRMED` ou `APPROVED`.
    pub clearance: String,
    pub counts: ImportCounts,
    /// Porque não se adquiriram os que falharam: a razão e quantos, a mais frequente primeiro.
    pub problems: Vec<(Option<String>, u64)>,
    /// Os primeiros.
    pub items: Vec<ImportItemRecord>,
    /// Como em [`CaseDb::bare_folders`]. Vazia se não se pediram itens.
    pub bare_folders: Vec<String>,
    /// Os backups de iPhone que se podem abrir: o objeto e o caminho de cada `Manifest.db`.
    pub backups: Vec<(String, String)>,
    /// As bases em cópias cifradas do WhatsApp, e os ficheiros com nome de chave.
    pub copies: Vec<(String, String)>,
    pub key_files: Vec<(String, String)>,
    /// As respostas de um Android que têm mensagens, chamadas ou contactos.
    pub answers: Vec<(String, String)>,
    pub images: u64,
    /// Imagens de que falta ler a data, o local e a câmara.
    pub unread_images: u64,
    /// `None` se foi anulada, ou se não se pediram itens.
    pub files: Option<FileTotals>,
    /// O mesmo.
    pub documents: Option<DocumentTotals>,
    pub voided: Option<VoidRecord>,
    /// A palavra-passe temporária do backup, e o que lhe aconteceu.
    pub backup_password: Option<(String, String)>,
}

/// Um item de uma importação, com tudo o que se sabe dele.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FullItemRecord {
    pub plan_item_id: String,
    pub path: String,
    pub size_bytes: u64,
    pub modified_at_ms: Option<i64>,
    pub group_id: Option<String>,
    pub outcome: String,
    pub reason_code: Option<String>,
    pub object: Option<ObjectDetails>,
}

/// Um objeto do cofre, como o caso o registou.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectDetails {
    pub object_id: String,
    pub state: String,
    pub sha256: Option<String>,
    pub size_bytes: Option<u64>,
    pub hash_origin: String,
    pub acquired_at: String,
}

/// Quem anulou uma importação, quando e porquê.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoidRecord {
    pub voided_by: String,
    pub voided_at: String,
    pub reason: String,
}

/// Itens de uma importação.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportCounts {
    pub acquired: u64,
    /// Tentados, ou recusados, sem serem adquiridos.
    pub failed: u64,
    /// Os que um cancelamento, ou uma interrupção, deixou por fazer.
    pub stopped: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportItemRecord {
    pub path: String,
    /// O domínio e o caminho que tinha no telefone, se é de um backup já aberto.
    pub original: Option<String>,
    pub size_bytes: u64,
    pub outcome: String,
    pub reason_code: Option<String>,
    pub evidence: Option<EvidenceRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceRecord {
    pub object_id: String,
    pub state: String,
    pub sha256: Option<String>,
    pub acquired_at: String,
    /// O último.
    pub incident: Option<IncidentRecord>,
    /// `None` se ainda não se identificou, ou se não se conseguiu ler.
    pub identity: Option<FileIdentity>,
    /// Tentou-se identificar, e nunca se conseguiu ler.
    pub unreadable: bool,
    pub mark: Option<Bookmark>,
}

fn apply(
    transaction: &Transaction<'_>,
    change: &ImportChange<'_>,
    event: &CustodyEvent,
) -> Result<(), StorageError> {
    match change {
        ImportChange::Confirmed(import) => confirm(transaction, import, event),
        ImportChange::Started { session_id } => {
            one(transaction.execute(
                "UPDATE ingest_session SET status = 'RUNNING', started_at = ?2
                     WHERE id = ?1 AND status = 'READY'",
                [session_id, event.occurred_at.as_str()],
            )?)?;
            one(transaction.execute(
                "UPDATE plan_clearance SET grant_consumed_at = ?2
                     WHERE plan_hash = (SELECT plan_hash FROM plan WHERE session_id = ?1)",
                [session_id, event.occurred_at.as_str()],
            )?)
        }
        ImportChange::Cancelling { session_id } => one(transaction.execute(
            "UPDATE ingest_session SET status = 'CANCELLING'
                 WHERE id = ?1 AND status = 'RUNNING'",
            [session_id],
        )?),
        ImportChange::Found { session_id, items } => found(transaction, session_id, items),
        ImportChange::BackupPassword { session_id, state } => one(transaction.execute(
            "UPDATE backup_password SET state = ?2 WHERE session_id = ?1",
            [session_id, state],
        )?),
        ImportChange::Sealed(evidence) => {
            finish_item(transaction, evidence.plan_item_id, "ACQUIRED", None)?;
            add_evidence(transaction, evidence, event)
        }
        ImportChange::ItemFailed {
            plan_item_id,
            outcome,
            reason_code,
            quarantined,
        } => {
            finish_item(transaction, plan_item_id, outcome, Some(reason_code))?;
            match quarantined {
                Some(evidence) => add_evidence(transaction, evidence, event),
                None => Ok(()),
            }
        }
        ImportChange::Finished { session_id, status } => one(transaction.execute(
            "UPDATE ingest_session SET status = ?2, finished_at = ?3
                 WHERE id = ?1 AND status IN ('READY', 'RUNNING', 'CANCELLING')",
            [session_id, status, event.occurred_at.as_str()],
        )?),
        ImportChange::Reconciled { session_id, status } => one(transaction.execute(
            "UPDATE ingest_session SET status = ?2, finished_at = ?3
                 WHERE id = ?1 AND status IN ('INTERRUPTED', 'FAILED')",
            [session_id, status, event.occurred_at.as_str()],
        )?),
        ImportChange::Voided { session_id, reason } => one(transaction.execute(
            "UPDATE ingest_session
                 SET voided_by = ?2, voided_by_name = ?3, voided_at = ?4, void_reason = ?5
                 WHERE id = ?1 AND voided_at IS NULL
                   AND status NOT IN ('READY', 'RUNNING', 'CANCELLING')",
            params![
                session_id,
                event.actor_id,
                event.actor_name,
                event.occurred_at,
                reason
            ],
        )?),
        ImportChange::Restored { session_id } => one(transaction.execute(
            "UPDATE ingest_session SET voided_by = NULL, voided_by_name = NULL,
                   voided_at = NULL, void_reason = NULL
                 WHERE id = ?1 AND voided_at IS NOT NULL",
            [session_id],
        )?),
    }
}

impl CaseDb {
    /// Muda uma importação e regista o evento.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se a importação já não estiver como a mudança espera, ou se o caso
    /// já não estiver aberto quando é confirmada; ou se a escrita falhar.
    pub fn change_import(
        &mut self,
        change: &ImportChange<'_>,
        event: &CustodyEvent,
    ) -> Result<(), StorageError> {
        self.write(event, |transaction| apply(transaction, change, event))
    }

    /// Várias mudanças numa só escrita, cada uma com o seu evento. Ou ficam todas, ou nenhuma.
    ///
    /// # Errors
    /// Os de [`Self::change_import`].
    pub fn change_imports(
        &mut self,
        changes: &[(ImportChange<'_>, CustodyEvent)],
    ) -> Result<(), StorageError> {
        let chain = &self.chain;
        crate::ledger::write(&mut self.connection, |transaction| {
            for (change, event) in changes {
                apply(transaction, change, event)?;
                super::append(transaction, chain, event)?;
            }
            Ok(())
        })
    }

    /// A palavra-passe temporária com que saiu o backup deste objeto, se houve uma.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn temporary_password(&self, object_id: &str) -> Result<Option<String>, StorageError> {
        let found = self.connection.query_row(
            "SELECT password FROM backup_password JOIN evidence_object USING (session_id)
             WHERE evidence_object.id = ?1 AND backup_password.state <> 'NOT_SET'",
            [object_id],
            |row| row.get(0),
        );
        Ok(found.optional()?)
    }

    /// O plano de uma importação, tal como foi confirmado.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn plan(&self, session_id: &str) -> Result<Option<String>, StorageError> {
        let found = self.connection.query_row(
            "SELECT plan_jcs FROM plan WHERE session_id = ?1",
            [session_id],
            |row| row.get(0),
        );
        Ok(found.optional()?)
    }

    /// As pastas de um telefone que se abriram e vieram sem nada, tal como estão no plano.
    ///
    /// # Errors
    /// Se a leitura falhar.
    // ponytail: o SQLite volta a ler o JSON do plano inteiro; se pesar com muitos ficheiros, uma tabela.
    pub fn bare_folders(&self, session_id: &str) -> Result<Vec<String>, StorageError> {
        let mut query = self.connection.prepare(
            "SELECT value FROM plan, json_each(plan.plan_jcs, '$.device.bareFolderPaths')
             WHERE session_id = ?1 ORDER BY key",
        )?;
        let found = query.query_map([session_id], |row| row.get(0))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// A palavra-passe temporária posta no iPhone desta importação, e o que lhe aconteceu.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn backup_password(
        &self,
        session_id: &str,
    ) -> Result<Option<(String, String)>, StorageError> {
        let found = self.connection.query_row(
            "SELECT password, state FROM backup_password WHERE session_id = ?1",
            [session_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        );
        Ok(found.optional()?)
    }

    /// # Errors
    /// Se a leitura falhar.
    pub fn object_record(
        &self,
        session_id: &str,
        plan_item_id: &str,
        object_id: &str,
    ) -> Result<ObjectRecord, StorageError> {
        let found = self
            .connection
            .query_row(
                "SELECT e.id, outcome, reason_code
                 FROM plan_item JOIN plan ON plan.id = plan_id
                 LEFT JOIN evidence_object AS e ON e.plan_item_id = plan_item.id
                 WHERE plan_item.id = ?1 AND plan.session_id = ?2",
                [plan_item_id, session_id],
                |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .optional()?;
        Ok(match found {
            Some((Some(id), ..)) if id == object_id => ObjectRecord::Recorded,
            Some((None, outcome, _)) if outcome == "NOT_ATTEMPTED" => ObjectRecord::Open,
            Some((None, _, Some(reason)))
                if matches!(&*reason, "STORAGE_FULL" | "STORAGE_UNAVAILABLE") =>
            {
                ObjectRecord::StorageFailed
            }
            Some(_) => ObjectRecord::Settled,
            None if self.finds_items(session_id)? => ObjectRecord::Unannounced,
            None => ObjectRecord::Unknown,
        })
    }

    /// Se é uma extração de iPhone, cujos ficheiros só se conhecem ao chegar.
    fn finds_items(&self, session_id: &str) -> Result<bool, StorageError> {
        Ok(self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM plan WHERE session_id = ?1 AND provider_id = 'ios.backup.usb')",
            [session_id],
            |row| row.get(0),
        )?)
    }

    /// # Errors
    /// Se a leitura falhar.
    pub fn unsettled_imports(&self) -> Result<Vec<UnsettledImport>, StorageError> {
        let mut found = self.connection.prepare(
            "SELECT * FROM (
               SELECT s.id, s.status, s.created_at,
                      (SELECT COUNT(*) FROM plan_item JOIN plan ON plan.id = plan_id
                       WHERE plan.session_id = s.id AND outcome = 'ACQUIRED') AS acquired
               FROM ingest_session AS s
               WHERE status IN ('READY', 'RUNNING', 'CANCELLING', 'INTERRUPTED', 'FAILED'))
             WHERE status <> 'FAILED' OR acquired > 0 ORDER BY created_at, id",
        )?;
        let found = found.query_map([], |row| {
            Ok(UnsettledImport {
                session_id: row.get(0)?,
                status: row.get(1)?,
                acquired: row.get(3)?,
            })
        })?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// # Errors
    /// Se a leitura falhar.
    pub fn import_counts(&self, session_id: &str) -> Result<ImportCounts, StorageError> {
        Ok(self.connection.query_row(
            "SELECT COUNT(*) FILTER (WHERE outcome = 'ACQUIRED'),
                    COUNT(*) FILTER (WHERE outcome NOT IN ('ACQUIRED', 'NOT_ATTEMPTED')),
                    COUNT(*) FILTER (WHERE outcome IN ('CANCELLED', 'NOT_ATTEMPTED')), COUNT(*)
             FROM plan_item JOIN plan ON plan.id = plan_id WHERE session_id = ?1",
            [session_id],
            |row| {
                Ok(ImportCounts {
                    acquired: row.get(0)?,
                    failed: row.get(1)?,
                    stopped: row.get(2)?,
                    total: row.get(3)?,
                })
            },
        )?)
    }

    /// Os que falharam, juntos por razão: num telefone há centenas de pastas que ele não deixa abrir.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn import_problems(
        &self,
        session_id: &str,
    ) -> Result<Vec<(Option<String>, u64)>, StorageError> {
        let mut found = self.connection.prepare(
            "SELECT COALESCE(reason_code, json_extract(descriptor_json, '$.rejected')) AS reason,
                    COUNT(*) AS many
             FROM plan_item JOIN plan ON plan.id = plan_id
             WHERE session_id = ?1 AND outcome NOT IN ('ACQUIRED', 'NOT_ATTEMPTED')
             GROUP BY reason ORDER BY many DESC, reason",
        )?;
        let found = found.query_map([session_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// Itens de uma importação: primeiro os que falharam, ou cuja evidência já não passou numa
    /// verificação, depois os que ficaram por tentar e só então os outros adquiridos, para que um
    /// problema nunca fique escondido no meio de milhares. A ordem muda enquanto corre uma importação
    /// ou uma verificação: só depois de acabarem é que as páginas se podem juntar.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn import_items(
        &self,
        session_id: &str,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<ImportItemRecord>, StorageError> {
        let mut items = self.connection.prepare(&format!(
            // Primeiro a página, só com o que a ordena: o resto só se lê para esses itens.
            "WITH page AS (
               SELECT plan_item.id AS item_id, position,
                      CASE WHEN EXISTS (SELECT 1 FROM integrity_incident WHERE object_id = e.id)
                        THEN 0 WHEN outcome = 'ACQUIRED' THEN 2
                        WHEN outcome = 'NOT_ATTEMPTED' THEN 1 ELSE 0 END AS rank
               FROM plan_item JOIN plan ON plan.id = plan_id
               LEFT JOIN evidence_object AS e ON e.plan_item_id = plan_item.id
               WHERE plan.session_id = ?1
               ORDER BY rank, position
               LIMIT ?3 OFFSET ?2)
             SELECT json_extract(descriptor_json, '$.path'),
                    -- Do que um telefone responde só se sabe o tamanho depois de selado.
                    COALESCE(e.size_bytes, json_extract(descriptor_json, '$.sizeBytes')),
                    outcome,
                    -- Recusado ao planear, e parou-se antes de o dizer.
                    COALESCE(plan_item.reason_code, json_extract(descriptor_json, '$.rejected')),
                    e.id, e.state, e.hash_value, e.acquired_at,
                    i.reason_code, detected_by_name, detected_at, {ORIGINAL}, {IDENTITY}, {MARK}, {UNREADABLE}
             FROM page JOIN plan_item ON plan_item.id = item_id
             LEFT JOIN evidence_object AS e ON e.plan_item_id = plan_item.id
             LEFT JOIN integrity_incident AS i ON i.id =
               (SELECT id FROM integrity_incident WHERE object_id = e.id
                ORDER BY detected_at DESC, id DESC LIMIT 1)
             LEFT JOIN file_identity AS f ON f.id = ({})
             {MARKS}
             ORDER BY rank, page.position",
            latest_identity("e.id"),
        ))?;
        let items = items.query_map(params![session_id, offset, limit], |row| {
            let evidence = match row.get::<_, Option<String>>(4)? {
                Some(object_id) => Some(EvidenceRecord {
                    object_id,
                    state: row.get(5)?,
                    sha256: row.get(6)?,
                    acquired_at: row.get(7)?,
                    incident: match row.get(8)? {
                        Some(reason_code) => Some(IncidentRecord {
                            reason_code,
                            detected_by: row.get(9)?,
                            detected_at: row.get(10)?,
                        }),
                        None => None,
                    },
                    identity: file_identity(row, 12)?,
                    unreadable: row.get(21)?,
                    mark: file_mark(row, 17)?,
                }),
                None => None,
            };
            Ok(ImportItemRecord {
                path: row.get(0)?,
                size_bytes: row.get(1)?,
                outcome: row.get(2)?,
                reason_code: row.get(3)?,
                original: row.get(11)?,
                evidence,
            })
        })?;
        Ok(items.collect::<Result<_, _>>()?)
    }

    /// Todos os itens de uma importação, pela ordem do plano.
    ///
    /// # Errors
    /// Se a leitura falhar.
    // ponytail: até 500 000 de uma vez, o limite de uma importação.
    pub fn full_items(&self, session_id: &str) -> Result<Vec<FullItemRecord>, StorageError> {
        let mut items = self.connection.prepare(
            "SELECT plan_item.id, json_extract(descriptor_json, '$.path'),
                    json_extract(descriptor_json, '$.sizeBytes'),
                    json_extract(descriptor_json, '$.modifiedAtMs'),
                    json_extract(descriptor_json, '$.groupId'), outcome,
                    COALESCE(plan_item.reason_code, json_extract(descriptor_json, '$.rejected')),
                    e.id, state, hash_value, size_bytes, hash_origin, acquired_at
             FROM plan_item JOIN plan ON plan.id = plan_id
             LEFT JOIN evidence_object AS e ON e.plan_item_id = plan_item.id
             WHERE plan.session_id = ?1 ORDER BY position",
        )?;
        let items = items.query_map([session_id], |row| {
            let object = match row.get(7)? {
                Some(object_id) => Some(ObjectDetails {
                    object_id,
                    state: row.get(8)?,
                    sha256: row.get(9)?,
                    size_bytes: row.get(10)?,
                    hash_origin: row.get(11)?,
                    acquired_at: row.get(12)?,
                }),
                None => None,
            };
            Ok(FullItemRecord {
                plan_item_id: row.get(0)?,
                path: row.get(1)?,
                size_bytes: row.get(2)?,
                modified_at_ms: row.get(3)?,
                group_id: row.get(4)?,
                outcome: row.get(5)?,
                reason_code: row.get(6)?,
                object,
            })
        })?;
        Ok(items.collect::<Result<_, _>>()?)
    }

    /// As importações do caso, da mais recente para a mais antiga, com os primeiros `items` de cada
    /// uma.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn imports(&self, items: u32) -> Result<Vec<ImportRecord>, StorageError> {
        let mut sessions = self.connection.prepare(
            "SELECT s.id, source_description, purpose, authorization_reference, operator_name,
                    status, created_at, finished_at, plan.plan_hash, kind,
                    voided_by_name, voided_at, void_reason, source_type, provider_id,
                    provider_version
             FROM ingest_session AS s
             JOIN plan ON plan.session_id = s.id
             JOIN plan_clearance USING (plan_hash)
             ORDER BY created_at DESC, s.id DESC",
        )?;
        let mut records = sessions
            .query_map([], |row| {
                Ok(ImportRecord {
                    session_id: row.get(0)?,
                    source_description: row.get(1)?,
                    purpose: row.get(2)?,
                    authorization_reference: row.get(3)?,
                    operator_name: row.get(4)?,
                    status: row.get(5)?,
                    created_at: row.get(6)?,
                    finished_at: row.get(7)?,
                    plan_hash: row.get(8)?,
                    source_type: row.get(13)?,
                    provider_id: row.get(14)?,
                    provider_version: row.get(15)?,
                    clearance: row.get(9)?,
                    counts: ImportCounts {
                        acquired: 0,
                        failed: 0,
                        stopped: 0,
                        total: 0,
                    },
                    problems: Vec::new(),
                    items: Vec::new(),
                    bare_folders: Vec::new(),
                    backups: Vec::new(),
                    copies: Vec::new(),
                    key_files: Vec::new(),
                    answers: Vec::new(),
                    images: 0,
                    unread_images: 0,
                    files: None,
                    documents: None,
                    backup_password: None,
                    voided: match row.get(10)? {
                        Some(voided_by) => Some(VoidRecord {
                            voided_by,
                            voided_at: row.get(11)?,
                            reason: row.get(12)?,
                        }),
                        None => None,
                    },
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for record in &mut records {
            record.counts = self.import_counts(&record.session_id)?;
            // Percorre os itens todos: só se houver o que contar.
            if record.counts.failed > 0 {
                record.problems = self.import_problems(&record.session_id)?;
            }
            record.items = self.import_items(&record.session_id, 0, items)?;
            // Também se foi anulada: pode ter ficado no telefone.
            record.backup_password = self.backup_password(&record.session_id)?;
            if record.source_type == "ACQUISITION" && items > 0 {
                record.bare_folders = self.bare_folders(&record.session_id)?;
            }
            // Só para quem as mostra: com muitos ficheiros, custa.
            if record.voided.is_none() && items > 0 {
                record.backups = self.backup_sources(&record.session_id)?;
                (record.copies, record.key_files) = self.copy_sources(&record.session_id)?;
                record.answers = self.answer_sources(&record.session_id)?;
                (record.images, record.unread_images) = self.import_images(&record.session_id)?;
                let files = self.totals(&record.session_id, record.counts.acquired)?;
                record.documents = Some(self.document_totals(&record.session_id, &files)?);
                record.files = Some(files);
            }
        }
        Ok(records)
    }
}

fn confirm(
    transaction: &Transaction<'_>,
    import: &NewImport<'_>,
    event: &CustodyEvent,
) -> Result<(), StorageError> {
    // Só um caso aberto recebe evidência.
    one(transaction.execute(
        "INSERT INTO ingest_session (id, source_type, source_description, purpose,
           authorization_reference, operator_id, operator_name, status, created_at)
         SELECT ?1, CASE WHEN json_extract(?8, '$.device') IS NULL THEN 'IMPORT' ELSE 'ACQUISITION' END,
           ?2, ?3, ?4, ?5, ?6, 'READY', ?7
         FROM case_info WHERE status = 'OPEN'",
        params![
            import.session_id,
            import.source_description,
            import.purpose,
            import.authorization_reference,
            event.actor_id,
            event.actor_name,
            event.occurred_at,
            import.plan_jcs,
        ],
    )?)?;
    transaction.execute(
        "INSERT INTO plan (id, session_id, plan_jcs, plan_hash, provider_id, provider_version)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            import.plan_id,
            import.session_id,
            import.plan_jcs,
            import.plan_hash,
            import.provider_id,
            import.provider_version,
        ],
    )?;
    let mut insert = transaction.prepare(
        "INSERT INTO plan_item (id, plan_id, position, descriptor_json) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (position, (id, descriptor)) in (1_i64..).zip(import.items) {
        insert.execute(params![id, import.plan_id, position, descriptor])?;
    }
    transaction.execute(
        "INSERT INTO plan_clearance (id, plan_hash, kind, cleared_by, cleared_at, expires_at,
           grant_hash)
         VALUES (?1, ?2, 'CONFIRMED', ?3, ?4, ?5, ?6)",
        params![
            import.clearance_id,
            import.plan_hash,
            event.actor_id,
            event.occurred_at,
            import.expires_at,
            import.grant_hash,
        ],
    )?;
    if let Some(password) = import.backup_password {
        transaction.execute(
            "INSERT INTO backup_password (session_id, password) VALUES (?1, ?2)",
            [import.session_id, password],
        )?;
    }
    Ok(())
}

fn found(
    transaction: &Transaction<'_>,
    session_id: &str,
    items: &[(String, String)],
) -> Result<(), StorageError> {
    // Só se juntam itens a uma importação a correr.
    let place = transaction.query_row(
        "SELECT plan.id, (SELECT COALESCE(MAX(position), 0) FROM plan_item WHERE plan_id = plan.id)
         FROM plan JOIN ingest_session AS s ON s.id = session_id
         WHERE s.id = ?1 AND status IN ('RUNNING', 'CANCELLING')",
        [session_id],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
    );
    let (plan_id, last) = place.optional()?.ok_or(StorageError::Conflict)?;
    let mut insert = transaction.prepare(
        "INSERT INTO plan_item (id, plan_id, position, descriptor_json) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (position, (id, descriptor)) in (last.saturating_add(1)..).zip(items) {
        insert.execute(params![id, plan_id, position, descriptor])?;
    }
    Ok(())
}

fn finish_item(
    transaction: &Transaction<'_>,
    id: &str,
    outcome: &str,
    reason_code: Option<&str>,
) -> Result<(), StorageError> {
    one(transaction.execute(
        "UPDATE plan_item SET outcome = ?2, reason_code = ?3
         WHERE id = ?1 AND (outcome = 'NOT_ATTEMPTED'
           OR reason_code IN ('STORAGE_FULL', 'STORAGE_UNAVAILABLE'))",
        params![id, outcome, reason_code],
    )?)
}

fn add_evidence(
    transaction: &Transaction<'_>,
    evidence: &NewEvidence<'_>,
    event: &CustodyEvent,
) -> Result<(), StorageError> {
    let (hash, size) = evidence.sealed.unzip();
    // O item tem de ser desta sessão; o caminho é o do plano, e não o que alguém disser agora.
    one(transaction.execute(
        "INSERT INTO evidence_object (id, session_id, plan_item_id, source_path, hash_algorithm,
           hash_value, hash_origin, size_bytes, key_version, state, acquired_at, object_group_id)
         SELECT ?1, plan.session_id, plan_item.id, json_extract(descriptor_json, '$.path'),
           'SHA-256', ?4, 'HOST_ONLY', ?5, ?6, ?7, ?8, json_extract(descriptor_json, '$.groupId')
         FROM plan_item JOIN plan ON plan.id = plan_id
         WHERE plan_item.id = ?3 AND plan.session_id = ?2",
        params![
            evidence.object_id,
            evidence.session_id,
            evidence.plan_item_id,
            hash,
            size,
            evidence.key_version,
            if evidence.sealed.is_some() {
                "SEALED"
            } else {
                "QUARANTINED"
            },
            event.occurred_at,
        ],
    )?)
}

pub(super) fn one(changed: usize) -> Result<(), StorageError> {
    if changed == 1 {
        Ok(())
    } else {
        Err(StorageError::Conflict)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::{
        super::tests::{database, event},
        *,
    };
    use crate::CaseFileChange;

    const HASH: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    fn items() -> Vec<(String, String)> {
        ["i1", "i2"]
            .map(|id| {
                let descriptor = format!(r#"{{"path":"/origem/{id}","sizeBytes":5}}"#);
                (id.to_owned(), descriptor)
            })
            .to_vec()
    }

    pub(in super::super) fn import(items: &[(String, String)]) -> ImportChange<'_> {
        ImportChange::Confirmed(NewImport {
            session_id: "s",
            plan_id: "p",
            clearance_id: "c",
            source_description: "Telemóvel",
            purpose: None,
            authorization_reference: Some("ref"),
            plan_jcs: "{}",
            plan_hash: "sha256:x",
            provider_id: "import.local",
            provider_version: "0.1.0",
            items,
            grant_hash: "sha256:g",
            expires_at: "t",
            backup_password: None,
        })
    }

    pub(in super::super) fn evidence(item: &'static str, sealed: bool) -> NewEvidence<'static> {
        NewEvidence {
            object_id: match item {
                "i1" => "o1",
                "i3" => "o3",
                "i4" => "o4",
                _ => "o2",
            },
            session_id: "s",
            plan_item_id: item,
            key_version: 1,
            sealed: sealed.then_some((HASH, 5)),
        }
    }

    pub(in super::super) const STARTED: ImportChange<'_> =
        ImportChange::Started { session_id: "s" };
    const PARTIAL: ImportChange<'_> = ImportChange::Finished {
        session_id: "s",
        status: "PARTIAL",
    };

    #[test]
    fn an_import_goes_from_confirmation_to_its_result() {
        let (_folder, mut db) = database();
        let items = items();
        db.change_import(&import(&items), &event("2")).unwrap();
        db.change_import(&STARTED, &event("3")).unwrap();
        let sealed = ImportChange::Sealed(evidence("i1", true));
        db.change_import(&sealed, &event("4")).unwrap();
        let counts = |acquired, failed| ImportCounts {
            acquired,
            failed,
            stopped: 2 - acquired - failed,
            total: 2,
        };
        assert_eq!(db.import_counts("s"), Ok(counts(1, 0)));
        let failed = ImportChange::ItemFailed {
            plan_item_id: "i2",
            outcome: "FAILED",
            reason_code: "INTEGRITY_CHECK_FAILED",
            quarantined: Some(evidence("i2", false)),
        };
        db.change_import(&failed, &event("5")).unwrap();
        db.change_import(&PARTIAL, &event("6")).unwrap();

        assert_eq!(db.import_counts("s"), Ok(counts(1, 1)));
        let problem = (Some("INTEGRITY_CHECK_FAILED".to_owned()), 1);
        assert_eq!(db.import_problems("s"), Ok(vec![problem]));
        let [found] = &db.imports(9).unwrap()[..] else {
            panic!("one import expected");
        };
        assert_eq!(
            (found.status.as_str(), &*found.clearance),
            ("PARTIAL", "CONFIRMED")
        );
        assert_eq!(found.operator_name, "Ana Sitoe");
        assert_eq!(found.authorization_reference.as_deref(), Some("ref"));
        // Primeiro o que falhou.
        let [second, first] = &found.items[..] else {
            panic!("two items expected");
        };
        assert_eq!((first.path.as_str(), first.size_bytes), ("/origem/i1", 5));
        let object = first.evidence.as_ref().unwrap();
        assert_eq!(
            (&*object.state, object.sha256.as_deref()),
            ("SEALED", Some(HASH))
        );
        assert_eq!(
            second.reason_code.as_deref(),
            Some("INTEGRITY_CHECK_FAILED")
        );
        let object = second.evidence.as_ref().unwrap();
        assert_eq!(
            (&*object.state, object.sha256.as_deref()),
            ("QUARANTINED", None)
        );

        // Nada disto se repete, e uma recusa não deixa evento.
        for change in [STARTED, sealed, failed, PARTIAL] {
            let refused = db.change_import(&change, &event("7"));
            assert_eq!(refused, Err(StorageError::Conflict), "{change:?}");
        }
        assert!(db.change_import(&import(&items), &event("7")).is_err());
        let (events, intact) = db.custody().unwrap();
        assert_eq!((events.len(), intact), (6, Ok(())));
    }

    /// Um caso com `o1` selado e `o2` em quarentena, e cinco eventos.
    pub(in super::super) fn with_evidence() -> (tempfile::TempDir, CaseDb) {
        let (folder, mut db) = database();
        db.change_import(&import(&items()), &event("2")).unwrap();
        db.change_import(&STARTED, &event("3")).unwrap();
        let sealed = ImportChange::Sealed(evidence("i1", true));
        db.change_import(&sealed, &event("4")).unwrap();
        let failed = ImportChange::ItemFailed {
            plan_item_id: "i2",
            outcome: "FAILED",
            reason_code: "INTEGRITY_CHECK_FAILED",
            quarantined: Some(evidence("i2", false)),
        };
        db.change_import(&failed, &event("5")).unwrap();
        (folder, db)
    }

    #[test]
    fn a_closed_case_receives_nothing_new() {
        let (_folder, mut db) = database();
        let close = CaseFileChange::Status {
            from: "OPEN",
            to: "CLOSED",
        };
        db.change(&close, &event("2")).unwrap();
        let refused = db.change_import(&import(&items()), &event("3"));
        assert_eq!(refused, Err(StorageError::Conflict));
        assert!(db.imports(9).unwrap().is_empty());
    }

    /// EVD-002.
    #[test]
    fn sealed_evidence_and_its_plan_cannot_be_changed() {
        let (_folder, mut db) = database();
        db.change_import(&import(&items()), &event("2")).unwrap();
        db.change_import(&STARTED, &event("3")).unwrap();
        let sealed = ImportChange::Sealed(evidence("i1", true));
        db.change_import(&sealed, &event("4")).unwrap();
        let before = db.imports(9).unwrap();
        for change in [
            "UPDATE evidence_object SET hash_value = 'x'",
            "UPDATE evidence_object SET state = 'QUARANTINED'",
            "UPDATE evidence_object SET source_path = 'x'",
            "DELETE FROM evidence_object",
            "INSERT OR REPLACE INTO evidence_object
               SELECT id, session_id, plan_item_id, 'x', hash_algorithm, hash_value, hash_origin,
                 size_bytes, key_version, state, acquired_at, NULL FROM evidence_object",
            "UPDATE plan SET plan_jcs = 'x'",
            "DELETE FROM plan",
            "UPDATE plan_item SET descriptor_json = '{}'",
            "UPDATE plan_item SET outcome = 'FAILED' WHERE id = 'i1'",
            "DELETE FROM plan_item",
            "UPDATE plan_clearance SET kind = 'APPROVED'",
            "UPDATE plan_clearance SET grant_consumed_at = NULL",
            "DELETE FROM plan_clearance",
            // Selado sem hash, ou com um estado que não existe aqui.
            "INSERT INTO evidence_object SELECT 'o9', 's', 'i2', 'x', 'SHA-256', NULL, 'HOST_ONLY',
               5, 1, 'SEALED', 't', NULL",
            "INSERT INTO evidence_object SELECT 'o9', 's', 'i2', 'x', 'SHA-256', 'h', 'HOST_ONLY',
               5, 1, 'HASHED', 't', NULL",
        ] {
            assert!(db.connection.execute_batch(change).is_err(), "{change}");
        }
        assert_eq!(db.imports(9).unwrap(), before);
    }

    #[test]
    fn the_folders_that_came_with_nothing_are_read_from_the_plan() {
        for (plan, expected) in [
            (
                r#"{"device":{"bareFolderPaths":["/b/","/a \"ç\"/"]}}"#,
                &["/b/", "/a \"ç\"/"][..],
            ),
            (r#"{"device":{}}"#, &[]),
            ("{}", &[]),
        ] {
            let (_folder, mut db) = database();
            let items = items();
            let ImportChange::Confirmed(mut new) = import(&items) else {
                panic!("not a confirmation");
            };
            new.plan_jcs = plan;
            db.change_import(&ImportChange::Confirmed(new), &event("2"))
                .unwrap();
            assert_eq!(db.bare_folders("s").unwrap(), expected);
        }
    }

    /// Fica no caso com a confirmação, e nunca se perde nem se troca.
    #[test]
    fn a_backup_password_is_kept_before_it_is_used() {
        let (_folder, mut db) = database();
        let items = items();
        let ImportChange::Confirmed(mut new) = import(&items) else {
            panic!("not a confirmation");
        };
        new.backup_password = Some("abcd-ef01");
        db.change_import(&ImportChange::Confirmed(new), &event("2"))
            .unwrap();
        let stored = |db: &CaseDb| db.imports(0).unwrap().remove(0).backup_password;
        let is = |state: &str| Some(("abcd-ef01".to_owned(), state.to_owned()));
        assert_eq!(stored(&db), is("PREPARED"));
        let sealed = ImportChange::Sealed(evidence("i1", true));
        db.change_import(&sealed, &event("3")).unwrap();
        for (at, state, opens) in [("4", "SET", true), ("5", "NOT_SET", false)] {
            let change = ImportChange::BackupPassword {
                session_id: "s",
                state,
            };
            db.change_import(&change, &event(at)).unwrap();
            assert_eq!(stored(&db), is(state));
            assert_eq!(db.temporary_password("o1").unwrap().is_some(), opens);
        }
        for wrong in [
            "DELETE FROM backup_password",
            "UPDATE backup_password SET password = 'x'",
            "UPDATE backup_password SET state = 'x'",
        ] {
            assert!(db.connection.execute_batch(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn evidence_only_enters_for_an_item_of_its_session() {
        let (_folder, mut db) = database();
        db.change_import(&import(&items()), &event("2")).unwrap();
        for wrong in [
            NewEvidence {
                session_id: "outra",
                ..evidence("i1", true)
            },
            NewEvidence {
                plan_item_id: "outro",
                ..evidence("i1", true)
            },
        ] {
            let refused = db.change_import(&ImportChange::Sealed(wrong), &event("3"));
            assert_eq!(refused, Err(StorageError::Conflict), "{wrong:?}");
        }
        assert_eq!(db.import_counts("s").unwrap().acquired, 0);
    }

    #[test]
    fn evidence_keeps_the_group_of_its_plan_item() {
        let (_folder, mut db) = database();
        let mut items = items();
        items[0].1 = r#"{"path":"/origem/a.db","sizeBytes":5,"groupId":"g"}"#.to_owned();
        db.change_import(&import(&items), &event("2")).unwrap();
        for item in ["i1", "i2"] {
            let sealed = ImportChange::Sealed(evidence(item, true));
            db.change_import(&sealed, &event(item)).unwrap();
        }
        let group = |object: &str| {
            db.connection
                .query_row(
                    "SELECT object_group_id FROM evidence_object WHERE id = ?1",
                    [object],
                    |row| row.get::<_, Option<String>>(0),
                )
                .unwrap()
        };
        assert_eq!((group("o1").as_deref(), group("o2")), (Some("g"), None));
    }

    #[test]
    fn an_interrupted_import_is_settled_by_what_the_vault_kept() {
        let (_folder, mut db) = database();
        db.change_import(&import(&items()), &event("2")).unwrap();
        db.change_import(&STARTED, &event("3")).unwrap();
        let record = |db: &CaseDb, item: &str, object: &str| db.object_record("s", item, object);
        assert_eq!(record(&db, "i1", "o1"), Ok(ObjectRecord::Open));
        assert_eq!(record(&db, "i9", "o1"), Ok(ObjectRecord::Unknown));
        assert_eq!(
            db.object_record("outra", "i1", "o1"),
            Ok(ObjectRecord::Unknown)
        );
        let failed = |reason_code| ImportChange::ItemFailed {
            plan_item_id: "i1",
            outcome: "FAILED",
            reason_code,
            quarantined: None,
        };
        let full = failed("STORAGE_FULL");
        db.change_import(&full, &event("4")).unwrap();
        assert_eq!(record(&db, "i1", "o1"), Ok(ObjectRecord::StorageFailed));

        let settle = |status| ImportChange::Reconciled {
            session_id: "s",
            status,
        };
        // Primeiro tem de se saber que parou.
        assert!(db.change_import(&settle("FAILED"), &event("5")).is_err());
        let interrupted = ImportChange::Finished {
            session_id: "s",
            status: "INTERRUPTED",
        };
        db.change_import(&interrupted, &event("5")).unwrap();
        db.change_import(&settle("FAILED"), &event("6")).unwrap();
        assert_eq!(db.unsettled_imports(), Ok(vec![]));

        // Afinal o objeto estava inteiro.
        let sealed = ImportChange::Sealed(evidence("i1", true));
        db.change_import(&sealed, &event("7")).unwrap();
        assert_eq!(record(&db, "i1", "o1"), Ok(ObjectRecord::Recorded));
        assert_eq!(record(&db, "i1", "o2"), Ok(ObjectRecord::Settled));
        let expected = UnsettledImport {
            session_id: "s".to_owned(),
            status: "FAILED".to_owned(),
            acquired: 1,
        };
        assert_eq!(db.unsettled_imports(), Ok(vec![expected]));
        db.change_import(&settle("PARTIAL"), &event("8")).unwrap();
        assert_eq!(db.unsettled_imports(), Ok(vec![]));
        assert!(db.change_import(&settle("FAILED"), &event("9")).is_err());

        // Outro motivo é definitivo.
        let changed = ImportChange::ItemFailed {
            plan_item_id: "i2",
            outcome: "FAILED",
            reason_code: "SOURCE_CHANGED",
            quarantined: None,
        };
        db.change_import(&changed, &event("9")).unwrap();
        assert_eq!(record(&db, "i2", "o2"), Ok(ObjectRecord::Settled));
        assert!(db.change_import(&full, &event("9")).is_err());
    }

    /// IMP-002: anular é uma marca. O resultado, os objetos e a custódia ficam como estavam.
    #[test]
    fn a_voided_import_keeps_everything_and_can_be_restored() {
        let (_folder, mut db) = with_evidence();
        db.change_import(&PARTIAL, &event("6")).unwrap();
        let void = |reason| ImportChange::Voided {
            session_id: "s",
            reason,
        };
        let restore = ImportChange::Restored { session_id: "s" };
        let before = db.imports(9).unwrap();
        assert_eq!(before[0].voided, None);
        assert!(db.change_import(&restore, &event("7")).is_err());

        db.change_import(&void("Pasta errada"), &event("7"))
            .unwrap();
        let mut voided = db.imports(9).unwrap();
        let mark = voided[0].voided.take().unwrap();
        assert_eq!(
            (&*mark.voided_by, &*mark.reason),
            ("Ana Sitoe", "Pasta errada")
        );
        // O que se sabia dos ficheiros não se mostra enquanto estiver anulada.
        assert_eq!(voided[0].files, None);
        voided[0].files.clone_from(&before[0].files);
        assert_eq!(voided[0].documents, None);
        voided[0].documents = before[0].documents;
        assert_eq!(voided, before);
        // O primeiro motivo não se troca por outro.
        assert!(db.change_import(&void("Outro"), &event("8")).is_err());

        db.change_import(&restore, &event("8")).unwrap();
        assert_eq!(db.imports(9).unwrap(), before);
        let (events, intact) = db.custody().unwrap();
        assert_eq!((events.len(), intact), (8, Ok(())));
        // Uma marca a meio não entra.
        let half = "UPDATE ingest_session SET voided_at = 't'";
        assert!(db.connection.execute_batch(half).is_err());
    }

    #[test]
    fn an_import_is_not_voided_while_it_runs() {
        let (_folder, mut db) = database();
        let void = ImportChange::Voided {
            session_id: "s",
            reason: "x",
        };
        let cancelling = ImportChange::Cancelling { session_id: "s" };
        assert!(db.change_import(&void, &event("2")).is_err());
        db.change_import(&import(&items()), &event("2")).unwrap();
        for (seq, next) in [("3", STARTED), ("4", cancelling), ("5", PARTIAL)] {
            assert!(db.change_import(&void, &event(seq)).is_err(), "{next:?}");
            db.change_import(&next, &event(seq)).unwrap();
        }
        db.change_import(&void, &event("6")).unwrap();
    }

    #[test]
    fn a_cancelled_import_passes_through_cancelling_and_items_come_in_pages() {
        let (_folder, mut db) = database();
        let cancelling = ImportChange::Cancelling { session_id: "s" };
        db.change_import(&import(&items()), &event("2")).unwrap();
        assert!(db.change_import(&cancelling, &event("3")).is_err());
        db.change_import(&STARTED, &event("3")).unwrap();
        let sealed = ImportChange::Sealed(evidence("i1", true));
        db.change_import(&sealed, &event("4")).unwrap();
        db.change_import(&cancelling, &event("5")).unwrap();
        assert!(db.change_import(&cancelling, &event("6")).is_err());
        assert_eq!(db.imports(1).unwrap()[0].status, "CANCELLING");
        let cancelled = ImportChange::Finished {
            session_id: "s",
            status: "CANCELLED",
        };
        db.change_import(&cancelled, &event("6")).unwrap();

        // Uma página de cada vez, e o que falta antes do que está selado.
        assert_eq!(db.imports(1).unwrap()[0].items.len(), 1);
        let page = |offset| {
            let mut items = db.import_items("s", offset, 1).unwrap();
            items.pop().map(|item| item.outcome)
        };
        assert_eq!(page(0).as_deref(), Some("NOT_ATTEMPTED"));
        assert_eq!(page(1).as_deref(), Some("ACQUIRED"));
        assert_eq!(page(2), None);
    }
}
