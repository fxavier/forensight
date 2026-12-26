//! Backups de iPhone, cifrados e não, com o broker e os workers verdadeiros (IOS-001).

use std::time::SystemTime;

use aes::{
    Aes256, Block,
    cipher::{BlockCipherEncrypt as _, KeyInit as _},
};
use aes_kw::KwAes256;
use app_services::{
    BackupFileView, BackupFilesInput, BesideState, JobStatus, ParsedView, StartProcessingInput,
};
use pbkdf2::pbkdf2_hmac;
use plist::{Dictionary, Uid, Value};
use rusqlite::{Connection, params};
use sha1::{Digest as _, Sha1};
use sha2::Sha256;

use super::*;

pub(super) const PASSWORD: &str = "palavra-passe do iPhone";
const CLASS: u8 = 3;
const CLASS_KEY: [u8; 32] = [0x33; 32];
const DATABASE_KEY: [u8; 32] = [0x44; 32];
const AT: i64 = 1_709_210_096;
pub(super) const SMS: &str = "Library/SMS/sms.db";

fn dictionary<const N: usize>(entries: [(&str, Value); N]) -> Value {
    let entries = entries.into_iter();
    let entries: Dictionary = entries
        .map(|(key, value)| (key.to_owned(), value))
        .collect();
    Value::Dictionary(entries)
}

fn wrap(key: &[u8; 32], content: &[u8; 32]) -> Vec<u8> {
    let mut wrapped = [0; 40];
    KwAes256::new(key.into())
        .wrap_key(content, &mut wrapped)
        .unwrap();
    wrapped.to_vec()
}

/// A classe e a chave cifrada com ela, como o iPhone as escreve.
fn with_class(key: &[u8; 32]) -> Vec<u8> {
    [&[CLASS, 0, 0, 0][..], &wrap(&CLASS_KEY, key)].concat()
}

/// AES-256-CBC, com enchimento.
fn encrypt(key: &[u8; 32], content: &[u8]) -> Vec<u8> {
    let count = 16 - content.len() % 16;
    let mut data = [content, &vec![count as u8; count]].concat();
    let cipher = Aes256::new(key.into());
    let mut before = [0; 16];
    for block in data.as_chunks_mut::<16>().0 {
        let mut mixed = Block::from(std::array::from_fn(|i| block[i] ^ before[i]));
        cipher.encrypt_block(&mut mixed);
        *block = mixed.into();
        before = *block;
    }
    data
}

fn keybag() -> Vec<u8> {
    let (mut first, mut key) = ([0; 32], [0; 32]);
    pbkdf2_hmac::<Sha256>(PASSWORD.as_bytes(), &[1; 20], 1000, &mut first);
    pbkdf2_hmac::<Sha1>(&first, &[2; 20], 10, &mut key);
    let number = |number: u32| number.to_be_bytes().to_vec();
    let fields: [(&[u8; 4], Vec<u8>); 15] = [
        (b"VERS", number(5)),
        (b"TYPE", number(1)),
        (b"UUID", vec![1; 16]),
        (b"HMCK", vec![2; 40]),
        (b"WRAP", number(1)),
        (b"SALT", vec![2; 20]),
        (b"ITER", number(10)),
        (b"DPWT", number(0)),
        (b"DPIC", number(1000)),
        (b"DPSL", vec![1; 20]),
        (b"UUID", vec![3; 16]),
        (b"CLAS", number(CLASS.into())),
        (b"WRAP", number(2)),
        (b"KTYP", number(0)),
        (b"WPKY", wrap(&key, &CLASS_KEY)),
    ];
    let fields = fields.iter();
    fields
        .flat_map(|(tag, value)| [&tag[..], &(value.len() as u32).to_be_bytes(), value].concat())
        .collect()
}

/// Um backup a fazer numa pasta.
pub(super) struct Backup {
    folder: PathBuf,
    encrypted: bool,
    list: Connection,
    files: u8,
}

impl Backup {
    pub(super) fn new(folder: PathBuf, encrypted: bool) -> Self {
        fs::create_dir(&folder).unwrap();
        let list = Connection::open(folder.join("aberto.db")).unwrap();
        list.execute_batch(
            "PRAGMA secure_delete = off;
             CREATE TABLE Files (fileID TEXT PRIMARY KEY, domain TEXT, relativePath TEXT,
               flags INTEGER, file BLOB);
             CREATE TABLE Properties (key TEXT PRIMARY KEY, value BLOB);",
        )
        .unwrap();
        Self {
            folder,
            encrypted,
            list,
            files: 0,
        }
    }

