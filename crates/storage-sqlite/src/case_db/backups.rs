//! Backups de iPhone abertos por uma análise do `Manifest.db`: os ficheiros e o nome de cada um.

use rusqlite::{OptionalExtension as _, params};

use super::{
    CaseDb,
    analyses::{BesideRecord, SourceObject, VISIBLE},
};
use crate::connection::StorageError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewBackupFile {
    pub row_id: i64,
    pub lost: bool,
    pub domain: String,
    pub path: String,
    /// O domínio e o caminho, como se procuram.
    pub folded: String,
    pub object_id: Option<String>,
    pub size_bytes: Option<u64>,
    pub modified_ms: Option<i64>,
    pub file_key: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackupRecord {
    pub encrypted: bool,
    pub files: u64,
    /// Os que já não estavam na lista.
    pub lost: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupFileRecord {
    pub id: i64,
    pub domain: String,
    pub path: String,
    pub object_id: Option<String>,
    pub size_bytes: Option<u64>,
    pub modified_ms: Option<i64>,
    pub origin: String,
}

/// Objetos, com o caminho de cada um.
type Sources = Vec<(String, String)>;

/// O que decifra um ficheiro de um backup cifrado: as chaves do backup e a do ficheiro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectCipher {
    pub keys: String,
    /// Em hexadecimal. Vazia se a lista não a tinha: não se abre, e nunca se dá por lido o que está cifrado.
    pub file_key: String,
}

/// Um ficheiro de um backup, visto a partir do seu objeto.
pub(super) struct BackupEntry {
    job: i64,
    domain: String,
    path: String,
    /// Já não estava na lista: o nome pode ter erros.
    pub lost: bool,
    /// A lista leu-se toda: um ficheiro que lá não está não veio no backup.
    pub whole: bool,
    pub cipher: Option<ObjectCipher>,
}

impl BackupEntry {
    pub fn name(&self) -> String {
        format!("{}/{}", self.domain, self.path)
    }
}

/// O nome que o objeto `e` tinha no telefone, se se abriu o backup a que pertence.
pub(super) const ORIGINAL: &str = "(
     SELECT f.domain || '/' || f.path FROM backup_file AS f
     WHERE f.object_id = e.id AND f.lost = 0 ORDER BY f.id DESC LIMIT 1)";

/// Se a lista do backup `b` se leu e se guardou toda. A nota `READ` é a última que se escreve.
const WHOLE: &str = "(
     EXISTS (SELECT 1 FROM artifact_note AS n WHERE n.job_number = b.job_number AND n.code = 'READ')
     AND NOT EXISTS (SELECT 1 FROM artifact_note AS n
                     WHERE n.job_number = b.job_number AND n.code = 'BACKUP_LIST_PARTIAL'))";

/// O ficheiro de backup que está num objeto. Conta mais uma lista que se leu toda do que a última.
pub(super) fn best_entry(select: &str, object_id: &str) -> String {
    format!(
        "SELECT {select} FROM backup_file AS f JOIN backup AS b ON b.job_number = f.job_number
         WHERE f.object_id = {object_id} ORDER BY lost, {WHOLE} DESC, f.id DESC LIMIT 1"
    )
}

