//! `case.db`: um caso, os seus membros e a cadeia de custódia.

use std::{
    fs,
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
};

use domain_cases::CaseDetails;
use domain_custody::{Break, BreakKind, Chain, Link, canonical};
use rusqlite::{Connection, Row, Transaction, params};
use serde_json::{Value, json};

use crate::{
    connection::{self, StorageError},
    ledger,
};

mod analyses;
mod artifacts;
mod backups;
mod bookmarks;
mod catalog;
mod checkpoints;
mod documents;
mod files;
mod found;
mod hash_lists;
mod images;
mod imports;
mod index;
mod likeness;
mod verifications;

pub use analyses::{
    AnalysisChange, AnalysisEnd, AnalysisRecord, AnalysisSource, Batch, BesideRecord, InputRole,
    NewAnalysis, NewRow, NewTable, NewWarning, RowRecord, SourceObject, TableRecord, WarningRecord,
};
pub use artifacts::{
    ArtifactCount, ArtifactMedia, ArtifactNote, ArtifactRecord, ContactName, ConversationRecord,
    DatedArtifacts, MediaFile, MissingArtifacts, NAMES, NewArtifact, RawRow, ScannedArtifact,
};
pub use backups::{BackupFileRecord, BackupRecord, NewBackupFile, ObjectCipher};
pub use bookmarks::{Bookmark, MarkedArtifact, MarkedFile};
pub use catalog::{FileFilter, FileIdentity, FilePage, FileRecord, Incomparable};
pub use checkpoints::{AnchorRecord, CheckpointRecord, NewCheckpoint};
pub use documents::{DocumentData, DocumentRecord, DocumentTotals, READABLE};
pub use files::{FileData, FileGroup, FileTotals};
pub use found::{DatedFile, DatedImage, ReadDocument};
pub use hash_lists::{HashListRecord, ListedIn, NewHashList};
pub use images::{ImageCounts, ImageData, ImageRecord, is_image, is_image_format};
pub use imports::{
    EvidenceRecord, FullItemRecord, ImportChange, ImportCounts, ImportItemRecord, ImportRecord,
    NewEvidence, NewImport, ObjectDetails, ObjectRecord, UnsettledImport,
};
pub use index::{IndexPart, IndexState, SearchParty, Searched};
pub use likeness::{Likeness, LikenessTotals, SimilarImage, SimilarPage, Untried};
pub use verifications::{
    IncidentRecord, NewVerification, SealedRecord, VerificationChange, VerificationRecord,
};

const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/case/001.sql"),
    include_str!("../migrations/case/002.sql"),
    include_str!("../migrations/case/003.sql"),
    include_str!("../migrations/case/004.sql"),
    include_str!("../migrations/case/005.sql"),
    include_str!("../migrations/case/006.sql"),
    include_str!("../migrations/case/007.sql"),
    include_str!("../migrations/case/008.sql"),
    include_str!("../migrations/case/009.sql"),
    include_str!("../migrations/case/010.sql"),
    include_str!("../migrations/case/011.sql"),
    include_str!("../migrations/case/012.sql"),
    include_str!("../migrations/case/013.sql"),
    include_str!("../migrations/case/014.sql"),
    include_str!("../migrations/case/015.sql"),
    include_str!("../migrations/case/016.sql"),
    include_str!("../migrations/case/017.sql"),
    include_str!("../migrations/case/018.sql"),
    include_str!("../migrations/case/019.sql"),
    include_str!("../migrations/case/020.sql"),
    include_str!("../migrations/case/021.sql"),
    include_str!("../migrations/case/022.sql"),
    include_str!("../migrations/case/023.sql"),
    include_str!("../migrations/case/024.sql"),
    include_str!("../migrations/case/025.sql"),
];

/// Pasta com uma pasta por caso.
const CASES: &str = "cases";
const FILE: &str = "case.db";
const RECOVERY_FILE: &str = "recovery.json";
/// Tem umas centenas de bytes: um ficheiro maior é outra coisa.
const MAX_RECOVERY_FILE: u64 = 64 * 1024;