    /// Junta um ficheiro à lista, e à pasta se houver `content`. Devolve o nome no disco.
    pub(super) fn add(
        &mut self,
        domain: &str,
        path: &str,
        flags: i64,
        content: Option<&[u8]>,
    ) -> String {
        self.files += 1;
        let key = [self.files; 32];
        let name = Sha1::digest(format!("{domain}-{path}"));
        let name: String = name.iter().map(|byte| format!("{byte:02x}")).collect();
        let size = content.map_or(5, <[u8]>::len);
        let mut file = vec![
            ("Size", Value::Integer((size as u64).into())),
            ("LastModified", Value::Integer(AT.into())),
            ("RelativePath", Value::Uid(Uid::new(2))),
            ("ProtectionClass", Value::Integer(CLASS.into())),
        ];
        let mut objects = vec![
            Value::String("$null".to_owned()),
            Value::Boolean(false),
            Value::String(path.to_owned()),
        ];
        if self.encrypted {
            file.push(("EncryptionKey", Value::Uid(Uid::new(3))));
            objects.push(dictionary([("NS.data", Value::Data(with_class(&key)))]));
        }
        let file = file.into_iter();
        objects[1] = Value::Dictionary(file.map(|(key, value)| (key.to_owned(), value)).collect());
        let archive = dictionary([
            ("$archiver", Value::String("NSKeyedArchiver".to_owned())),
            ("$objects", Value::Array(objects)),
            ("$top", dictionary([("root", Value::Uid(Uid::new(1)))])),
            ("$version", Value::Integer(100_000.into())),
        ]);
        let mut blob = Vec::new();
        archive.to_writer_binary(&mut blob).unwrap();
        self.list
            .execute(
                "INSERT INTO Files VALUES (?1, ?2, ?3, ?4, ?5)",
                params![name, domain, path, flags, blob],
            )
            .unwrap();
        if let Some(content) = content {
            let folder = self.folder.join(&name[..2]);
            fs::create_dir_all(&folder).unwrap();
            let content = if self.encrypted {
                encrypt(&key, content)
            } else {
                content.to_vec()
            };
            fs::write(folder.join(&name), content).unwrap();
        }
        name
    }

    pub(super) fn finish(self) {
        self.list.close().unwrap();
        let open = self.folder.join("aberto.db");
        let mut list = fs::read(&open).unwrap();
        fs::remove_file(open).unwrap();
        let mut manifest = vec![
            ("Version", Value::String("10.0".to_owned())),
            ("Date", Value::Date(SystemTime::UNIX_EPOCH.into())),
            ("IsEncrypted", Value::Boolean(self.encrypted)),
        ];
        if self.encrypted {
            list = encrypt(&DATABASE_KEY, &list);
            manifest.push(("BackupKeyBag", Value::Data(keybag())));
            manifest.push(("ManifestKey", Value::Data(with_class(&DATABASE_KEY))));
        }
        fs::write(self.folder.join("Manifest.db"), list).unwrap();
        let manifest = manifest.into_iter();
        let manifest = manifest.map(|(key, value)| (key.to_owned(), value));
        Value::Dictionary(manifest.collect())
            .to_file_binary(self.folder.join("Manifest.plist"))
            .unwrap();
    }
}

impl Lab {
    fn open_backup(&self, name: &str, password: Option<&str>) -> Result<(), CommandErrorCode> {
        self.run(Command::StartProcessing(StartProcessingInput {
            case_id: self.case_id.clone(),
            object_id: self.backup(name),
            password: password.map(|password| password.to_owned().into()),
            key_object_id: None,
        }))
    }

    /// O objeto do `Manifest.db` do backup nesta pasta.
    fn backup(&self, folder: &str) -> String {
        let imports = self.evidence();
        let mut backups = imports.iter().flat_map(|import| &import.backups);
        let path = Path::new(folder).join("Manifest.db");
        let found = backups.find(|backup| Path::new(&backup.path).ends_with(&path));
        found.unwrap().object_id.clone()
    }

