//! Cópias cifradas do WhatsApp, abertas com a chave que a pessoa deu.

use aes_gcm::{
    AesGcm, KeyInit as _,
    aead::{AeadInOut as _, consts::U16},
    aes::Aes256,
};
use app_services::{ArtifactKind, JobStatus, StartProcessingInput};
use hkdf::hmac::{Hmac, Mac as _};
use miniz_oxide::deflate::compress_to_vec_zlib;
use rusqlite::Connection;
use sha2::Sha256;

use super::*;

const ROOT: [u8; 32] = [0xc5; 32];
const KEY: [u8; 32] = [0x14; 32];
const SALT: [u8; 32] = [7; 32];
const IV: [u8; 16] = [0xf1; 16];

fn hmac(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).unwrap();
    mac.update(message);
    mac.finalize().into_bytes().into()
}

fn field(number: u8, content: &[u8]) -> Vec<u8> {
    let tag = [number << 3 | 2, u8::try_from(content.len()).unwrap()];
    [&tag, content].concat()
}

/// O ficheiro em que o Java guarda uma lista de bytes.
fn key_file(content: &[u8]) -> Vec<u8> {
    let start = b"\xac\xed\x00\x05ur\x00\x02[B\xac\xf3\x17\xf8\x06\x08T\xe0\x02\x00\x00xp";
    let size = u32::try_from(content.len()).unwrap().to_be_bytes();
    [&start[..], &size, content].concat()
}

/// Uma cópia destes bytes. Sem `md5`, como uma das que têm vários ficheiros.
fn copy(content: &[u8], crypt14: bool, md5: bool) -> Vec<u8> {
    let (cipher, key) = if crypt14 {
        let cipher = [
            field(1, &[0, 1]),
            field(2, &[2]),
            field(3, &SALT),
            field(4, &[5; 16]),
        ];
        (field(2, &[cipher.concat(), field(5, &IV)].concat()), KEY)
    } else {
        let key = hmac(&hmac(&[0; 32], &ROOT), b"backup encryption\x01");
        (field(3, &field(1, &IV)), key)
    };
    let body = [&[8, 1][..], &cipher, &field(4, b"2.23.4.79")].concat();
    let mut sealed = compress_to_vec_zlib(content, 1);
    let cipher = AesGcm::<Aes256, U16>::new(&key.into());
    let tag = cipher.encrypt_inout_detached(&IV.into(), &[], sealed.as_mut_slice().into());
    let mut copy = [&[u8::try_from(body.len()).unwrap(), 1][..], &body, &sealed].concat();
    copy.extend_from_slice(&tag.unwrap());
    // Não se confere: a etiqueta já o faz, e melhor.
    copy.extend_from_slice(if md5 { &[0xdd; 16] } else { &[] });
    copy
}

impl Lab {
    /// Abre a cópia com a chave escrita ou com o ficheiro dela. Devolve como acabou, e os textos.
    fn copy(&self, name: &str, key: Option<&str>, file: Option<&str>) -> (Option<String>, u64) {
        self.run(Command::StartProcessing(StartProcessingInput {
            case_id: self.case_id.clone(),
            object_id: self.sealed(name),
            password: key.map(|key| key.to_owned().into()),
            key_object_id: file.map(|file| self.sealed(file)),
        }))
        .unwrap();
        self.wait();
        let view = self.job(&self.jobs().remove(0).id);
        assert_eq!(
            view.job.status == JobStatus::Completed,
            view.job.stop_reason.is_none()
        );
        (view.job.stop_reason, view.artifacts.messages)
    }
}

/// Uma `msgstore.db` com `rows` mensagens, cada uma com `random` bytes ao acaso, em hexadecimal.
fn base(folder: &Path, rows: usize, random: usize) -> Vec<u8> {
    let path = folder.join("msgstore.db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(&format!(
        "CREATE TABLE jid (_id INTEGER PRIMARY KEY, raw_string TEXT);
         CREATE TABLE chat (_id INTEGER PRIMARY KEY, jid_row_id INTEGER, subject TEXT);
         CREATE TABLE message (_id INTEGER PRIMARY KEY, chat_row_id INTEGER, from_me INTEGER,
           timestamp INTEGER, message_type INTEGER, text_data TEXT);
         INSERT INTO jid VALUES (1, '841@s.whatsapp.net');
         INSERT INTO chat VALUES (1, 1, NULL);
         WITH RECURSIVE n(i) AS (VALUES (1) UNION ALL SELECT i + 1 FROM n WHERE i < {rows})
         INSERT INTO message SELECT i, 1, 0, 1700000000000 + i, 0, 'n.º ' || i || hex(randomblob({random}))
           FROM n;"
    ))
    .unwrap();
    drop(db);
    let database = fs::read(&path).unwrap();
    fs::remove_file(path).unwrap();
    database
}

