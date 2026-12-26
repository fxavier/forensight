//! Os ficheiros de um backup de iPhone, tirados do `Manifest.db` que uma análise acabou de ler.
//!
//! No disco, cada ficheiro tem por nome 40 algarismos. Só esta lista diz de que aplicação é e como se
//! chamava no telefone.

use std::collections::{HashMap, HashSet};

use icu_normalizer::DecomposingNormalizer;
use parser_sqlite::wire::{Layout, Owned};
use parser_structured_text::binary::{Binary, Node};
use protocol::OpenedBackup;
use sha1::{Digest as _, Sha1};
use storage_sqlite::{ArtifactNote, BackupFileRecord, CaseDb, NewBackupFile};

use super::{
    Core, Work,
    analyses::nothing_live_missed,
    artifacts::{content, each_batch},
    cases::change_error,
};
use crate::command::{
    BackupFileView, BackupFilesInput, BackupFilesView, BackupView, CommandError, CommandErrorCode,
};

/// Ficheiros de cada vez no ecrã.
const PAGE: u32 = 50;
/// O que o iPhone põe na coluna `flags` de uma pasta e de uma ligação: não têm conteúdo no backup, e ficam
/// só nas linhas da tabela.
const WITHOUT_CONTENT: [i64; 2] = [2, 4];

/// O que se sabe de um backup a abrir.
pub(super) struct Opening {
    /// O `Manifest.db`, que diz de que importação e de que pasta se trata.
    pub database_id: String,
    pub path: String,
    pub manifest_id: String,
    /// `None` até o broker o abrir.
    pub opened: Option<OpenedBackup>,
}

/// Onde está cada coluna da tabela `Files`.
struct Columns {
    id: usize,
    domain: usize,
    path: usize,
    flags: Option<usize>,
    file: Option<usize>,
}

impl Columns {
    fn of(layout: &Layout) -> Option<Self> {
        let names = layout.columns.as_ref().filter(|_| layout.name == "Files")?;
        let at = |name: &str| names.iter().position(|column| column == name);
        Some(Self {
            id: at("fileID")?,
            domain: at("domain")?,
            path: at("relativePath")?,
            flags: at("flags"),
            file: at("file"),
        })
    }
}

/// Guarda os ficheiros do backup, cada um com o objeto que o tem. Devolve o que ficou por dizer.
/// `ended` diz que a lista se leu até ao fim.
pub(super) fn derive(
    file: &mut CaseDb,
    id: &str,
    layouts: &[Layout],
    opening: &Opening,
    ended: bool,
) -> Result<Vec<ArtifactNote>, CommandError> {
    let note = |code: &str, count| ArtifactNote {
        code: code.to_owned(),
        subject: String::new(),
        count,
    };
    let Some(opened) = &opening.opened else {
        return Ok(vec![note("BACKUP_NOT_OPENED", 1)]);
    };
    file.add_backup(id, &opening.manifest_id, opened.keys.as_deref())
        .map_err(change_error)?;
    let objects = objects(file, opening)?;
    let tables: Vec<_> = layouts
        .iter()
        .enumerate()
        .filter_map(|(position, layout)| Some((position, Columns::of(layout)?)))
        .collect();
    let (mut missing, mut unreadable, mut mismatched) = (0, 0, 0);
    let mut seen = HashSet::new();
    // Os vivos primeiro: uma linha antiga de um ficheiro que ainda está na lista não diz nada de novo.
    for lost in [false, true] {
        for (table, columns) in &tables {
            each_batch(file, id, *table, lost, |file, rows| {
                let mut found = Vec::new();
                for row in rows {
                    let values = content(&row)?;
                    let number = |at: usize| match values.get(at) {
                        Some(Owned::Int(number)) => Some(*number),
                        _ => None,
                    };
                    let flags = columns.flags.and_then(number);
                    if flags.is_some_and(|flags| WITHOUT_CONTENT.contains(&flags)) {
                        continue;
                    }
                    let text = |at: usize| match values.get(at) {
                        Some(Owned::Text(text)) => String::from_utf8_lossy(text).into_owned(),
                        _ => String::new(),
                    };
                    let name = text(columns.id);
                    let (domain, path) = (text(columns.domain), text(columns.path));
                    if lost && (name.is_empty() || seen.contains(&name)) {
                        continue;
                    }
                    let blob = columns.file.and_then(|at| match values.get(at) {
                        Some(Owned::Blob(blob)) => Some(&**blob),
                        _ => None,
                    });
                    let details = blob.and_then(Details::read);
                    let object_id = objects.get(&name).cloned();
                    let unread = details.is_none();
                    let details = details.unwrap_or_default();
                    // Um vazio pode não estar no disco, e não tem chave.
                    let has_content = details.size != Some(0);
                    if !lost {
                        let no_key = opened.keys.is_some() && details.key.is_none();
                        missing += u64::from(object_id.is_none() && has_content);
                        unreadable += u64::from(unread || no_key && has_content);
                        mismatched += u64::from(name != name_on_disk(&domain, &path));
                    }
                    found.push(NewBackupFile {
                        row_id: row.id,
                        lost,
                        folded: fold(&format!("{domain}/{path}")),
                        domain,
                        path,
                        object_id,
                        size_bytes: details.size,
                        modified_ms: details.modified_ms,
                        file_key: details.key,
                    });
                    seen.insert(name);
                }
                file.add_backup_files(id, &found).map_err(change_error)
            })?;
        }
    }
    let whole = ended && nothing_live_missed(file, id)?;
    let notes = [
        note("BACKUP_LIST_PARTIAL", u64::from(!whole)),
        note("BACKUP_NAMES_MISMATCH", mismatched),
        note("BACKUP_LIST_UNKNOWN", u64::from(tables.is_empty())),
        note("BACKUP_FILES_MISSING", missing),
        note("BACKUP_DETAILS_UNREADABLE", unreadable),
    ];
    Ok(notes.into_iter().filter(|note| note.count > 0).collect())
}