    pub(super) fn opened(&self, name: &str, password: Option<&str>) -> ParsedView {
        self.open_backup(name, password).unwrap();
        self.last()
    }

    fn last(&self) -> ParsedView {
        self.wait();
        self.job(&self.jobs().remove(0).id)
    }

    pub(super) fn files(&self, view: &ParsedView, search: &str, lost: bool) -> Vec<BackupFileView> {
        let mut all: Vec<BackupFileView> = Vec::new();
        loop {
            let input = BackupFilesInput {
                case_id: self.case_id.clone(),
                job_id: view.job.id.clone(),
                search: search.to_owned(),
                lost,
                skip: u32::try_from(all.len()).unwrap(),
            };
            let page = match self.app.dispatch(Command::ListBackupFiles(input)) {
                Ok(Reply::BackupFiles(found)) => found,
                other => panic!("unexpected {other:?}"),
            };
            if page.files.is_empty() {
                assert_eq!(page.total, all.len() as u64);
                return all;
            }
            all.extend(page.files);
        }
    }

    pub(super) fn analyse_file(&self, file: &BackupFileView) -> ParsedView {
        self.run(Command::StartProcessing(StartProcessingInput {
            case_id: self.case_id.clone(),
            object_id: file.object_id.clone().unwrap(),
            password: None,
            key_object_id: None,
        }))
        .unwrap();
        self.last()
    }
}

/// Uma base com mais do que um segmento, e a última linha só no WAL.
fn notes(folder: &Path) -> (Vec<u8>, Vec<u8>) {
    let path = folder.join("notas.db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode = wal; PRAGMA wal_autocheckpoint = 0;
         CREATE TABLE nota (id INTEGER PRIMARY KEY, texto TEXT);
         WITH RECURSIVE n(i) AS (VALUES (1) UNION ALL SELECT i + 1 FROM n WHERE i < 3000)
         INSERT INTO nota SELECT i, 'nota número ' || i || printf('%0*d', 900, i) FROM n;
         PRAGMA wal_checkpoint(TRUNCATE);
         INSERT INTO nota VALUES (3001, 'só no WAL');",
    )
    .unwrap();
    let wal = folder.join("notas.db-wal");
    let read = (fs::read(&path).unwrap(), fs::read(&wal).unwrap());
    drop(db);
    fs::remove_file(path).unwrap();
    read
}