/// ART-002: a base de dentro é a que se cifrou, e só com a chave.
#[test]
fn an_encrypted_copy_opens_only_with_its_key() {
    let lab = Lab::new();
    // A grande tem mais do que um segmento, com texto que não se comprime.
    let (database, small) = (base(&lab.folder, 1000, 1000), base(&lab.folder, 10, 1));
    let fifteen = copy(&database, false, true);
    assert!(fifteen.len() > 1 << 20, "{}", fifteen.len());
    let mut damaged = fifteen.clone();
    damaged[1 << 20] ^= 1;
    for (name, content) in [
        ("msgstore.db.crypt15", &fifteen),
        ("partes.db.crypt15", &copy(&small, false, false)),
        ("estragada.db.crypt15", &damaged),
        ("cortada.db.crypt15", &fifteen[..fifteen.len() / 2].to_vec()),
        ("falsa.db.crypt15", &database),
        ("vazia.db.crypt15", &Vec::new()),
        ("msgstore.db.crypt14", &copy(&small, true, true)),
        ("encrypted_backup.key", &key_file(&ROOT)),
        (
            "key",
            &key_file(&[&[0, 1, 2][..], &SALT, &[0; 64], &KEY].concat()),
        ),
    ] {
        lab.source(name, content);
    }
    lab.import_all();
    let import = &lab.evidence()[0];
    assert_eq!((import.copies.len(), import.key_files.len()), (7, 2));
    assert!(import.copies[0].path.contains("msgstore.db.crypt1"));

    let digits = "c5".repeat(32);
    let other = "c6".repeat(32);
    let opened = (None, 10);
    let stopped = |reason: &str| (Some(reason.to_owned()), 0);
    let fifteen = "msgstore.db.crypt15";
    let found = lab.copy(fifteen, Some(&digits), None);
    assert_eq!(found, (None, 1000));
    let job = lab.jobs().remove(0);
    let found = lab.artifacts(&job, ArtifactKind::Message, false);
    assert_eq!(found[999].number.as_deref(), Some("841@s.whatsapp.net"));
    assert!(found[999].text.as_ref().unwrap().starts_with("n.º 1"));
    let file = Some("encrypted_backup.key");
    assert_eq!(lab.copy("partes.db.crypt15", None, file), opened);
    assert_eq!(lab.copy("partes.db.crypt15", Some(&digits), None), opened);
    assert_eq!(lab.copy("msgstore.db.crypt14", None, Some("key")), opened);

    assert_eq!(lab.copy(fifteen, None, None), stopped("COPY_KEY_NEEDED"));
    for (name, key, file) in [
        (fifteen, Some(&*other), None),
        (fifteen, Some("não é uma chave"), None),
        (fifteen, None, Some("key")),
        ("msgstore.db.crypt14", Some(&*digits), None),
        ("estragada.db.crypt15", Some(&*digits), None),
        ("cortada.db.crypt15", Some(&*digits), None),
    ] {
        let found = lab.copy(name, key, file);
        assert_eq!(found, stopped("COPY_KEY_WRONG"), "{name}");
    }
    for name in ["falsa.db.crypt15", "vazia.db.crypt15"] {
        assert_eq!(lab.copy(name, Some(&digits), None), stopped("NOT_A_COPY"));
    }

    // Um ficheiro de chave não serve para mais nada.
    let refused = lab.run(Command::StartProcessing(StartProcessingInput {
        case_id: lab.case_id.clone(),
        object_id: lab.sealed("key"),
        password: None,
        key_object_id: Some(lab.sealed("key")),
    }));
    assert_eq!(refused, Err(CommandErrorCode::NotABackup));

    // Da base decifrada não fica nada no disco.
    let staging = lab.case_folder().join("staging");
    assert_eq!(fs::read_dir(staging).unwrap().count(), 0);
}