/// Evento de custódia, ainda sem lugar na cadeia. O nome vai com ele: tem de se ler sem a `app.db`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustodyEvent {
    pub id: String,
    pub actor_id: String,
    pub actor_name: String,
    pub action: &'static str,
    pub detail: Value,
    /// RFC 3339, em UTC.
    pub occurred_at: String,
}

/// O caso, como os membros o veem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseInfo {
    pub number: String,
    pub details: CaseDetails,
    pub status: String,
    pub created_at: String,
}

/// Um caso que ainda não existe.
#[derive(Debug)]
pub struct NewCaseFile<'a> {
    pub id: &'a str,
    pub number: &'a str,
    pub details: &'a CaseDetails,
    /// Utilizadores que são membros desde o início.
    pub members: &'a [&'a str],
    /// A cópia da chave para a recuperação, opaca. Fica ao lado da base, e não só na `app.db`, que
    /// não se abre noutra máquina.
    pub recovery: &'a str,
}

/// Mudança num caso aberto. Fica na custódia, na mesma transação.
#[derive(Debug)]
pub enum CaseFileChange<'a> {
    Status {
        from: &'a str,
        to: &'a str,
    },
    AddMember(&'a str),
    RemoveMember(&'a str),
    /// Só fica o evento: quem é restaurado já consta como membro, e tem de continuar a constar.
    RestoreMember(&'a str),
    /// Com a chave de recuperação. Só estes ficam a constar como membros.
    Recover(&'a [&'a str]),
    /// Só fica o evento: o que saiu não muda o caso. Tem de ser o que a custódia dizia até
    /// `through`.
    Exported {
        through: i64,
    },
    /// Só fica o evento: diz como acabou uma exportação já registada.
    ExportEnded,
}

pub struct CaseDb {
    connection: Connection,
    chain: Chain,
}

impl CaseDb {
    /// Cria a base de um caso com o seu primeiro evento, numa só transação. Se falhar, não fica
    /// nada.
    ///
    /// # Errors
    /// Se o caso já tiver uma pasta ou se o disco falhar.
    pub fn create(
        folder: &Path,
        key: &str,
        case: &NewCaseFile<'_>,
        event: &CustodyEvent,
    ) -> Result<(), StorageError> {
        let home = home(folder, case.id);
        fs::create_dir_all(folder.join(CASES)).map_err(io_error)?;
        // `create_dir` recusa uma pasta que já exista: nunca se escreve por cima de um caso.
        fs::create_dir(&home).map_err(io_error)?;
        let created = Self::fill(&home, key, case, event)
            .and_then(|()| make_durable(folder, &home).map_err(io_error));
        if created.is_err() {
            // Foi criada aqui e não chegou a ter nada. Se ficar, só aparece entre os casos por
            // recuperar.
            let _ = fs::remove_dir_all(&home);
        }
        created
    }

    fn fill(
        home: &Path,
        key: &str,
        case: &NewCaseFile<'_>,
        event: &CustodyEvent,
    ) -> Result<(), StorageError> {
        let connection = connection::open(&home.join(FILE), key, true, MIGRATIONS)?;
        let mut db = Self {
            connection,
            chain: Chain::custody(case.id),
        };
        db.write(event, |transaction| {
            transaction.execute(
                "INSERT INTO case_info (id, case_number, reference, process_number, title,
                   classification, status, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'OPEN', ?7)",
                params![
                    case.id,
                    case.number,
                    case.details.reference,
                    case.details.process_number,
                    case.details.title,
                    case.details.classification,
                    event.occurred_at,
                ],
            )?;
            for member in case.members {
                transaction.execute(
                    "INSERT INTO case_member (user_id, added_at) VALUES (?1, ?2)",
                    [member, event.occurred_at.as_str()],
                )?;
            }
            Ok(())
        })?;
        // Só depois da base: com esta cópia, o caso já se pode recuperar.
        fs::File::create_new(home.join(RECOVERY_FILE))
            .and_then(|mut file| {
                file.write_all(case.recovery.as_bytes())?;
                file.sync_all()
            })
            .map_err(io_error)
    }

    /// Abre a base de um caso com a chave que o broker deu. Nunca a cria.
    ///
    /// # Errors
    /// [`StorageError::Unreadable`] se a chave não servir ou se o ficheiro faltar; ou se a base for
    /// mais recente do que o produto ou se o disco falhar.
    pub fn open(folder: &Path, case_id: &str, key: &str) -> Result<Self, StorageError> {
        let path = home(folder, case_id).join(FILE);
        // Quem pede sabe que o caso existe: um ficheiro em falta é uma perda, e não falta de espaço.
        if !path.try_exists().map_err(io_error)? {
            return Err(StorageError::Unreadable);
        }
        Ok(Self {
            connection: connection::open(&path, key, false, MIGRATIONS)?,
            chain: Chain::custody(case_id),
        })
    }

    /// # Errors
    /// Se a leitura falhar.
    pub fn info(&self) -> Result<CaseInfo, StorageError> {
        Ok(self.connection.query_row(
            "SELECT case_number, reference, title, classification, process_number, status,
                    created_at
             FROM case_info",
            [],
            |row| {
                Ok(CaseInfo {
                    number: row.get(0)?,
                    details: CaseDetails {
                        reference: row.get(1)?,
                        title: row.get(2)?,
                        classification: row.get(3)?,
                        process_number: row.get(4)?,
                    },
                    status: row.get(5)?,
                    created_at: row.get(6)?,
                })
            },
        )?)
    }

    /// Identificadores de quem consta como membro.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn members(&self) -> Result<Vec<String>, StorageError> {
        let mut query = self
            .connection
            .prepare("SELECT user_id FROM case_member ORDER BY added_at, user_id")?;
        let members = query
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(members)
    }

    /// Eventos de custódia, por ordem, e o primeiro ponto em que a cadeia se parte.
    ///
    /// # Errors
    /// Se a leitura falhar.
    // ponytail: lê tudo para a memória; passar a ler por partes se um caso tiver muitos eventos.
    pub fn custody(&self) -> Result<(Vec<Link>, Result<(), Break>), StorageError> {
        let mut query = self.connection.prepare(
            "SELECT seq, payload_jcs, prev_hash, event_hash FROM custody_event ORDER BY seq",
        )?;
        let events: Vec<Link> = query.query_map([], read_link)?.collect::<Result<_, _>>()?;
        let intact = if events.is_empty() {
            // Um caso começa sempre com o evento da sua criação.
            Err(Break {
                seq: 1,
                kind: BreakKind::Missing,
            })
        } else {
            self.chain.verify(&events)
        };
        Ok((events, intact))
    }

    /// Muda o caso e regista o evento.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se o caso já não estiver como a mudança espera; ou se a escrita
    /// falhar.
    pub fn change(
        &mut self,
        change: &CaseFileChange<'_>,
        event: &CustodyEvent,
    ) -> Result<(), StorageError> {
        self.write(event, |transaction| {
            let changed = match change {
                CaseFileChange::Status { from, to } => transaction.execute(
                    "UPDATE case_info SET status = ?2 WHERE status = ?1",
                    [from, to],
                )?,
                CaseFileChange::AddMember(user_id) => transaction.execute(
                    "INSERT OR IGNORE INTO case_member (user_id, added_at) VALUES (?1, ?2)",
                    [user_id, event.occurred_at.as_str()],
                )?,
                CaseFileChange::RemoveMember(user_id) => {
                    transaction.execute("DELETE FROM case_member WHERE user_id = ?1", [user_id])?
                }
                CaseFileChange::RestoreMember(user_id) => transaction.query_row(
                    "SELECT COUNT(*) FROM case_member WHERE user_id = ?1",
                    [user_id],
                    |row| row.get::<_, bool>(0).map(usize::from),
                )?,
                CaseFileChange::Recover(members) => {
                    transaction.execute("DELETE FROM case_member", [])?;
                    for member in *members {
                        transaction.execute(
                            "INSERT OR IGNORE INTO case_member (user_id, added_at) VALUES (?1, ?2)",
                            [*member, event.occurred_at.as_str()],
                        )?;
                    }
                    1
                }
                CaseFileChange::ExportEnded => 1,
                CaseFileChange::Exported { through } => transaction.query_row(
                    "SELECT MAX(seq) = ?1 FROM custody_event",
                    [through],
                    |row| row.get::<_, bool>(0).map(usize::from),
                )?,
            };
            if changed == 1 {
                Ok(())
            } else {
                Err(StorageError::Conflict)
            }
        })
    }

    /// Única escrita que muda o caso: o estado muda na mesma transação que o seu evento.
    fn write(
        &mut self,
        event: &CustodyEvent,
        change: impl FnOnce(&Transaction<'_>) -> Result<(), StorageError>,
    ) -> Result<(), StorageError> {
        let chain = &self.chain;
        ledger::write(&mut self.connection, |transaction| {
            change(transaction)?;
            append(transaction, chain, event)
        })
    }
}