/// O nome que o iPhone dá no disco a um ficheiro.
fn name_on_disk(domain: &str, path: &str) -> String {
    use std::fmt::Write as _;
    let mut name = String::with_capacity(40);
    for byte in Sha1::digest(format!("{domain}-{path}")) {
        let _ = write!(name, "{byte:02x}");
    }
    name
}

/// O texto como se procura: sem maiúsculas nem acentos, que o iPhone pode escrever de duas maneiras.
pub(super) fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let split = DecomposingNormalizer::new_nfd();
    let split = split.normalize_iter(text.chars());
    let marks = '\u{300}'..='\u{36f}';
    split
        .filter(|letter| !marks.contains(letter))
        .flat_map(char::to_lowercase)
        .collect()
}

/// O objeto de cada ficheiro do backup, pelo nome no disco. Está em `<pasta>/<2 primeiros>/<nome>`.
fn objects(file: &CaseDb, opening: &Opening) -> Result<HashMap<String, String>, CommandError> {
    let folder = opening.path.strip_suffix("Manifest.db");
    let folder = folder.ok_or(CommandErrorCode::InternalError)?;
    let sealed = file.sealed_beside(&opening.database_id);
    let sealed = sealed.map_err(change_error)?;
    let found = sealed.into_iter().filter_map(|(path, object_id)| {
        let (start, name) = path.strip_prefix(folder)?.split_once(['/', '\\'])?;
        (start.len() == 2 && name.starts_with(start)).then(|| (name.to_owned(), object_id))
    });
    Ok(found.collect())
}

/// O que o iPhone guarda de cada ficheiro, num `NSKeyedArchiver`.
#[derive(Debug, Default, PartialEq)]
struct Details {
    size: Option<u64>,
    modified_ms: Option<i64>,
    /// Só num backup cifrado: a classe e a chave cifrada com ela.
    key: Option<Vec<u8>>,
}

impl Details {
    /// Lê três valores, cada um com um número fixo de passos: um arquivo hostil não o prende.
    fn read(archive: &[u8]) -> Option<Self> {
        let list = Binary::open(archive)?;
        let archive = list.get(list.top())?;
        let Node::Array(objects) = list.value(archive, "$objects")? else {
            return None;
        };
        let follow = |node| match node {
            Node::Uid(number) => list.get(objects.get(usize::try_from(number).ok()?)?),
            other => Some(other),
        };
        let root = follow(list.value(list.value(archive, "$top")?, "root")?)?;
        let number = |key| match list.value(root, key).and_then(follow) {
            Some(Node::Int(number)) => i64::try_from(number).ok(),
            _ => None,
        };
        if !matches!(root, Node::Dict { .. }) {
            return None;
        }
        let key = match list.value(root, "EncryptionKey").and_then(follow) {
            Some(Node::Data(key)) => Some(key),
            Some(data) => match list.value(data, "NS.data").and_then(follow) {
                Some(Node::Data(key)) => Some(key),
                _ => None,
            },
            None => None,
        };
        Some(Self {
            size: number("Size").and_then(|size| u64::try_from(size).ok()),
            // Até ao ano 9999: uma data impossível é como não haver data.
            modified_ms: number("LastModified")
                .filter(|seconds| (0..253_402_300_800).contains(seconds))
                .map(|seconds| seconds * 1000),
            key: key.filter(|key| key.len() <= 256).map(<[u8]>::to_vec),
        })
    }
}