#[test]
fn the_files_of_a_backup_have_their_names_and_are_the_originals() {
    let lab = Lab::new();
    let origin = lab.folder.join("origem");
    let (database, wal) = notes(&lab.folder);
    assert!(database.len() > 2 << 20);
    for encrypted in [false, true] {
        let folder = origin.join(if encrypted { "cifrado" } else { "aberto" });
        let mut backup = Backup::new(folder, encrypted);
        backup.add("HomeDomain", "Library", 2, None);
        backup.add("HomeDomain", SMS, 1, Some(&database));
        backup.add("HomeDomain", &format!("{SMS}-wal"), 1, Some(&wal));
        let mut list = Vec::new();
        dictionary([("Conta", Value::String("ana@exemplo.mz".to_owned()))])
            .to_writer_xml(&mut list)
            .unwrap();
        backup.add(
            "AppDomain-mz.exemplo",
            "Library/Conta.plist",
            1,
            Some(&list),
        );
        backup.add("CameraRollDomain", "Media/DCIM/IMG_0001.HEIC", 1, None);
        // Antes dos outros: apagar a última faria o SQLite reescrever a página.
        let gone = backup.add("HomeDomain", "Library/Apagado.txt", 1, None);
        for i in 0..60 {
            backup.add("MediaDomain", &format!("Media/{i:02}.txt"), 1, Some(b"a"));
        }
        // Uma ligação não tem conteúdo, e não falta.
        backup.add("HomeDomain", "Library/Ligacao", 4, None);
        let deleted = "DELETE FROM Files WHERE fileID = ?1";
        backup.list.execute(deleted, [gone]).unwrap();
        backup.finish();
    }
    // Sem um `Manifest.plist` que se perceba, a lista continua a ser uma base que se lê.
    let mut damaged = Backup::new(origin.join("estragado"), false);
    damaged.add("HomeDomain", SMS, 1, Some(b"a"));
    let damaged_list = damaged.folder.join("Manifest.plist");
    damaged.finish();
    fs::write(damaged_list, "bplist00 estragado").unwrap();
    lab.import_all();

    let view = lab.opened("estragado", None);
    assert_eq!(view.job.status, JobStatus::Completed);
    assert_eq!((view.backup, view.tables.len()), (None, 2));
    let notes = view.artifact_notes.iter();
    let codes: Vec<_> = notes.map(|note| &*note.code).collect();
    assert_eq!(codes, ["BACKUP_NOT_OPENED"]);

    // Sem a palavra-passe, ou com outra, não se abre; e diz-se porquê.
    for (password, reason) in [
        (None, "PASSWORD_NEEDED"),
        (Some("Palavra-passe do iPhone"), "PASSWORD_WRONG"),
    ] {
        let view = lab.opened("cifrado", password);
        assert_eq!(view.job.status, JobStatus::Incomplete);
        assert_eq!(view.job.stop_reason.as_deref(), Some(reason));
        assert_eq!(view.backup, None);
    }

    for encrypted in [false, true] {
        let (name, password) = if encrypted {
            ("cifrado", Some(PASSWORD))
        } else {
            ("aberto", None)
        };
        let view = lab.opened(name, password);
        assert_eq!(view.job.status, JobStatus::Completed, "{view:?}");
        let backup = view.backup.unwrap();
        assert_eq!((backup.encrypted, backup.files), (encrypted, 64));
        let codes: Vec<_> = view
            .artifact_notes
            .iter()
            .map(|note| (&*note.code, note.count))
            .collect();
        assert_eq!(codes, [("BACKUP_FILES_MISSING", 1)]);

        let all = lab.files(&view, "", false);
        assert_eq!(all.len(), 64);
        let missing: Vec<_> = all.iter().filter(|file| file.object_id.is_none()).collect();
        assert_eq!(missing[0].path, "Media/DCIM/IMG_0001.HEIC");
        let found = lab.files(&view, " homedomain/library/sms ", false);
        let names: Vec<_> = found.iter().map(|file| &*file.path).collect();
        assert_eq!(names, [SMS, "Library/SMS/sms.db-wal"]);
        assert_eq!(found[0].size_bytes, Some(database.len() as u64));
        assert_eq!(found[0].modified_ms, Some(AT * 1000));
        // Um que já não estava na lista vem à parte.
        let lost = lab.files(&view, "", true);
        assert!(lost.iter().any(|file| file.path == "Library/Apagado.txt"));
        assert!(lost.iter().all(|file| file.origin == "RECOVERED"));
        assert!(
            lost.iter()
                .all(|file| all.iter().all(|live| live.path != file.path))
        );

        // Conteúdo igual ao original, do princípio ao fim, e com o WAL.
        let read = lab.analyse_file(&found[0]);
        assert_eq!(read.job.status, JobStatus::Completed);
        assert_eq!(read.job.wal, BesideState::Included);
        assert_eq!(
            read.job.original.as_deref(),
            Some("HomeDomain/Library/SMS/sms.db")
        );
        assert!(!read.job.gaps, "{:?}", read.warnings);
        let rows = lab.rows(&read.job, Some(0), false);
        assert_eq!(rows.len(), 3_001);
        for (row, i) in rows.iter().zip(1..=3_000) {
            let (expected, shown) = (format!("nota número {i}{i:0900}"), &row.values[1]);
            assert_eq!(shown.size as usize, expected.len());
            assert!(shown.cut && expected.starts_with(&shown.text));
        }
        assert_eq!(rows[3_000].values[1].text, "só no WAL");

        let list = lab.files(&view, "Conta.plist", false).remove(0);
        let read = lab.analyse_file(&list);
        assert_eq!((&*read.job.parser, read.job.gaps), ("plist", false));
        let rows = lab.rows(&read.job, Some(0), false);
        let values: Vec<_> = rows[1].values.iter().map(|value| &*value.text).collect();
        assert_eq!(values, ["Conta", "string", "ana@exemplo.mz"]);
    }

    // Na lista da evidência também aparece o nome que tinha no telefone.
    let imports = lab.evidence();
    let mut items = imports.iter().flat_map(|import| &import.items);
    assert!(items.any(|item| item.original.is_some()));
    // A palavra-passe não fica na custódia.
    let custody = format!("{:?}", lab.custody());
    assert!(!custody.contains(PASSWORD));
    // Só um `Manifest.db` a pode receber.
    let refused = lab.run(Command::StartProcessing(StartProcessingInput {
        case_id: lab.case_id.clone(),
        object_id: lab.sealed("Manifest.plist"),
        password: Some(PASSWORD.to_owned().into()),
        key_object_id: None,
    }));
    assert_eq!(refused, Err(CommandErrorCode::NotABackup));
}

