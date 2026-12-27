//! O provider contra um iPhone falso, com a sessão cifrada verdadeira.

#![forbid(unsafe_code)]

use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use protocol::{BACKUP_INFO, BackupPiece, DeviceFailure, PasswordChange, ReasonCode};
use provider_ios::{Found, Iphone, PairingKey, Patience, Stopped};
use test_iphone::{FakeIphone, UDID};

const SMS: &str = "3d/3d0d7e5fb2ce288813306e4d4636395e047a3d28";
/// O primeiro a chegar.
const SMALL: &str = "00/0000000000000000000000000000000000000000";
const PHOTO: &str = "ab/ab00000000000000000000000000000000000000";

fn key(seed: u8) -> PairingKey {
    PairingKey::from_seed([seed; 32]).unwrap()
}

fn phone() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (name, content) in [
        (SMALL, vec![4; 5]),
        (SMS, vec![1; 700_000]),
        (PHOTO, vec![2; 5]),
        ("ab/ab11111111111111111111111111111111111111", Vec::new()),
        ("Manifest.db", vec![3; 1000]),
        ("Manifest.plist", b"manifest".to_vec()),
    ] {
        let path = folder.path().join("files").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    folder
}

fn connect(folder: &Path, key: &PairingKey) -> Result<Iphone, DeviceFailure> {
    let phone = FakeIphone::from_folder(folder).unwrap().unwrap();
    let patience = Patience {
        answer: Duration::from_secs(20),
        person: Duration::from_millis(300),
        pause: Duration::from_millis(5),
    };
    let found = Found {
        udid: UDID.into(),
        provider: Arc::new(phone),
    };
    Iphone::connect(found, key, patience, &mut || true)
}

/// O que chegou, com `false` nos que não vieram inteiros, e como acabou.
type Received = (BTreeMap<String, (Vec<u8>, bool)>, Option<ReasonCode>);

fn backup(phone: &Iphone) -> Received {
    let mut files = BTreeMap::new();
    let mut open: Option<(String, Vec<u8>)> = None;
    let failure = phone.backup(1 << 40, &mut |piece| {
        match BackupPiece::decode(&piece.encode()).unwrap() {
            BackupPiece::Waiting | BackupPiece::Progress(_) => {}
            BackupPiece::File(path) => {
                assert!(open.is_none());
                open = Some((path.to_owned(), Vec::new()));
            }
            BackupPiece::Content(part) => open.as_mut().unwrap().1.extend_from_slice(part),
            BackupPiece::End(whole) => {
                let (path, content) = open.take().unwrap();
                assert!(files.insert(path, (content, whole)).is_none());
            }
        }
        true
    });
    (files, failure.unwrap())
}

#[test]
fn a_whole_backup_arrives_with_its_final_names() {
    let folder = phone();
    fs::write(folder.path().join("ask"), "4").unwrap();
    let phone = connect(folder.path(), &key(1)).unwrap();
    let info = phone.info();
    assert_eq!(
        (&*info.manufacturer, &*info.model, &*info.serial),
        ("Apple", "iPhone12,1", "F2LX1234")
    );
    assert_eq!(info.clock_ms, Some(1_700_000_000_500));
    let iphone = info.iphone.as_ref().unwrap();
    assert_eq!((&*iphone.ios_version, &*iphone.udid), ("17.5.1", UDID));
    assert_eq!(iphone.encrypts_backup, Some(false));
    assert_eq!(iphone.used_bytes, Some(20_000_000_000));

    let (files, failure) = backup(&phone);
    assert_eq!(failure, None);
    let names: Vec<_> = files.keys().map(String::as_str).collect();
    let empty = "ab/ab11111111111111111111111111111111111111";
    // Pela ordem do `BTreeMap`: as maiúsculas antes das minúsculas.
    let expected = [
        SMALL,
        SMS,
        BACKUP_INFO,
        "Manifest.db",
        "Manifest.plist",
        "Status.plist",
        PHOTO,
        empty,
    ];
    assert_eq!(names, expected);
    assert!(files.values().all(|(_, whole)| *whole));
    assert_eq!(files[SMS].0, vec![1; 700_000]);
    assert_eq!(files["Manifest.plist"].0, b"manifest");
    let info: plist::Dictionary = plist::from_bytes(&files[BACKUP_INFO].0).unwrap();
    let text = |name: &str| info.get(name).and_then(plist::Value::as_string);
    assert_eq!(text("Phone Number"), Some("+258 84 123 4567"));
    assert_eq!(text("Target Identifier"), Some(UDID));

    // Já confia: não volta a perguntar, nem a outro processo com a mesma chave.
    fs::write(folder.path().join("deny"), "").unwrap();
    fs::write(folder.path().join("encrypted"), "").unwrap();
    let again = connect(folder.path(), &key(1)).unwrap();
    let iphone = again.info().iphone.as_ref().unwrap();
    assert_eq!(iphone.encrypts_backup, Some(true));
    assert_eq!(
        connect(folder.path(), &key(2)).err(),
        Some(DeviceFailure::NotAuthorised)
    );
}