/// A pasta de cada caso e a sua cópia da chave para a recuperação, ou `None` se não se conseguir
/// ler. Uma pasta sem `case.db` não é de um caso.
///
/// # Errors
/// Se não for possível ver a pasta dos casos.
pub fn recovery_files(folder: &Path) -> Result<Vec<(String, Option<String>)>, StorageError> {
    let entries = match fs::read_dir(folder.join(CASES)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_error(error)),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(io_error)?;
        if let Ok(name) = entry.file_name().into_string()
            && entry.path().join(FILE).is_file()
        {
            found.push((name, read_recovery(&entry.path().join(RECOVERY_FILE)).ok()));
        }
    }
    Ok(found)
}

fn read_recovery(path: &Path) -> io::Result<String> {
    // Abrir um FIFO ficava à espera para sempre, e a pasta pode vir de fora.
    if !fs::metadata(path)?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut content = String::new();
    fs::File::open(path)?
        .take(MAX_RECOVERY_FILE)
        .read_to_string(&mut content)?;
    Ok(content)
}

fn home(folder: &Path, case_id: &str) -> PathBuf {
    folder.join(CASES).join(case_id)
}

fn io_error(error: io::Error) -> StorageError {
    if error.kind() == io::ErrorKind::StorageFull {
        StorageError::Full
    } else {
        StorageError::Failed(None)
    }
}