impl CaseDb {
    /// Os objetos selados na mesma importação que este, com o caminho de cada um, pela ordem em que entraram: um
    /// iPhone pode enviar duas vezes o mesmo ficheiro, e é o último que conta.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn sealed_beside(&self, object_id: &str) -> Result<Vec<(String, String)>, StorageError> {
        let mut found = self.connection.prepare(
            "SELECT e.source_path, e.id FROM evidence_object AS e JOIN plan_item AS p ON p.id = e.plan_item_id
             WHERE e.session_id = (SELECT session_id FROM evidence_object WHERE id = ?1)
               AND e.state = 'SEALED' ORDER BY p.position",
        )?;
        let found = found.query_map([object_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// Os `Manifest.db` selados numa importação que têm ao lado o seu `Manifest.plist`. De cada
    /// pasta, o último.
    pub(super) fn backup_sources(
        &self,
        session_id: &str,
    ) -> Result<Vec<(String, String)>, StorageError> {
        let mut found = self.connection.prepare(
            "WITH sealed AS MATERIALIZED (
               SELECT e.id, source_path, MAX(p.position)
               FROM evidence_object AS e JOIN plan_item AS p ON p.id = e.plan_item_id
               WHERE session_id = ?1 AND state = 'SEALED'
                 AND (source_path GLOB '*[/\\]Manifest.db' OR source_path GLOB '*[/\\]Manifest.plist')
               GROUP BY source_path)
             SELECT id, source_path FROM sealed
             WHERE source_path GLOB '*.db'
               AND substr(source_path, 1, length(source_path) - 3) || '.plist' IN (SELECT source_path FROM sealed)
             ORDER BY source_path",
        )?;
        let found = found.query_map([session_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// As bases em cópias cifradas do WhatsApp seladas numa importação, com a atual primeiro, e os ficheiros com
    /// o nome e o tamanho de uma chave.
    pub(super) fn copy_sources(
        &self,
        session_id: &str,
    ) -> Result<(Sources, Sources), StorageError> {
        let mut found = self.connection.prepare(
            "WITH sealed AS (
               SELECT id, source_path, size_bytes, replace(lower(source_path), '\\', '/') AS path
               FROM evidence_object WHERE session_id = ?1 AND state = 'SEALED')
             SELECT id, source_path, path GLOB '*.crypt1[45]' AS copy FROM sealed
             WHERE path GLOB '*.db.crypt1[45]'
                OR size_bytes <= 1024 AND (path GLOB '*/key' OR path GLOB '*/encrypted_backup.key')
             ORDER BY path GLOB '*/msgstore.db.crypt1[45]' DESC, source_path",
        )?;
        let mut found = found.query([session_id])?;
        let (mut copies, mut keys) = (Vec::new(), Vec::new());
        while let Some(row) = found.next()? {
            let list = if row.get(2)? { &mut copies } else { &mut keys };
            list.push((row.get(0)?, row.get(1)?));
        }
        Ok((copies, keys))
    }

    /// O que um Android respondeu, selado numa importação, de que se leem mensagens, chamadas e contactos.
    pub(super) fn answer_sources(&self, session_id: &str) -> Result<Sources, StorageError> {
        let mut found = self.connection.prepare(
            "SELECT id, source_path FROM evidence_object
             WHERE session_id = ?1 AND state = 'SEALED' AND source_path IN
               ('content://com.android.contacts/data', 'content://sms', 'content://call_log/calls')
             ORDER BY source_path = 'content://call_log/calls', source_path = 'content://sms'",
        )?;
        let found = found.query_map([session_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// As respostas de telefones, desta importação ou de todas, de que ainda não se leu nada: os contactos
    /// primeiro, porque dão nome aos números. Uma análise que parou a meio conta se encontrou alguma coisa.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn unread_answers(&self, session_id: Option<&str>) -> Result<Vec<String>, StorageError> {
        let mut found = self.connection.prepare(
            "SELECT e.id FROM evidence_object AS e
             JOIN ingest_session AS s ON s.id = e.session_id AND s.voided_at IS NULL
             WHERE (?1 IS NULL OR e.session_id = ?1) AND e.state = 'SEALED' AND e.source_path IN
               ('content://com.android.contacts/data', 'content://sms', 'content://call_log/calls')
               AND NOT EXISTS (
                 SELECT 1 FROM job_input AS i JOIN processing_job AS j ON j.number = i.job_number
                 WHERE i.object_id = e.id AND i.role = 'DATABASE' AND (j.status = 'COMPLETED' OR (j.status = 'INCOMPLETE'
                   AND EXISTS (SELECT 1 FROM artifact AS a WHERE a.job_number = j.number))))
             ORDER BY e.source_path = 'content://call_log/calls', e.source_path = 'content://sms', e.id",
        )?;
        let found = found.query_map([session_id], |row| row.get(0))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// Regista que uma análise que ainda corre abriu um backup.
    ///
    /// # Errors
    /// Se a análise já não estiver a correr; ou se a escrita falhar.
    pub fn add_backup(
        &mut self,
        id: &str,
        manifest_id: &str,
        keys: Option<&str>,
    ) -> Result<(), StorageError> {
        super::imports::one(self.connection.execute(
            "INSERT INTO backup (job_number, manifest_id, keys)
             SELECT number, ?2, ?3 FROM processing_job WHERE id = ?1 AND status = 'RUNNING'",
            params![id, manifest_id, keys],
        )?)
    }

    /// Escreve ficheiros de um backup. Tudo ou nada em cada chamada.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] se a análise já não estiver a correr, ou se não abriu nenhum
    /// backup; ou se a escrita falhar.
    pub fn add_backup_files(
        &mut self,
        id: &str,
        files: &[NewBackupFile],
    ) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        let number: Option<i64> = transaction
            .query_row(
                "SELECT number FROM processing_job JOIN backup ON job_number = number
                 WHERE id = ?1 AND status = 'RUNNING'",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        let number = number.ok_or(StorageError::Conflict)?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO backup_file (job_number, row_id, lost, domain, path, folded,
                   object_id, size_bytes, modified_ms, file_key)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for new in files {
                insert.execute(params![
                    number,
                    new.row_id,
                    new.lost,
                    new.domain,
                    new.path,
                    new.folded,
                    new.object_id,
                    new.size_bytes,
                    new.modified_ms,
                    new.file_key,
                ])?;
            }
        }
        Ok(transaction.commit()?)
    }

    /// O backup que uma análise abriu. `None` se não abriu nenhum.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn backup(&self, id: &str) -> Result<Option<BackupRecord>, StorageError> {
        let found = self.connection.query_row(
            &format!(
                "SELECT keys IS NOT NULL,
                   (SELECT COUNT(*) FROM backup_file AS f
                    WHERE f.job_number = b.job_number AND lost = 0),
                   (SELECT COUNT(*) FROM backup_file AS f
                    WHERE f.job_number = b.job_number AND lost = 1)
                 FROM backup AS b WHERE job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1)"
            ),
            [id],
            |row| {
                Ok(BackupRecord {
                    encrypted: row.get(0)?,
                    files: row.get(1)?,
                    lost: row.get(2)?,
                })
            },
        );
        Ok(found.optional()?)
    }

    /// Ficheiros de um backup pelo nome, e quantos há ao todo. Com `search`, só os que o têm em `folded`. Os que já não estavam na lista vêm só se `lost`, e nunca com os outros.
    ///
    /// # Errors
    /// Se a leitura falhar.
    pub fn backup_files(
        &self,
        id: &str,
        search: &str,
        lost: bool,
        skip: u32,
        limit: u32,
    ) -> Result<(u64, Vec<BackupFileRecord>), StorageError> {
        let chosen = format!(
            "FROM backup_file AS f
             WHERE f.job_number = (SELECT j.number {VISIBLE} WHERE j.id = ?1) AND f.lost = ?2
               AND (?3 = '' OR instr(folded, ?3))"
        );
        let total = self.connection.query_row(
            &format!("SELECT COUNT(*) {chosen}"),
            params![id, lost, search],
            |row| row.get(0),
        )?;
        let mut found = self.connection.prepare(&format!(
            "SELECT id, domain, path, object_id, size_bytes, modified_ms,
                    (SELECT origin FROM parsed_row AS r WHERE r.id = f.row_id)
             {chosen} ORDER BY domain, path, id LIMIT ?5 OFFSET ?4"
        ))?;
        let found = found.query_map(params![id, lost, search, skip, limit], |row| {
            Ok(BackupFileRecord {
                id: row.get(0)?,
                domain: row.get(1)?,
                path: row.get(2)?,
                object_id: row.get(3)?,
                size_bytes: row.get(4)?,
                modified_ms: row.get(5)?,
                origin: row.get(6)?,
            })
        })?;
        Ok((total, found.collect::<Result<_, _>>()?))
    }

    /// O ficheiro de backup que está neste objeto.
    pub(super) fn backup_entry(
        &self,
        object_id: &str,
    ) -> Result<Option<BackupEntry>, StorageError> {
        let found = self.connection.query_row(
            &best_entry(
                &format!("f.job_number, domain, path, keys, hex(file_key), lost, {WHOLE}"),
                "?1",
            ),
            [object_id],
            |row| {
                Ok(BackupEntry {
                    job: row.get(0)?,
                    domain: row.get(1)?,
                    path: row.get(2)?,
                    cipher: cipher(row.get(3)?, row.get(4)?),
                    lost: row.get(5)?,
                    whole: row.get(6)?,
                })
            },
        );
        Ok(found.optional()?)
    }

    /// O companheiro de uma base de um backup: no disco, não ficam com nomes parecidos. `None` se a lista
    /// não o tem.
    pub(super) fn beside_in_backup(
        &self,
        entry: &BackupEntry,
        suffix: &str,
    ) -> Result<Option<BesideRecord>, StorageError> {
        let found = self.connection.query_row(
            "SELECT e.id, e.hash_value, e.size_bytes, e.state, f.size_bytes, keys, hex(file_key)
             FROM backup_file AS f JOIN backup AS b ON b.job_number = f.job_number
             LEFT JOIN evidence_object AS e ON e.id = f.object_id
             WHERE f.job_number = ?1 AND lost <= ?4 AND domain = ?2 AND path = ?3
             ORDER BY lost LIMIT 1",
            params![
                entry.job,
                entry.domain,
                format!("{}{suffix}", entry.path),
                entry.lost
            ],
            |row| {
                // O tamanho da lista só conta se não há outro: o do objeto é o que está cá.
                if row.get::<_, Option<String>>(3)?.as_deref() != Some("SEALED") {
                    return Ok(match row.get::<_, Option<u64>>(4)? {
                        Some(0) => BesideRecord::None,
                        _ => BesideRecord::Unavailable,
                    });
                }
                if row.get::<_, u64>(2)? == 0 {
                    return Ok(BesideRecord::None);
                }
                let cipher = cipher(row.get(5)?, row.get(6)?);
                // Sem a chave dele, ainda se pode ler a base.
                if cipher.as_ref().is_some_and(|c| c.file_key.is_empty()) {
                    return Ok(BesideRecord::Unavailable);
                }
                Ok(BesideRecord::Sealed(SourceObject {
                    object_id: row.get(0)?,
                    sha256: row.get(1)?,
                    size_bytes: row.get(2)?,
                    cipher,
                }))
            },
        );
        Ok(found.optional()?)
    }

    /// Se este objeto é um ficheiro de um backup, pelo sítio e pelo nome que tem no disco. O nome no
    /// telefone, e os companheiros, só se sabem depois de o abrir.
    pub(super) fn is_in_backup(&self, object_id: &str, path: &str) -> Result<bool, StorageError> {
        let Some(folder) = backup_folder(path) else {
            return Ok(false);
        };
        let found = self.connection.query_row(
            r"SELECT EXISTS (
               SELECT 1 FROM evidence_object
               WHERE session_id = (SELECT session_id FROM evidence_object WHERE id = ?1)
                 AND source_path IN (?2 || '/Manifest.db', ?2 || '\Manifest.db'))",
            [object_id, folder],
            |row| row.get(0),
        );
        Ok(found?)
    }
}

/// A pasta de um backup, se o caminho é o de um dos ficheiros dele: `<pasta>/ab/ab…`, com 40 algarismos.
pub(super) fn backup_folder(path: &str) -> Option<&str> {
    let mut parts = path.rsplitn(3, ['/', '\\']);
    let (name, start, folder) = (parts.next()?, parts.next()?, parts.next()?);
    let hashed = name.len() == 40 && name.bytes().all(|byte| byte.is_ascii_hexdigit());
    (hashed && start.len() == 2 && name.starts_with(start)).then_some(folder)
}

/// `None` se o backup não está cifrado.
fn cipher(keys: Option<String>, file_key: String) -> Option<ObjectCipher> {
    keys.map(|keys| ObjectCipher { keys, file_key })
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            ArtifactMedia, ArtifactNote, Batch, ImportChange, MediaFile,
            analyses::tests::{COMPLETED, batch, end, started},
            imports::tests::{STARTED, evidence, import},
            tests::{database, event},
        },
        *,
    };

    /// Uma importação com um objeto selado, `o1`, `o2`…, em cada um destes caminhos.
    fn imported<const N: usize>(paths: [&str; N]) -> (tempfile::TempDir, CaseDb) {
        let (folder, mut db) = database();
        let ids = ["i1", "i2", "i3", "i4"];
        let items = ids.into_iter().zip(paths).map(|(id, path)| {
            let descriptor = serde_json::json!({"path": path, "sizeBytes": 5});
            (id.to_owned(), descriptor.to_string())
        });
        let items: Vec<_> = items.collect();
        db.change_import(&import(&items), &event("2")).unwrap();
        db.change_import(&STARTED, &event("3")).unwrap();
        for (item, at) in ids.into_iter().zip(["4", "5", "5b", "5c"]).take(N) {
            let sealed = ImportChange::Sealed(evidence(item, true));
            db.change_import(&sealed, &event(at)).unwrap();
        }
        (folder, db)
    }

    fn file(path: &str, lost: bool, object_id: Option<&str>) -> NewBackupFile {
        NewBackupFile {
            row_id: 1,
            lost,
            domain: "HomeDomain".to_owned(),
            path: path.to_owned(),
            folded: format!("homedomain/{}", path.to_lowercase()),
            object_id: object_id.map(str::to_owned),
            size_bytes: Some(5),
            modified_ms: None,
            file_key: Some(vec![0xab, 1]),
        }
    }

    /// Um backup aberto pela análise `j1`, que ainda corre.
    fn opened(keys: Option<&str>, files: &[NewBackupFile]) -> (tempfile::TempDir, CaseDb) {
        let (folder, mut db) = imported(["/b/Manifest.db", "/b/ab/ab01"]);
        started(&mut db, "j1", "6").unwrap();
        db.add_parsed("j1", &batch()).unwrap();
        db.add_backup("j1", "o2", keys).unwrap();
        db.add_backup_files("j1", files).unwrap();
        db.add_artifacts("j1", &[], &[note("READ")]).unwrap();
        (folder, db)
    }

    fn note(code: &str) -> ArtifactNote {
        ArtifactNote {
            code: code.to_owned(),
            subject: String::new(),
            count: 1,
        }
    }

    /// Um iPhone pode enviar um ficheiro outra vez: os dois são evidência, e conta o último.
    #[test]
    fn the_last_copy_of_a_file_of_a_backup_is_the_one_used() {
        let [list, keys] = ["/b/Manifest.db", "/b/Manifest.plist"];
        let (_folder, db) = imported([list, keys, keys, list]);
        let last = ("o4".to_owned(), list.to_owned());
        assert_eq!(db.backup_sources("s").unwrap(), [last]);
        let source = db.analysis_source("o4").unwrap().unwrap();
        assert_eq!(source.manifest.unwrap().object_id, "o3");
        let beside = db.sealed_beside("o1").unwrap();
        let ids: Vec<_> = beside.iter().map(|(_, id)| &**id).collect();
        assert_eq!(ids, ["o1", "o2", "o3", "o4"]);
    }

    #[test]
    fn a_backup_needs_both_its_lists_in_the_same_folder() {
        for (paths, found) in [
            (["/b.db/Manifest.db", "/b.db/Manifest.plist"], true),
            ([r"C:\b\Manifest.db", r"C:\b\Manifest.plist"], true),
            (["/b/Manifest.db", "/c/Manifest.plist"], false),
            (["/b/OutroManifest.db", "/b/OutroManifest.plist"], false),
        ] {
            let (_folder, db) = imported(paths);
            let expected: &[_] = &[("o1".to_owned(), paths[0].to_owned())];
            let sources = db.backup_sources("s").unwrap();
            assert_eq!(sources, if found { expected } else { &[] }, "{paths:?}");
        }
    }

    /// Só o que se pode mesmo analisar: nem o que está em quarentena, nem o de uma importação anulada.
    #[test]
    fn the_answers_of_a_phone_that_can_be_read_come_with_the_contacts_first() {
        let [contacts, sms, calls] = [
            "content://com.android.contacts/data",
            "content://sms",
            "content://call_log/calls",
        ];
        let (_folder, mut db) = imported([calls, "content://mms", sms, contacts]);
        let expected = [("o4", contacts), ("o3", sms), ("o1", calls)];
        let expected = expected.map(|(id, path)| (id.to_owned(), path.to_owned()));
        assert_eq!(db.imports(9).unwrap()[0].answers, expected);
        let end = ImportChange::Finished {
            session_id: "s",
            status: "COMPLETED",
        };
        db.change_import(&end, &event("6")).unwrap();
        let void = ImportChange::Voided {
            session_id: "s",
            reason: "x",
        };
        db.change_import(&void, &event("7")).unwrap();
        assert_eq!(db.imports(9).unwrap()[0].answers, []);

        let (_folder, mut db) = database();
        let items = [("i1", contacts), ("i2", sms)].map(|(id, path)| {
            let descriptor = serde_json::json!({"path": path, "sizeBytes": 5});
            (id.to_owned(), descriptor.to_string())
        });
        db.change_import(&import(&items), &event("2")).unwrap();
        db.change_import(&STARTED, &event("3")).unwrap();
        for (item, sealed, at) in [("i1", false, "4"), ("i2", true, "5")] {
            let change = ImportChange::Sealed(evidence(item, sealed));
            db.change_import(&change, &event(at)).unwrap();
        }
        let left = ("o2".to_owned(), sms.to_owned());
        assert_eq!(db.imports(9).unwrap()[0].answers, [left]);
    }

    #[test]
    fn copies_and_their_keys_are_known_by_name() {
        for (path, copy, key) in [
            ("/w/msgstore.db.crypt15", true, false),
            ("/w/WA.DB.CRYPT14", true, false),
            ("/w/msgstore.db.crypt12", false, false),
            ("/w/backup_settings.json.crypt15", false, false),
            (r"C:\w\files\key", false, true),
            ("/w/encrypted_backup.key", false, true),
            ("/w/monkey", false, false),
        ] {
            let (_folder, db) = imported(["/w/nota.txt", path]);
            let found = db.copy_sources("s").unwrap();
            assert_eq!(
                (found.0.len(), found.1.len()),
                (copy.into(), key.into()),
                "{path}"
            );
        }
        let (_folder, db) = imported(["/w/msgstore-1.db.crypt14", "/w/msgstore.db.crypt14"]);
        assert_eq!(db.copy_sources("s").unwrap().0[0].0, "o2");
    }

    #[test]
    fn files_are_found_by_name_and_the_lost_ones_stay_apart() {
        let files = [
            file("Library/SMS/sms.db", false, Some("o2")),
            file("Library/Notes/a%b.txt", false, None),
            file("Library/SMS/antigo.db", true, None),
        ];
        let (_folder, db) = opened(None, &files);
        let paths = |search: &str, lost, skip, limit| {
            let (total, found) = db.backup_files("j1", search, lost, skip, limit).unwrap();
            (total, found.into_iter().map(|f| f.path).collect::<Vec<_>>())
        };
        let (notes, sms) = (files[1].path.clone(), files[0].path.clone());
        assert_eq!(
            paths("", false, 0, 9),
            (2, vec![notes.clone(), sms.clone()])
        );
        assert_eq!(paths("", false, 1, 9), (2, vec![sms.clone()]));
        assert_eq!(paths("homedomain/library/sms", false, 0, 9), (1, vec![sms]));
        // `%` é um carácter como os outros.
        assert_eq!(paths("%", false, 0, 9), (1, vec![notes]));
        assert_eq!(paths("", true, 0, 9), (1, vec![files[2].path.clone()]));
        let record = db.backup("j1").unwrap().unwrap();
        assert_eq!((record.encrypted, record.files, record.lost), (false, 2, 1));
    }

    #[test]
    fn a_message_finds_its_file_by_the_name_it_had_in_the_phone() {
        let media = |path: &str| ArtifactMedia {
            kind: "IMAGE".to_owned(),
            path: Some(path.to_owned()),
            name: None,
            caption: None,
            mime: None,
            size: None,
            sha256: Some("outro".to_owned()),
            recovered: false,
        };
        let found = |db: &CaseDb, path: &str| {
            let found = db.media_files("j1", &[&media("x"), &media(path)], None);
            let found = found.unwrap();
            assert_eq!(found[0], MediaFile::Missing);
            found[1].clone()
        };
        let present = |path: &str, confirmed| MediaFile::Found {
            object_id: "o2".to_owned(),
            path: path.to_owned(),
            confirmed,
        };
        let name = "HomeDomain/Message/Media/a/b.jpg";
        for (keys, confirmed) in [(None, Some(false)), (Some("chaves"), None)] {
            let file = file("Message/Media/a/b.jpg", false, Some("o2"));
            let (_folder, db) = opened(keys, &[file]);
            // Do que está cifrado não se pode comparar o SHA-256.
            assert_eq!(found(&db, "Media/a/b.jpg"), present(name, confirmed));
            assert_eq!(
                found(&db, "/Message/Media/a/b.jpg"),
                present(name, confirmed)
            );
            assert_eq!(found(&db, "edia/a/b.jpg"), MediaFile::Missing);
            assert_eq!(found(&db, "Media/z/b.jpg"), MediaFile::Missing);
        }
        // Um nome que já não estava na lista pode ter erros.
        let lost = file("Message/Media/a/b.jpg", true, Some("o2"));
        let (_folder, db) = opened(None, &[lost]);
        assert_eq!(found(&db, "Media/a/b.jpg"), MediaFile::Missing);

        let path = r"C:\w\Media\b.jpg";
        let (_folder, mut db) = imported(["/w/msgstore.db", path]);
        started(&mut db, "j1", "6").unwrap();
        assert_eq!(found(&db, "Media/b.jpg"), present(path, Some(false)));
        // Fora das importações que se escolheram, é como se não estivesse.
        let only = |session: &str| {
            let only = [session.to_owned()];
            let found = db.media_files("j1", &[&media("Media/b.jpg")], Some(&only));
            found.unwrap().remove(0)
        };
        assert_eq!(only("outra"), MediaFile::Missing);
        let read = "SELECT session_id FROM evidence_object WHERE id = 'o2'";
        let own: String = db.connection.query_row(read, [], |row| row.get(0)).unwrap();
        assert_eq!(only(&own), present(path, Some(false)));
    }

    #[test]
    fn a_database_finds_its_wal_by_the_original_name() {
        let base = file("sms.db", false, Some("o1"));
        let wal = |new: NewBackupFile| {
            let (_folder, db) = opened(Some("chaves"), &[base.clone(), new]);
            db.analysis_source("o1").unwrap().unwrap()
        };
        let found = wal(file("sms.db-wal", false, Some("o2")));
        let cipher = ObjectCipher {
            keys: "chaves".to_owned(),
            file_key: "AB01".to_owned(),
        };
        assert_eq!(found.object.cipher.as_ref(), Some(&cipher));
        let BesideRecord::Sealed(companion) = &found.wal else {
            panic!("{:?}", found.wal);
        };
        assert_eq!(
            (&*companion.object_id, companion.cipher.as_ref()),
            ("o2", Some(&cipher))
        );

        let missing = wal(file("sms.db-wal", false, None)).wal;
        assert_eq!(missing, BesideRecord::Unavailable);
        for other in [
            file("outra.db-wal", false, Some("o2")),
            file("sms.db-wal", true, Some("o2")),
            NewBackupFile {
                size_bytes: Some(0),
                ..file("sms.db-wal", false, None)
            },
        ] {
            assert_eq!(wal(other).wal, BesideRecord::None);
        }
        // O que está selado conta mais do que o tamanho que a lista diz.
        let stale = NewBackupFile {
            size_bytes: Some(0),
            ..file("sms.db-wal", false, Some("o2"))
        };
        assert!(matches!(wal(stale).wal, BesideRecord::Sealed(_)));
        // Sem a chave do WAL lê-se a base, e diz-se que falta.
        let locked = NewBackupFile {
            file_key: None,
            ..file("sms.db-wal", false, Some("o2"))
        };
        assert_eq!(wal(locked).wal, BesideRecord::Unavailable);
    }

    #[test]
    fn a_list_that_was_not_read_whole_never_says_there_was_no_wal() {
        let wal_of = |db: &CaseDb| db.analysis_source("o1").unwrap().unwrap().wal;
        let base = file("sms.db", false, Some("o1"));
        let (_folder, mut db) = opened(None, std::slice::from_ref(&base));
        let rest = Batch::default();
        db.change_analysis(&end("j1", &rest, COMPLETED), &event("7"))
            .unwrap();
        assert_eq!(wal_of(&db), BesideRecord::None);
        // Aberto outra vez, e interrompido: conta a primeira lista.
        started(&mut db, "j2", "8").unwrap();
        db.add_parsed("j2", &batch()).unwrap();
        db.add_backup("j2", "o2", None).unwrap();
        db.add_backup_files("j2", std::slice::from_ref(&base))
            .unwrap();
        assert_eq!(wal_of(&db), BesideRecord::None);

        // Só há uma lista a que falta uma parte.
        let (_folder, mut db) = opened(None, &[base]);
        db.add_artifacts("j1", &[], &[note("BACKUP_LIST_PARTIAL")])
            .unwrap();
        assert_eq!(wal_of(&db), BesideRecord::Unavailable);
    }

    #[test]
    fn a_file_whose_backup_was_not_opened_may_have_a_wal() {
        let name = "ab".repeat(20);
        for (path, wal) in [
            (format!("/b/ab/{name}"), BesideRecord::Unavailable),
            (format!("/b/cd/{name}"), BesideRecord::None),
            ("/b/ab/notas.db".to_owned(), BesideRecord::None),
            (format!("/c/ab/{name}"), BesideRecord::None),
        ] {
            let (_folder, db) = imported([&path, "/b/Manifest.db"]);
            let source = db.analysis_source("o1").unwrap().unwrap();
            assert_eq!(source.wal, wal, "{path}");
        }
        let (_folder, db) = imported([&format!(r"C:\b\ab\{name}"), r"C:\b\Manifest.db"]);
        let source = db.analysis_source("o1").unwrap().unwrap();
        assert_eq!(source.wal, BesideRecord::Unavailable);
    }

    #[test]
    fn a_lost_file_opens_with_its_key_and_an_encrypted_one_is_never_read_as_it_is() {
        let lost = file("sms.db", true, Some("o1"));
        let (_folder, db) = opened(Some("chaves"), &[lost]);
        let source = db.analysis_source("o1").unwrap().unwrap();
        assert!(source.original_recovered);
        assert_eq!(source.object.cipher.unwrap().file_key, "AB01");
        assert_eq!(source.wal, BesideRecord::Unavailable);

        let keyless = NewBackupFile {
            file_key: None,
            ..file("sms.db", false, Some("o1"))
        };
        let (_folder, db) = opened(Some("chaves"), &[keyless]);
        let source = db.analysis_source("o1").unwrap().unwrap();
        assert_eq!(source.object.cipher.unwrap().file_key, "");
    }

    #[test]
    fn an_opened_backup_does_not_change() {
        let (_folder, mut db) = opened(None, &[file("a", false, None)]);
        assert!(
            db.add_backup("j1", "o2", None).is_err(),
            "só um por análise"
        );
        let rest = Batch::default();
        db.change_analysis(&end("j1", &rest, COMPLETED), &event("7"))
            .unwrap();
        assert!(
            db.add_backup_files("j1", &[file("b", false, None)])
                .is_err()
        );
        for change in [
            "UPDATE backup SET keys = 'x'",
            "DELETE FROM backup",
            "INSERT OR REPLACE INTO backup VALUES (1, 'o2', 'x')",
            "UPDATE backup_file SET path = 'x'",
            "DELETE FROM backup_file",
            "INSERT OR REPLACE INTO backup_file SELECT * FROM backup_file",
        ] {
            assert!(db.connection.execute(change, []).is_err(), "{change}");
        }
    }
}