#[test]
fn nobody_answering_or_giving_up_ends_the_wait() {
    let folder = phone();
    fs::write(folder.path().join("ask"), "100000").unwrap();
    assert_eq!(
        connect(folder.path(), &key(1)).err(),
        Some(DeviceFailure::NotAuthorised)
    );
    let phone = FakeIphone::from_folder(folder.path()).unwrap().unwrap();
    let found = Found {
        udid: UDID.into(),
        provider: Arc::new(phone),
    };
    let patience = Patience {
        pause: Duration::from_secs(60),
        ..Patience::default()
    };
    let gone = Iphone::connect(found, &key(1), patience, &mut || false);
    assert_eq!(gone.err(), Some(DeviceFailure::Lost));
}

/// ACQ-003: nada do que corre mal parece um backup completo.
#[test]
fn a_backup_that_does_not_end_well_says_so() {
    let without_info = |files: &Received| !files.0.contains_key(BACKUP_INFO);
    for (file, text, expected) in [
        ("end", "105", ReasonCode::StorageFull),
        ("end", "208", ReasonCode::DeviceLocked),
        ("end", "-1", ReasonCode::DeviceStopped),
        ("unfinished", "", ReasonCode::DeviceStopped),
    ] {
        let folder = phone();
        fs::write(folder.path().join(file), text).unwrap();
        let received = backup(&connect(folder.path(), &key(1)).unwrap());
        assert_eq!(received.1, Some(expected), "{file} {text}");
        assert!(without_info(&received), "{file} {text}");
        // O que veio serve na mesma.
        assert_eq!(received.0[SMS], (vec![1; 700_000], true));
    }
    // Um ficheiro que o telefone não conseguiu enviar inteiro.
    let folder = phone();
    fs::write(folder.path().join("cut"), SMS).unwrap();
    let received = backup(&connect(folder.path(), &key(1)).unwrap());
    assert_eq!(received.1, None);
    assert_eq!(received.0[SMS], (vec![1; 350_000], false));
    assert!(received.0[PHOTO].1);
}

/// ACQ-003: sem o que diz que ficheiros há e como se abrem, não há backup; e o que faltar fica dito.
#[test]
fn a_backup_without_its_lists_is_not_whole() {
    let missing = Some(ReasonCode::BackupListMissing);
    for name in ["Manifest.db", "Manifest.plist"] {
        let folder = phone();
        fs::write(folder.path().join("unchecked"), "").unwrap();
        fs::write(folder.path().join("cut"), name).unwrap();
        let received = backup(&connect(folder.path(), &key(1)).unwrap());
        assert_eq!(received.1, missing, "{name} cut");
        assert!(!received.0[name].1, "{name}");
        assert!(!received.0.contains_key(BACKUP_INFO));

        fs::remove_file(folder.path().join("cut")).unwrap();
        fs::remove_file(folder.path().join("files").join(name)).unwrap();
        let received = backup(&connect(folder.path(), &key(1)).unwrap());
        assert_eq!(received.1, missing, "{name} never sent");
        assert!(!received.0.contains_key(BACKUP_INFO));
    }
    // Um que não faz falta para abrir o resto.
    let folder = phone();
    fs::write(folder.path().join("files/Other.plist"), "other").unwrap();
    fs::write(folder.path().join("unchecked"), "").unwrap();
    fs::write(folder.path().join("cut"), "Other.plist").unwrap();
    let received = backup(&connect(folder.path(), &key(1)).unwrap());
    assert_eq!(received.1, None);
    assert_eq!(received.0["Other.plist"], (Vec::new(), false));
}