/// O backup que uma análise abriu, se abriu algum.
pub(super) fn summary(file: &CaseDb, id: &str) -> Result<Option<BackupView>, CommandError> {
    let found = file.backup(id).map_err(change_error)?;
    Ok(found.map(|backup| BackupView {
        encrypted: backup.encrypted,
        files: backup.files,
        lost_files: backup.lost,
    }))
}

impl Core {
    /// Uma página dos ficheiros de um backup: os que estão na lista, ou os que já lá não estavam.
    pub(super) fn backup_files(
        &self,
        work: &mut Work,
        input: &BackupFilesInput,
    ) -> Result<BackupFilesView, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let BackupFilesInput {
            job_id,
            search,
            lost,
            skip,
            ..
        } = input;
        let found = case
            .file
            .backup_files(job_id, &fold(search.trim()), *lost, *skip, PAGE);
        let (total, files) = found.map_err(change_error)?;
        Ok(BackupFilesView {
            total,
            files: files.into_iter().map(view).collect(),
        })
    }
}

fn view(record: BackupFileRecord) -> BackupFileView {
    BackupFileView {
        id: record.id,
        domain: record.domain,
        path: record.path,
        object_id: record.object_id,
        size_bytes: record.size_bytes,
        modified_ms: record.modified_ms,
        origin: record.origin,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O mais pequeno arquivo com a forma dos do iPhone. Cada objeto é um byte de marca e o resto.
    fn archive(objects: &[&[u8]], top: u8) -> Vec<u8> {
        let mut data = b"bplist00".to_vec();
        let mut offsets = Vec::new();
        for object in objects {
            offsets.push(u8::try_from(data.len()).unwrap());
            data.extend_from_slice(object);
        }
        let table = data.len() as u64;
        data.extend(&offsets);
        data.extend([0, 0, 0, 0, 0, 0, 1, 1]);
        data.extend((offsets.len() as u64).to_be_bytes());
        data.extend(u64::from(top).to_be_bytes());
        data.extend(table.to_be_bytes());
        data
    }

    #[test]
    fn names_are_those_of_the_phone_and_are_found_without_accents() {
        // O nome do `sms.db` é igual em todos os backups.
        let sms = name_on_disk("HomeDomain", "Library/SMS/sms.db");
        assert_eq!(sms, "3d0d7e5fb2ce288813306e4d4636395e047a3d28");
        for text in ["Áudio/AÇÃO.m4a", "A\u{301}udio/ac\u{327}a\u{303}o.m4a"] {
            assert_eq!(fold(text), "audio/acao.m4a");
        }
    }

    #[test]
    fn details_come_from_the_archive_and_a_loop_ends() {
        let file: &[&[u8]] = &[
            &[0xd2, 1, 2, 3, 5],             // 0: {$objects: 3, $top: 5}
            b"\x58$objects",                 // 1
            b"\x54$top",                     // 2
            &[0xa2, 4, 7],                   // 3: [4, 7]
            b"\x55$null",                    // 4
            &[0xd1, 6, 8],                   // 5: {root: 8}
            b"\x54root",                     // 6
            &[0xd3, 9, 10, 11, 12, 13, 14],  // 7: o ficheiro
            &[0x80, 1],                      // 8: UID 1
            b"\x54Size",                     // 9
            b"\x5cLastModified",             // 10
            b"\x5dEncryptionKey",            // 11
            &[0x11, 0x01, 0x00],             // 12: 256
            &[0x12, 0x65, 0xe0, 0x7b, 0xf0], // 13
            &[0x43, 7, 8, 9],                // 14
        ];
        let expected = Details {
            size: Some(256),
            modified_ms: Some(1_709_210_608_000),
            key: Some(vec![7, 8, 9]),
        };
        let bytes = archive(file, 0);
        assert_eq!(Details::read(&bytes), Some(expected));
        for size in 0..bytes.len() {
            let _ = Details::read(&bytes[..size]);
        }
        // `root` aponta para si próprio.
        let mut looped = file.to_vec();
        looped[5] = &[0xd1, 6, 5];
        assert_eq!(
            Details::read(&archive(&looped, 0)),
            Some(Details::default())
        );
        looped[5] = &[0xd1, 6, 4];
        assert_eq!(Details::read(&archive(&looped, 0)), None);
    }
}