/// As imagens de um backup cifrado leem-se decifradas, até ao fim verdadeiro de cada uma: um WebP lê-se todo.
#[test]
fn the_images_of_an_encrypted_backup_are_read_together() {
    let lab = Lab::new();
    let mut backup = Backup::new(lab.folder.join("origem").join("cifrado"), true);
    let photos: [(&str, &[u8]); 4] = [
        ("Media/DCIM/a.JPG", images::JPEG),
        ("Media/DCIM/b.webp", images::WEBP),
        ("Media/DCIM/c.HEIC", images::HEIC),
        ("Media/DCIM/d.jpg", images::JPEG),
    ];
    for (name, content) in photos {
        backup.add("CameraRollDomain", name, 1, Some(content));
    }
    backup.finish();
    lab.import_all();
    assert_eq!(lab.evidence()[0].unread_images, 0);
    lab.opened("cifrado", Some(PASSWORD));
    // Só com a lista aberta se sabe que são imagens.
    assert_eq!(lab.evidence()[0].unread_images, 4);
    let view = lab.images_read();
    assert_eq!(view.job.status, JobStatus::Completed, "{view:?}");
    assert!(view.warnings.is_empty(), "{:?}", view.warnings);
    let counts = view.images.unwrap();
    assert_eq!((counts.total, counts.placed, counts.damaged), (4, 4, 0));
    let images = lab.images(&view.job);
    let names: Vec<_> = images.iter().flat_map(|image| &image.original).collect();
    assert!(
        names
            .iter()
            .all(|name| name.starts_with("CameraRollDomain/Media/DCIM/"))
    );
    assert_eq!((names.len(), lab.evidence()[0].unread_images), (4, 0));
    // Vêem-se também as de um backup cifrado, e um ficheiro dele chega à janela já decifrado.
    for image in &images {
        let content = lab.played(&image.object_id).unwrap();
        assert!([images::JPEG, images::WEBP, images::HEIC].contains(&&*content));
        let heic = image.format.as_deref() == Some("HEIF");
        let seen = lab.preview(image.object_id.clone()).unwrap();
        assert_eq!(
            seen.image.is_none(),
            heic,
            "{:?} {:?}",
            image.format,
            seen.failure
        );
    }
}

/// Medição, e não verificação: `FORENSIGHT_LARGE_FILE` é a pasta de um backup grande sem cifra. Basta ter
/// os dois manifestos.
#[test]
#[ignore = "precisa de um backup grande e demora"]
fn measure_a_large_backup() {
    let lab = Lab::new();
    let path = PathBuf::from(std::env::var_os("FORENSIGHT_LARGE_FILE").unwrap());
    let started = Instant::now();
    lab.start(&lab.plan(&path)).unwrap();
    lab.wait();
    println!("importado em {:?}", started.elapsed());
    lab.enter("rui", &phrase("rui"));
    let started = Instant::now();
    lab.open_backup(path.file_name().unwrap().to_str().unwrap(), None)
        .unwrap();
    while lab.importing() {
        thread::sleep(Duration::from_millis(200));
    }
    println!("aberto em {:?}", started.elapsed());
    lab.enter("rui", &phrase("rui"));
    let view = lab.last();
    println!("{:?} {:?}", view.backup, view.artifact_notes);
    for search in ["", "sms.db", "jpg"] {
        for skip in [0, 100_000] {
            let input = BackupFilesInput {
                case_id: lab.case_id.clone(),
                job_id: view.job.id.clone(),
                search: search.to_owned(),
                lost: false,
                skip,
            };
            let started = Instant::now();
            assert!(lab.app.dispatch(Command::ListBackupFiles(input)).is_ok());
            println!("«{search}» a partir de {skip} em {:?}", started.elapsed());
        }
    }
}