/// Sem isto, uma falha de energia podia apagar a pasta de um caso que a `app.db` já conhece.
/// O SQLite já o faz para a pasta onde escreve.
fn make_durable(folder: &Path, home: &Path) -> io::Result<()> {
    // Em Windows não se pode sincronizar uma pasta; o NTFS regista a criação no seu diário.
    if cfg!(unix) {
        for path in [home, &folder.join(CASES), folder] {
            fs::File::open(path)?.sync_all()?;
        }
    }
    Ok(())
}

fn append(
    transaction: &Transaction<'_>,
    chain: &Chain,
    event: &CustodyEvent,
) -> Result<(), StorageError> {
    let (seq, prev_hash) = ledger::next(transaction, "custody_event")?;
    let payload = json!({
        "id": event.id,
        "action": event.action,
        "actorId": event.actor_id,
        "actorName": event.actor_name,
        "occurredAt": event.occurred_at,
        "detail": event.detail,
    });
    let not_canonical = |_| StorageError::Failed(None);
    let event_hash = chain
        .hash(seq, &payload, &prev_hash)
        .map_err(not_canonical)?;
    transaction.execute(
        "INSERT INTO custody_event (seq, payload_jcs, prev_hash, event_hash)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            seq,
            canonical(&payload).map_err(not_canonical)?,
            prev_hash,
            event_hash
        ],
    )?;
    Ok(())
}