/// Um telefone que responde sempre depressa também se pode cancelar.
#[test]
fn a_phone_that_never_stops_asking_can_be_stopped() {
    let folder = phone();
    fs::write(folder.path().join("chatty"), "20").unwrap();
    let phone = connect(folder.path(), &key(1)).unwrap();
    let started = Instant::now();
    let stopped = phone.backup(1 << 40, &mut |_| started.elapsed() < Duration::from_secs(1));
    assert_eq!(stopped, Err(Stopped));
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_cable_pulled_anywhere_is_a_failure_and_never_hangs() {
    let folder = phone();
    connect(folder.path(), &key(1)).unwrap();
    let mut whole = 0;
    let steps = [0, 100, 3000, 20_000, 100_000, 400_000, 705_000];
    for bytes in steps {
        fs::write(folder.path().join("unplug"), bytes.to_string()).unwrap();
        let Ok(phone) = connect(folder.path(), &key(1)) else {
            continue;
        };
        let received = backup(&phone);
        assert_eq!(received.1, Some(ReasonCode::DeviceUnavailable), "{bytes}");
        assert!(!received.0.contains_key(BACKUP_INFO));
        whole = received.0.values().filter(|(_, whole)| *whole).count();
    }
    assert!(whole > 1, "{whole}");
}

/// ADR-026: só se põe num iPhone que não tenha nenhuma, e só sai a que se pôs.
#[test]
fn a_password_is_only_set_where_there_was_none() {
    use PasswordChange as Change;
    let folder = phone();
    let connected = || connect(folder.path(), &key(1)).unwrap();
    let encrypted = folder.path().join("encrypted");
    let alive = &mut || true;

    let phone = connected();
    assert_eq!(phone.change_password("nossa", true, alive), Change::Done);
    assert_eq!(fs::read_to_string(&encrypted).unwrap(), "nossa");
    assert_eq!(backup(&phone).1, None);
    assert_eq!(
        phone.change_password("outra", false, alive),
        Change::Refused
    );
    assert!(encrypted.exists());
    assert_eq!(phone.change_password("nossa", false, alive), Change::Done);
    assert!(!encrypted.exists());

    fs::write(folder.path().join("never"), "").unwrap();
    let refused = connected().change_password("nossa", true, alive);
    assert_eq!(refused, Change::Refused);
    fs::remove_file(folder.path().join("never")).unwrap();

    // A de quem usa o telefone nem se tenta mudar.
    fs::write(&encrypted, "de quem o usa").unwrap();
    let phone = connected();
    assert_eq!(phone.change_password("nossa", true, alive), Change::Refused);
    assert_eq!(
        phone.change_password("nossa", false, alive),
        Change::Refused
    );
    assert_eq!(fs::read_to_string(&encrypted).unwrap(), "de quem o usa");
    fs::remove_file(&encrypted).unwrap();

    // Sem resposta, não se diz nem que sim nem que não.
    fs::write(folder.path().join("mute"), "wait").unwrap();
    let silent = connected().change_password("nossa", true, alive);
    assert_eq!(silent, Change::Unknown);
}

#[test]
fn whoever_listens_can_stop_at_any_piece() {
    let folder = phone();
    let phone = connect(folder.path(), &key(1)).unwrap();
    for stop in 0..12 {
        let mut heard = 0;
        let stopped = phone.backup(1, &mut |_| {
            heard += 1;
            heard <= stop
        });
        assert_eq!(stopped, Err(Stopped), "{stop}");
        assert_eq!(heard, stop + 1);
    }
}