fn read_link(row: &Row<'_>) -> rusqlite::Result<Link> {
    Ok(Link {
        seq: row.get(0)?,
        payload: ledger::read_payload(row.get(1)?),
        prev_hash: row.get(2)?,
        event_hash: row.get(3)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) const KEY: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    pub(super) const CASE: &str = "0194f2c0-7a8a-7b00-a000-00000000000c";

    pub(super) fn event(id: &str) -> CustodyEvent {
        CustodyEvent {
            id: id.to_owned(),
            actor_id: "ana".to_owned(),
            actor_name: "Ana Sitoe".to_owned(),
            action: "CASE_CREATED",
            detail: json!({"b": 1, "a": "x"}),
            occurred_at: "2026-12-23T09:30:00Z".to_owned(),
        }
    }

    fn create(folder: &Path, event: &CustodyEvent, members: &[&str]) -> Result<(), StorageError> {
        let details =
            CaseDetails::parse("Referência marcada", "Título", "Interno", "12/2026").unwrap();
        let case = NewCaseFile {
            id: CASE,
            number: "FS-2026-0001",
            details: &details,
            members,
            recovery: "cópia",
        };
        CaseDb::create(folder, KEY, &case, event)
    }

    pub(super) fn database() -> (tempfile::TempDir, CaseDb) {
        let folder = tempfile::tempdir().unwrap();
        create(folder.path(), &event("1"), &["ana", "rui"]).unwrap();
        let db = CaseDb::open(folder.path(), CASE, KEY).unwrap();
        (folder, db)
    }

    #[test]
    fn a_new_case_has_its_members_and_its_first_event() {
        let (folder, db) = database();
        let info = db.info().unwrap();
        assert_eq!(info.number, "FS-2026-0001");
        assert_eq!(info.details.reference, "Referência marcada");
        assert_eq!(info.details.title, "Título");
        assert_eq!(info.details.classification, "Interno");
        assert_eq!(info.details.process_number.as_deref(), Some("12/2026"));
        assert_eq!(info.status, "OPEN");
        assert_eq!(info.created_at, "2026-12-23T09:30:00Z");
        assert_eq!(db.members().unwrap(), ["ana", "rui"]);

        let (events, intact) = db.custody().unwrap();
        assert_eq!(intact, Ok(()));
        assert_eq!(events.len(), 1);
        assert_eq!(
            events[0].payload,
            json!({
                "id": "1", "action": "CASE_CREATED", "actorId": "ana", "actorName": "Ana Sitoe",
                "occurredAt": "2026-12-23T09:30:00Z", "detail": {"a": "x", "b": 1},
            })
        );
        // O hash é o do caso: a mesma cadeia noutro caso não vale.
        assert!(Chain::custody("outro").verify(events).is_err());

        // Um caso nunca é escrito por cima de outro.
        drop(db);
        assert!(create(folder.path(), &event("2"), &["eva"]).is_err());
        let db = CaseDb::open(folder.path(), CASE, KEY).unwrap();
        assert_eq!(db.members().unwrap(), ["ana", "rui"]);
    }

    #[test]
    fn a_recovered_case_has_only_the_members_it_is_given() {
        let (folder, mut db) = database();
        let copies = recovery_files(folder.path()).unwrap();
        assert_eq!(copies, [(CASE.to_owned(), Some("cópia".to_owned()))]);
        let recover = CaseFileChange::Recover(&["eva", "rui", "rui"]);
        db.change(&recover, &event("2")).unwrap();
        let mut members = db.members().unwrap();
        members.sort();
        assert_eq!(members, ["eva", "rui"]);
        // Repete-se sem estragar nada, se a `app.db` não chegar a saber.
        db.change(&recover, &event("3")).unwrap();
        let (events, intact) = db.custody().unwrap();
        assert_eq!((events.len(), intact), (3, Ok(())));

        // Pastas estranhas não impedem de ver as outras.
        fs::create_dir(folder.path().join(CASES).join("vazia")).unwrap();
        fs::write(folder.path().join(CASES).join("solto"), "x").unwrap();
        assert_eq!(recovery_files(folder.path()).unwrap(), copies);
        assert_eq!(recovery_files(&folder.path().join("nada")), Ok(vec![]));

        // Uma cópia que falta ou que não é um ficheiro não esconde que o caso está cá.
        let copy = home(folder.path(), CASE).join(RECOVERY_FILE);
        fs::remove_file(&copy).unwrap();
        let unreadable = Ok(vec![(CASE.to_owned(), None)]);
        assert_eq!(recovery_files(folder.path()), unreadable);
        #[cfg(unix)]
        {
            let made = std::process::Command::new("mkfifo").arg(&copy).status();
            assert!(made.unwrap().success());
            assert_eq!(recovery_files(folder.path()), unreadable);
        }
    }

    #[test]
    fn a_case_that_fails_to_be_created_leaves_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let mut unusable = event("1");
        unusable.detail = json!(1.5);
        assert!(create(folder.path(), &unusable, &["ana"]).is_err());
        assert!(!home(folder.path(), CASE).exists());
        // Um membro repetido falha depois de já haver escritas.
        assert!(create(folder.path(), &event("1"), &["ana", "ana"]).is_err());
        assert!(!home(folder.path(), CASE).exists());
        create(folder.path(), &event("1"), &["ana"]).unwrap();
    }

    #[test]
    fn state_and_event_are_kept_together() {
        let (_folder, mut db) = database();
        let close = |transaction: &Transaction<'_>| {
            transaction.execute("UPDATE case_info SET status = 'CLOSED'", [])?;
            Ok(())
        };
        // O mesmo identificador de evento é recusado, e a mudança vai com ele.
        assert!(db.write(&event("1"), close).is_err());
        assert_eq!(db.info().unwrap().status, "OPEN");
        assert!(
            db.write(&event("2"), |_| Err(StorageError::Conflict))
                .is_err()
        );
        assert_eq!(db.custody().unwrap().0.len(), 1);
        db.write(&event("2"), close).unwrap();
        assert_eq!(db.info().unwrap().status, "CLOSED");
        assert_eq!(db.custody().unwrap().0.len(), 2);
    }

    #[test]
    fn a_change_that_no_longer_applies_leaves_no_event() {
        let (_folder, mut db) = database();
        let close = CaseFileChange::Status {
            from: "OPEN",
            to: "CLOSED",
        };
        db.change(&CaseFileChange::AddMember("eva"), &event("2"))
            .unwrap();
        db.change(&CaseFileChange::RemoveMember("rui"), &event("3"))
            .unwrap();
        db.change(&close, &event("4")).unwrap();
        for change in [
            CaseFileChange::AddMember("eva"),
            CaseFileChange::RemoveMember("rui"),
            CaseFileChange::RestoreMember("rui"),
            close,
        ] {
            let refused = db.change(&change, &event("5"));
            assert_eq!(refused, Err(StorageError::Conflict), "{change:?}");
        }
        assert_eq!(db.members().unwrap(), ["ana", "eva"]);
        assert_eq!(db.info().unwrap().status, "CLOSED");
        let (events, intact) = db.custody().unwrap();
        assert_eq!((events.len(), intact), (4, Ok(())));
    }

    #[test]
    fn only_the_case_key_opens_it_and_nothing_is_in_clear() {
        let (folder, db) = database();
        let wrong = KEY.replace('0', "f");
        let refused = CaseDb::open(folder.path(), CASE, &wrong).err();
        assert_eq!(refused, Some(StorageError::Unreadable));
        assert!(CaseDb::open(folder.path(), "outro", KEY).is_err());
        assert!(!home(folder.path(), "outro").exists());

        let check = || {
            for entry in fs::read_dir(home(folder.path(), CASE)).unwrap() {
                let bytes = fs::read(entry.unwrap().path()).unwrap();
                for text in ["marcada", "Ana Sitoe", "CASE_CREATED", "SQLite format"] {
                    let text = text.as_bytes();
                    assert!(!bytes.windows(text.len()).any(|window| window == text));
                }
            }
        };
        check();
        drop(db);
        check();
    }

    #[test]
    fn custody_can_only_be_appended() {
        let (_folder, db) = database();
        for change in [
            "UPDATE custody_event SET payload_jcs = replace(payload_jcs, 'Ana', 'Eva')",
            "DELETE FROM custody_event",
            "INSERT INTO custody_event (seq, payload_jcs, prev_hash, event_hash)
               SELECT 3, '{\"id\":\"2\"}', event_hash, 'x' FROM custody_event",
            "INSERT INTO custody_event (seq, payload_jcs, prev_hash, event_hash)
               VALUES (2, '{\"id\":\"2\"}', 'outro', 'x')",
            "INSERT OR REPLACE INTO custody_event (seq, payload_jcs, prev_hash, event_hash)
               SELECT 2, '{\"id\":\"1\"}', event_hash, 'x' FROM custody_event",
        ] {
            assert!(db.connection.execute_batch(change).is_err(), "{change}");
        }
        // Com o número e o anterior certos, entra: a prova está no hash, não nos triggers.
        db.connection
            .execute_batch(
                "INSERT INTO custody_event (seq, payload_jcs, prev_hash, event_hash)
                   SELECT 2, '{\"id\":\"2\"}', event_hash, 'x' FROM custody_event",
            )
            .unwrap();
        let broken = db.custody().unwrap().1.unwrap_err();
        assert_eq!((broken.seq, broken.kind), (2, BreakKind::Altered));
    }

    /// CUST-001, por quem consegue escrever na base e retirar os triggers.
    #[test]
    fn tampering_is_located() {
        let tamper = |change: &str| {
            let (_folder, mut db) = database();
            for id in ["2", "3"] {
                db.write(&event(id), |_| Ok(())).unwrap();
            }
            db.connection
                .execute_batch(
                    "DROP TRIGGER custody_event_no_update; DROP TRIGGER custody_event_no_delete;
                     DROP TRIGGER custody_event_chain;",
                )
                .unwrap();
            db.connection.execute_batch(change).unwrap();
            let (_, intact) = db.custody().unwrap();
            intact.map_err(|found| (found.seq, found.kind))
        };
        let altered = Err((2, BreakKind::Altered));
        assert_eq!(tamper(""), Ok(()));
        for change in [
            "payload_jcs = replace(payload_jcs, 'Ana', 'Eva')",
            "payload_jcs = replace(payload_jcs, ':', ': ')",
            "payload_jcs = json_remove(payload_jcs, '$.detail')",
            "prev_hash = event_hash",
            "event_hash = prev_hash",
        ] {
            let change = format!("UPDATE custody_event SET {change} WHERE seq = 2");
            assert_eq!(tamper(&change), altered, "{change}");
        }
        assert_eq!(
            tamper("DELETE FROM custody_event"),
            Err((1, BreakKind::Missing))
        );
        assert_eq!(
            tamper("DELETE FROM custody_event WHERE seq = 2"),
            Err((2, BreakKind::Missing))
        );
        assert_eq!(
            tamper(
                "INSERT INTO custody_event (seq, payload_jcs, prev_hash, event_hash)
                   SELECT 0, '{\"id\":\"x\"}', prev_hash, event_hash FROM custody_event
                     WHERE seq = 1"
            ),
            Err((0, BreakKind::Inserted))
        );
    }
}
