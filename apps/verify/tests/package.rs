//! EXPORT-002: um pacote válido é aceite, e nenhuma variante o é.

#![forbid(unsafe_code)]

use std::time::Instant;

use std::{
    io::{Cursor, Write as _},
    process::{Command, Stdio},
};

use domain_custody::{Chain, Checkpoint, GENESIS};
use forensight_verify::{Options, Refusal, Verified, verify};
use package_format::{
    CHECKPOINT, CUSTODY, Counts, ExcludedImport, Exclusion, HashComparison, Identification,
    ImportMethod, Limitation, MANIFEST, Manifest, ManifestVersion, PackageWriter, PackagedFile,
    README, README_TEXT, REPORT, Report, ReportAnchoring, ReportCase, ReportCustody, ReportEvent,
    ReportHashList, ReportImport, ReportItem, ReportMark, ReportMarkedFile, ReportObject,
    ReportVersion, Software, object_name,
};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

const CASE: &str = "0194f2c0-7a8a-7b00-a000-000000000001";
const OBJECTS: [(&str, &[u8]); 2] = [
    ("0194f2c0-7a8a-4b00-a000-0000000000a1", b"conte\xc3\xbado"),
    ("0194f2c0-7a8a-4b00-a000-0000000000a2", b""),
];
const SEED: [u8; 32] = [7; 32];

type Files = Vec<(String, Vec<u8>)>;

fn sha256(content: &[u8]) -> String {
    let digest = Sha256::digest(content);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn text(value: &str) -> String {
    value.to_owned()
}

/// Junta um evento à cadeia. Com `withheld`, o hash é o do detalhe que não se mostra.
fn add(events: &mut Vec<ReportEvent>, action: &str, detail: Value, withheld: bool) {
    let last = events.last();
    let (seq, prev_hash) = last.map_or((1, text(GENESIS)), |last| {
        (last.seq + 1, last.event_hash.clone())
    });
    let mut payload = json!({"id": seq.to_string(), "action": action, "detail": detail});
    let event_hash = Chain::custody(CASE)
        .hash(seq, &payload, &prev_hash)
        .unwrap();
    if withheld {
        payload = domain_custody::withhold(&payload).unwrap();
    }
    events.push(ReportEvent {
        event_hash,
        payload,
        prev_hash,
        seq,
        withheld,
    });
}

fn report(events: Vec<ReportEvent>) -> Report {
    let item = |(id, content): (&str, &[u8])| ReportItem {
        group_id: None,
        modified_at_ms: None,
        object: Some(ReportObject {
            acquired_at: text("2026-12-24T09:00:00Z"),
            hash_origin: text("HOST_ONLY"),
            incidents: vec![],
            object_id: text(id),
            sha256: Some(sha256(content)),
            size_bytes: Some(content.len() as u64),
            state: text("SEALED"),
        }),
        outcome: text("ACQUIRED"),
        path: text("/x"),
        plan_item_id: text(id),
        reason_code: None,
        size_bytes: 1,
    };
    Report {
        analyses: vec![],
        anchoring: ReportAnchoring {
            last_anchor: None,
            signed: text("CONSISTENT"),
            unanchored: 1,
            unanchored_since: None,
        },
        case: ReportCase {
            classification: text("a"),
            created_at: text("b"),
            id: text(CASE),
            number: text("FS-2026-0001"),
            process_number: None,
            reference: text("Praia\u{1b}[2J"),
            status: text("OPEN"),
            title: text("c"),
        },
        custody: ReportCustody {
            broken: None,
            events,
        },
        excluded: vec![ExcludedImport {
            created_at: text("a"),
            reason: Exclusion::NotSelected,
            session_id: text("s2"),
            source_description: text("b"),
            total: 1,
            voided: None,
        }],
        hash_lists: Some(vec![]),
        imports: vec![ReportImport {
            authorization_reference: None,
            bare_folders: vec![text("/vazia/")],
            clearance: text("CONFIRMED"),
            counts: Counts {
                acquired: 2,
                failed: 0,
                total: 2,
            },
            created_at: text("a"),
            finished_at: None,
            items: OBJECTS.map(item).into(),
            method: ImportMethod {
                provider_id: text("a"),
                provider_version: text("b"),
                source_type: text("IMPORT"),
            },
            operator: text("a"),
            plan_hash: text("b"),
            purpose: None,
            session_id: text("s1"),
            source_description: text("c"),
            status: text("COMPLETED"),
        }],
        limitations: vec![Limitation {
            code: text("a"),
            text: text("b"),
        }],
        marked_files: Some(vec![ReportMarkedFile {
            encryption: None,
            format: None,
            hash_comparison: Some(HashComparison {
                incomparable: None,
                lists: vec![],
            }),
            identification: Identification::Pending,
            mark: ReportMark {
                at: text("2026-12-29T10:00:00Z"),
                by: text("Rui (rui)"),
                note: Some(text("ver")),
            },
            name_match: None,
            object_id: text(OBJECTS[0].0),
            original_path: None,
            partial: None,
            path: text("/x"),
            proof: None,
            session_id: text("s1"),
            sha256: sha256(OBJECTS[0].1),
            size_bytes: OBJECTS[0].1.len() as u64,
        }]),
        records: vec![],
        report_version: ReportVersion::V1_3,
        software: Software {
            product: text("ForenSight"),
            version: text("0.1.0"),
        },
        verifications: vec![],
    }
}

fn manifest(files: &Files) -> String {
    let listed = files.iter().map(|(name, content)| PackagedFile {
        name: name.clone(),
        sha256: sha256(content),
        size_bytes: content.len() as u64,
    });
    let manifest = Manifest {
        case_id: text(CASE),
        files: listed.collect(),
        manifest_version: ManifestVersion::V1,
    };
    manifest.to_json().unwrap()
}

/// Como o produto o faz: o manifesto entra na custódia, e o ponto de controlo assina-a.
fn package(change: impl FnOnce(&mut Report, &mut Files)) -> Files {
    let mut events = Vec::new();
    add(&mut events, "CASE_CREATED", json!({"a": 1}), false);
    for (id, content) in OBJECTS {
        let detail = json!({"objectId": id, "sha256": sha256(content), "sizeBytes": content.len()});
        add(&mut events, "EVIDENCE_SEALED", detail, false);
    }
    let detail = json!({"sessionId": "s2", "sha256": "segredo"});
    add(&mut events, "EVIDENCE_SEALED", detail, true);

    let mut report = report(events);
    let mut rest: Files = OBJECTS
        .iter()
        .map(|(id, content)| (object_name(id).unwrap(), content.to_vec()))
        .collect();
    change(&mut report, &mut rest);
    let mut events = report.custody.events.clone();
    let mut listed = vec![
        (text(REPORT), report.to_json().unwrap().into_bytes()),
        (text(README), README_TEXT.into()),
    ];
    listed.append(&mut rest);
    let manifest = manifest(&listed);
    let detail = json!({"manifestSha256": sha256(manifest.as_bytes())});
    add(&mut events, "PACKAGE_EXPORT_STARTED", detail, false);
    signed(&SEED, events, manifest, listed)
}

/// O mesmo pacote, como o produto o fazia antes de haver ficheiros marcados.
fn earlier() -> Files {
    package(|report, _| {
        report.report_version = ReportVersion::V1_1;
        (report.marked_files, report.hash_lists) = (None, None);
    })
}

/// E antes de haver listas de hashes.
fn without_lists(report: &mut Report) {
    report.report_version = ReportVersion::V1_2;
    report.hash_lists = None;
    marked(report).hash_comparison = None;
}

fn signed(seed: &[u8; 32], events: Vec<ReportEvent>, manifest: String, listed: Files) -> Files {
    let last = events.last().unwrap();
    let checkpoint = Checkpoint::sign(seed, CASE, last.seq, &last.event_hash);
    let lines = events
        .iter()
        .map(|event| serde_json::to_string(event).unwrap() + "\n");
    let mut files = vec![
        (text(MANIFEST), manifest.into_bytes()),
        (text(CHECKPOINT), checkpoint.to_file().unwrap().into_bytes()),
        (text(CUSTODY), lines.collect::<String>().into_bytes()),
    ];
    files.extend(listed);
    files
}

fn write(mut writer: PackageWriter<Cursor<Vec<u8>>>, files: &Files) -> Vec<u8> {
    for (name, content) in files {
        writer.start(name, content.len() as u64).unwrap();
        writer.write(content).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn clear(files: &Files) -> Vec<u8> {
    write(PackageWriter::clear(Cursor::default()), files)
}

fn check(bytes: &[u8]) -> Result<Verified, Refusal> {
    verify(bytes, &Options::default())
}

/// Porque este pacote, com os CRC certos, é rejeitado.
fn refusal(files: &Files) -> Refusal {
    check(&clear(files)).unwrap_err()
}

fn content<'a>(files: &'a mut Files, name: &str) -> &'a mut Vec<u8> {
    let found = files.iter_mut().find(|(found, _)| found == name);
    &mut found.unwrap().1
}

#[test]
fn a_valid_package_is_accepted_and_described() {
    let files = package(|_, _| {});
    let found = check(&clear(&files)).unwrap();
    let checkpoint: Checkpoint = serde_json::from_slice(&files[1].1).unwrap();
    let expected = Verified {
        case_number: text("FS-2026-0001"),
        reference: text("Praia\u{1b}[2J"),
        product_version: text("0.1.0"),
        objects: 2,
        object_bytes: 9,
        events: 5,
        withheld: 1,
        excluded: 1,
        sealed: false,
        manifest_sha256: sha256(&files[0].1),
        public_key: checkpoint.public_key.clone(),
        checkpoint: None,
    };
    assert_eq!(found, expected);

    let (writer, code) = PackageWriter::sealed(Cursor::default()).unwrap();
    let sealed = write(writer, &files);
    assert!(matches!(check(&sealed), Err(Refusal::CodeNeeded)));
    let open = |code| {
        let code = Some(code);
        verify(
            &*sealed,
            &Options {
                code,
                ..Options::default()
            },
        )
    };
    assert!(matches!(open("0000"), Err(Refusal::NotOpened)));
    let found = open(&code).unwrap();
    assert_eq!(
        found,
        Verified {
            sealed: true,
            ..expected
        }
    );
}

/// Todos os bytes contam: não há nenhum que se possa mudar.
#[test]
fn no_byte_of_a_package_can_change() {
    for good in [
        package(|_, _| {}),
        package(|report, _| without_lists(report)),
        earlier(),
    ] {
        let good = clear(&good);
        for at in 0..good.len() {
            let mut changed = good.clone();
            changed[at] ^= 1 << (at % 8);
            assert!(check(&changed).is_err(), "byte {at}");
            assert!(check(&good[..at]).is_err(), "cut at {at}");
        }
        assert!(check(&[&*good, b"\0"].concat()).is_err());
        assert!(check(&[b"\0", &*good].concat()).is_err());
    }
}

/// O mesmo, por quem saiba voltar a fazer o ZIP.
#[test]
fn no_byte_of_a_file_can_change_even_with_the_container_rebuilt() {
    for good in [
        package(|_, _| {}),
        package(|report, _| without_lists(report)),
        earlier(),
    ] {
        for file in 0..good.len() {
            for at in 0..good[file].1.len() {
                let mut files = good.clone();
                files[file].1[at] ^= 1;
                assert!(check(&clear(&files)).is_err(), "{} {at}", good[file].0);
            }
            // Espaços que não mudam o JSON, e ficheiros a menos, a mais ou trocados.
            let mut files = good.clone();
            files[file].1.push(b' ');
            assert!(check(&clear(&files)).is_err(), "{}", good[file].0);
            let mut files = good.clone();
            files.remove(file);
            assert!(check(&clear(&files)).is_err(), "{}", good[file].0);
            let mut files = good.clone();
            files.insert(file, good[file].clone());
            assert!(check(&clear(&files)).is_err(), "{}", good[file].0);
            let mut files = good.clone();
            files.swap(file, (file + 1) % good.len());
            assert!(check(&clear(&files)).is_err(), "{}", good[file].0);
        }
    }
}

/// BOOK-003: aceita-se a versão anterior do relatório e a nova, e cada uma só com o que é seu, mesmo assinada.
#[test]
fn a_report_only_says_what_its_version_and_its_imports_allow() {
    check(&clear(&package(|_, _| {}))).unwrap();
    check(&clear(&earlier())).unwrap();
    check(&clear(&package(|report, _| without_lists(report)))).unwrap();
    type Change = fn(&mut Report);
    let changes: [(&str, Change); 14] = [
        ("listas num relatório que não as tinha", |report| {
            report.report_version = ReportVersion::V1_2;
        }),
        ("o mesmo, só em cima", |report| {
            without_lists(report);
            report.hash_lists = Some(vec![]);
        }),
        ("o mesmo, só num ficheiro", |report| {
            report.report_version = ReportVersion::V1_2;
            report.hash_lists = None;
        }),
        ("faltam as listas", |report| report.hash_lists = None),
        ("falta a comparação", |report| {
            marked(report).hash_comparison = None;
        }),
        ("um campo novo num relatório antigo", |report| {
            report.report_version = ReportVersion::V1_1;
        }),
        ("o mesmo, sem nada dentro", |report| {
            report.report_version = ReportVersion::V1_1;
            report.marked_files = Some(vec![]);
        }),
        ("falta o campo", |report| report.marked_files = None),
        ("outro hash", |report| {
            marked(report).sha256 = sha256(b"outro");
        }),
        ("outro tamanho", |report| marked(report).size_bytes += 1),
        ("outro nome", |report| marked(report).path.push('x')),
        ("um ficheiro que não está no relatório", |report| {
            marked(report).object_id = text("0194f2c0-7a8a-4b00-a000-0000000000ff");
        }),
        ("de uma importação que ficou de fora", |report| {
            marked(report).session_id = text("s2");
        }),
        ("duas vezes o mesmo", |report| {
            let files = report.marked_files.as_mut().unwrap();
            files.push(files[0].clone());
        }),
    ];
    for (what, change) in changes {
        let refused = refusal(&package(|report, _| change(report)));
        assert!(matches!(refused, Refusal::Malformed(REPORT)), "{what}");
    }
    // Também sem o que marcou.
    let none = package(|report, _| report.marked_files = Some(vec![]));
    check(&clear(&none)).unwrap();
}

/// HASH-001: as listas do relatório são as que a custódia diz que estavam em uso, e um ficheiro só está nessas.
#[test]
fn the_hash_lists_of_a_report_are_those_of_the_custody() {
    let list = |id: &str| {
        json!({"hashes": 2, "invalidLines": 1, "listId": id, "listName": "Casos antigos", "listVersion": null,
            "origin": "Laboratório", "repeated": 0, "sha256": sha256(b"lista"), "sizeBytes": 130})
    };
    let shown = |id: &str| ReportHashList {
        added_at: text("2026-12-29T08:00:00Z"),
        added_by: text("Rui (rui)"),
        hashes: 2,
        id: text(id),
        invalid_lines: 1,
        name: text("Casos antigos"),
        origin: text("Laboratório"),
        repeated: 0,
        sha256: sha256(b"lista"),
        size_bytes: 130,
        version: None,
    };
    // Três listas, e a do meio deixou de se usar; a última também, e voltou.
    let made = |change: &dyn Fn(&mut Report)| {
        package(|report, _| {
            let events = &mut report.custody.events;
            for id in ["a", "b", "c"] {
                add_by(events, "HASH_LIST_ADDED", list(id));
            }
            for (action, id) in [("RETIRED", "b"), ("RETIRED", "c"), ("RESTORED", "c")] {
                add_by(
                    events,
                    &format!("HASH_LIST_{action}"),
                    json!({"listId": id}),
                );
            }
            report.hash_lists = Some(vec![shown("a"), shown("c")]);
            in_lists(report, &["a", "c"]);
            change(report);
        })
    };
    check(&clear(&made(&|_| {}))).unwrap();
    check(&clear(&made(&|report| in_lists(report, &[])))).unwrap();
    check(&clear(&made(&|report| in_lists(report, &["c"])))).unwrap();
    let lists = |report: &mut Report, ids: &[&str]| {
        report.hash_lists = Some(ids.iter().map(|id| shown(id)).collect());
        in_lists(report, &[]);
    };
    let first = |report: &mut Report, change: fn(&mut ReportHashList)| {
        change(&mut report.hash_lists.as_mut().unwrap()[0]);
    };
    type Change<'a> = &'a dyn Fn(&mut Report);
    let changes: [(&str, Change<'_>); 16] = [
        ("numa que já não se usa", &|report| {
            in_lists(report, &["b"])
        }),
        ("numa que não há", &|report| in_lists(report, &["d"])),
        ("duas vezes", &|report| in_lists(report, &["a", "a"])),
        ("por outra ordem", &|report| in_lists(report, &["c", "a"])),
        ("falta uma", &|report| lists(report, &["a"])),
        ("falta outra", &|report| lists(report, &["c"])),
        ("falta tudo", &|report| lists(report, &[])),
        ("uma a mais", &|report| lists(report, &["a", "b", "c"])),
        ("uma inventada", &|report| lists(report, &["a", "c", "d"])),
        ("trocadas", &|report| lists(report, &["c", "a"])),
        ("outro nome", &|report| {
            first(report, |list| list.name.push('x'))
        }),
        ("outra origem", &|report| {
            first(report, |list| list.origin.push('x'))
        }),
        ("outra versão", &|report| {
            first(report, |list| list.version = Some(text("2")));
        }),
        ("outro hash", &|report| {
            first(report, |list| list.sha256 = sha256(b"x"))
        }),
        ("menos linhas recusadas", &|report| {
            first(report, |list| list.invalid_lines = 0);
        }),
        ("outra pessoa", &|report| {
            first(report, |list| list.added_by.push('x'))
        }),
    ];
    for (what, change) in changes {
        let refused = refusal(&made(change));
        assert!(matches!(refused, Refusal::Malformed(REPORT)), "{what}");
    }
    // Um evento sem a forma de um não faz cair o verificador.
    let odd = package(|report, _| {
        add_by(&mut report.custody.events, "HASH_LIST_ADDED", json!("nada"));
    });
    assert!(matches!(refusal(&odd), Refusal::Malformed(REPORT)));
}

/// Um evento com a hora e a pessoa.
/// Um pacote hostil com muitas listas, todas largadas, não prende quem o verifica: custa como outros tantos eventos.
#[test]
fn many_hash_lists_do_not_hold_the_verifier() {
    const MANY: usize = 10_000;
    let timed = |[added, retired]: [&str; 2]| {
        let package = clear(&package(|report, _| {
            let events = &mut report.custody.events;
            for id in 0..MANY {
                add_by(events, added, json!({"listId": id.to_string()}));
            }
            for id in 0..MANY {
                add_by(events, retired, json!({"listId": id.to_string()}));
            }
        }));
        let start = Instant::now();
        check(&package).unwrap();
        start.elapsed()
    };
    let other = timed(["OTHER_THING_ADDED", "OTHER_THING_RETIRED"]);
    let lists = timed(["HASH_LIST_ADDED", "HASH_LIST_RETIRED"]);
    assert!(lists < other * 4, "{lists:?}, e os outros {other:?}");
}

fn add_by(events: &mut Vec<ReportEvent>, action: &str, detail: Value) {
    add(events, action, detail, false);
    let event = events.last_mut().unwrap();
    event.payload["occurredAt"] = json!("2026-12-29T08:00:00Z");
    event.payload["actorName"] = json!("Rui (rui)");
    let hash = Chain::custody(CASE).hash(event.seq, &event.payload, &event.prev_hash);
    event.event_hash = hash.unwrap();
}

fn in_lists(report: &mut Report, lists: &[&str]) {
    let own = marked(report).hash_comparison.as_mut().unwrap();
    own.lists = lists.iter().map(|id| text(id)).collect();
}

/// O que se diz do conteúdo de um ficheiro marcado, em cada campo e entre eles.
#[test]
fn a_marked_file_says_only_what_the_format_allows() {
    // Leitura, formato, nome, cifra, prova e parte em falta. Vazio é `null`.
    type Said<'a> = (Identification, [&'a str; 4], Option<bool>);
    let one = |(identification, [format, name, encryption, proof], partial): Said<'_>| {
        let field = |value: &str| (!value.is_empty()).then(|| text(value));
        package(|report, _| {
            let file = marked(report);
            file.identification = identification;
            file.format = field(format);
            file.name_match = field(name);
            file.encryption = field(encryption);
            file.proof = field(proof);
            file.partial = partial;
        })
    };
    let (read, whole) = (Identification::Read, Some(false));
    let none = ["", "", "", ""];
    for good in [
        (Identification::Pending, none, None),
        (Identification::Unreadable, none, None),
        (read, ["JPEG", "MISMATCH", "NOT_SEEN", ""], whole),
        (read, ["ZIP", "MATCH", "ENCRYPTED", "ZIP_ENTRY"], Some(true)),
        (read, ["UNKNOWN", "UNKNOWN", "POSSIBLE", ""], whole),
        (read, ["EMPTY", "NO_EXTENSION", "NOT_SEEN", ""], whole),
    ] {
        check(&clear(&one(good))).unwrap_or_else(|error| panic!("{good:?}: {error}"));
    }
    let known = ["JPEG", "MATCH", "NOT_SEEN", ""];
    for bad in [
        (read, ["FOTO", "MATCH", "NOT_SEEN", ""], whole),
        (read, ["JPEG", "TALVEZ", "NOT_SEEN", ""], whole),
        (read, ["JPEG", "MATCH", "TALVEZ", ""], whole),
        (read, ["ZIP", "MATCH", "ENCRYPTED", ""], whole),
        (read, ["ZIP", "MATCH", "ENCRYPTED", "PALPITE"], whole),
        (read, ["ZIP", "MATCH", "NOT_SEEN", "ZIP_ENTRY"], whole),
        (read, ["UNKNOWN", "UNKNOWN", "POSSIBLE", "ZIP_ENTRY"], whole),
        (read, ["ZIP", "MATCH", "POSSIBLE", ""], whole),
        (read, ["ZIP", "MATCH", "", "ZIP_ENTRY"], whole),
        (read, ["", "MATCH", "NOT_SEEN", ""], whole),
        (read, ["JPEG", "", "NOT_SEEN", ""], whole),
        (read, known, None),
        (read, none, None),
        (Identification::Pending, known, whole),
        (Identification::Unreadable, known, whole),
        (Identification::Pending, ["", "MATCH", "", ""], None),
        (Identification::Unreadable, ["", "", "", "ZIP_ENTRY"], None),
        (Identification::Unreadable, none, whole),
    ] {
        let refused = refusal(&one(bad));
        assert!(matches!(refused, Refusal::Malformed(REPORT)), "{bad:?}");
    }
}

fn marked(report: &mut Report) -> &mut ReportMarkedFile {
    &mut report.marked_files.as_mut().unwrap()[0]
}

/// Quem mude tudo o que depende do que mudou, mas não possa assinar, é apanhado onde acaba.
#[test]
fn each_link_from_the_signature_to_the_content_is_checked() {
    let object = object_name(OBJECTS[0].0).unwrap();
    let good = package(|_, _| {});

    let mut files = good.clone();
    content(&mut files, &object)[0] ^= 1;
    assert!(matches!(refusal(&files), Refusal::Content(name) if name == object));
    // Com o manifesto acertado.
    let listed = files.split_off(3);
    files[0].1 = manifest(&listed).into_bytes();
    files.extend(listed);
    assert!(matches!(refusal(&files), Refusal::Manifest));

    let mut files = good.clone();
    let checkpoint = String::from_utf8(files[1].1.clone()).unwrap();
    files[1].1 = checkpoint.replace("\"seq\": 5", "\"seq\": 4").into_bytes();
    assert!(matches!(refusal(&files), Refusal::Signature));

    let mut files = good.clone();
    let custody = String::from_utf8(files[2].1.clone()).unwrap();
    files[2].1 = custody.replace("CASE_CREATED", "CASE_CLOSED").into_bytes();
    assert!(matches!(refusal(&files), Refusal::Custody(1)));
    // Um evento sem detalhe também não muda.
    let withheld = custody.rfind("EVIDENCE_SEALED").unwrap();
    files[2].1 = custody.clone().into_bytes();
    files[2].1[withheld] = b'X';
    assert!(matches!(refusal(&files), Refusal::Custody(4)));
    // Sem o último evento.
    let end = custody.trim_end().rfind('\n').unwrap();
    files[2].1 = custody.as_bytes()[..=end].to_vec();
    assert!(matches!(refusal(&files), Refusal::NotCovered));

    // Assinado por quem o fez, mas a dizer coisas que não batem certo.
    let files = package(|_, rest| rest[0].1 = b"outro".to_vec());
    assert!(matches!(refusal(&files), Refusal::Object(name) if name == object));
    let files = package(|_, rest| rest[0].0 = text("../fora"));
    assert!(matches!(refusal(&files), Refusal::Object(name) if name == "../fora"));
    let files = package(|report, _| {
        report.imports.clear();
        report.marked_files = Some(Vec::new());
    });
    assert!(matches!(refusal(&files), Refusal::Object(_)));
    // O relatório diz que um objeto foi selado, e ele não vem.
    let last = object_name(OBJECTS[1].0).unwrap();
    let files = package(|_, rest| drop(rest.pop()));
    assert!(matches!(refusal(&files), Refusal::Object(name) if name == last));
    let files = package(|_, rest| rest.push(rest[0].clone()));
    assert!(matches!(refusal(&files), Refusal::Object(_)));
    let files = package(|report, _| {
        let sealed = report.imports[0].items[1].object.as_mut().unwrap();
        sealed.size_bytes = Some(1);
    });
    assert!(matches!(refusal(&files), Refusal::Malformed(REPORT)));
    // Esconde um detalhe sem dizer o que ficou de fora.
    let files = package(|report, _| report.excluded.clear());
    assert!(matches!(refusal(&files), Refusal::Malformed(CUSTODY)));
    // Diz que esconde o detalhe, e mostra outra coisa no lugar dele.
    let files = package(|report, _| {
        let event = &mut report.custody.events[3];
        event.payload["detail"] = json!("nada a ver");
        let hash = Chain::custody(CASE).hash_withheld(4, &event.payload, &event.prev_hash);
        event.event_hash = hash.unwrap();
    });
    assert!(matches!(refusal(&files), Refusal::Malformed(CUSTODY)));
    let files = package(|report, _| report.case.id = text("outro"));
    assert!(matches!(refusal(&files), Refusal::AnotherCase));
}

/// Quem refaz tudo com a sua própria chave só é apanhado com o que veio por outra via.
#[test]
fn a_checkpoint_from_elsewhere_tells_a_forged_history() {
    let good = package(|_, _| {});
    let custody = String::from_utf8(good[2].1.clone()).unwrap();
    let events: Vec<ReportEvent> = custody
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let kept = Checkpoint::sign(&SEED, CASE, 2, &events[1].event_hash);
    let with = |files: &Files, given: &Checkpoint| {
        let options = Options {
            checkpoint: Some(given),
            ..Options::default()
        };
        verify(&*clear(files), &options)
    };
    assert_eq!(with(&good, &kept).unwrap().checkpoint, Some((2, true)));

    let manifest = String::from_utf8(good[0].1.clone()).unwrap();
    let other_key = signed(&[8; 32], events, manifest, good[3..].to_vec());
    assert!(check(&clear(&other_key)).is_ok());
    assert_eq!(
        with(&other_key, &kept).unwrap().checkpoint,
        Some((2, false))
    );

    let other = |seq, case: &str, hash: &str| Checkpoint::sign(&SEED, case, seq, hash);
    let mut unsigned = kept.clone();
    unsigned.seq = 1;
    for given in [
        other(2, CASE, GENESIS),
        other(3, CASE, &kept.event_hash),
        other(2, "outro", &kept.event_hash),
        unsigned,
    ] {
        assert!(matches!(with(&good, &given), Err(Refusal::Checkpoint)));
    }
    // O que se assinou depois de exportar não é sinal de nada.
    let later = other(6, CASE, &kept.event_hash);
    let refused = with(&good, &later);
    assert!(matches!(refused, Err(Refusal::LaterCheckpoint)));
}

/// CUST-002: quem possa assinar com a mesma chave também não junta uma história inventada a um evento
/// verdadeiro que não mostra o detalhe.
#[test]
fn a_withheld_event_does_not_join_another_history() {
    let good = package(|_, _| {});
    let custody = String::from_utf8(good[2].1.clone()).unwrap();
    let genuine: ReportEvent = serde_json::from_str(custody.lines().nth(3).unwrap()).unwrap();
    assert!(genuine.withheld);
    let kept = Checkpoint::sign(&SEED, CASE, genuine.seq, &genuine.event_hash);
    let forged = package(|report, _| {
        let mut events = Vec::new();
        add(&mut events, "CASE_CREATED", json!({"a": 2}), false);
        for (id, content) in OBJECTS {
            let detail =
                json!({"objectId": id, "sha256": sha256(content), "sizeBytes": content.len()});
            add(&mut events, "EVIDENCE_SEALED", detail, false);
        }
        events.push(ReportEvent {
            prev_hash: events[2].event_hash.clone(),
            ..genuine.clone()
        });
        report.custody.events = events;
    });
    let options = Options {
        checkpoint: Some(&kept),
        ..Options::default()
    };
    assert_eq!(
        verify(&*clear(&good), &options).unwrap().checkpoint,
        Some((4, true))
    );
    let refused = verify(&*clear(&forged), &options);
    assert!(matches!(refused, Err(Refusal::Custody(4))));
}

/// Alterações ao acaso, sempre as mesmas: nunca aceita nem rebenta. `FUZZ_PACKAGES` faz mais.
#[test]
fn random_damage_is_never_accepted() {
    let rounds = std::env::var("FUZZ_PACKAGES");
    let rounds: u32 = rounds.map_or(3000, |count| count.parse().unwrap());
    let good = package(|_, _| {});
    let zip = clear(&good);
    let (writer, code) = PackageWriter::sealed(Cursor::default()).unwrap();
    let sealed = write(writer, &good);
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut random = |limit: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % limit as u64) as usize
    };
    let mut damage = |bytes: &mut Vec<u8>| {
        for _ in 0..=random(3) {
            let at = random(bytes.len().max(1)).min(bytes.len());
            let end = (at + random(64)).min(bytes.len());
            match random(5) {
                0 if at < bytes.len() => bytes[at] = random(256) as u8,
                1 => drop(bytes.drain(at..end)),
                2 => {
                    let piece = bytes[at..end].to_vec();
                    let to = random(bytes.len() + 1);
                    bytes.splice(to..to, piece);
                }
                3 => bytes[at..end].fill([0, 0xff][random(2)]),
                _ => bytes.truncate(at.max(1)),
            }
        }
    };
    for round in 0..rounds {
        let mut changed = zip.clone();
        damage(&mut changed);
        assert!(changed == zip || check(&changed).is_err(), "zip {round}");

        let mut changed = sealed.clone();
        damage(&mut changed);
        let options = Options {
            code: Some(&code),
            ..Options::default()
        };
        let found = verify(&*changed, &options);
        assert!(changed == sealed || found.is_err(), "sealed {round}");

        let mut files = good.clone();
        let file = round as usize % files.len();
        damage(&mut files[file].1);
        assert!(
            files == good || check(&clear(&files)).is_err(),
            "file {round}"
        );
    }
}

#[test]
fn the_program_explains_itself_in_portuguese() {
    let folder = tempfile::tempdir().unwrap();
    let path = |name: &str| folder.path().join(name);
    let files = package(|_, _| {});
    std::fs::write(path("bom.zip"), clear(&files)).unwrap();
    let mut bad = files.clone();
    let object = object_name(OBJECTS[0].0).unwrap();
    content(&mut bad, &object)[0] ^= 1;
    std::fs::write(path("mau.zip"), clear(&bad)).unwrap();
    let (writer, code) = PackageWriter::sealed(Cursor::default()).unwrap();
    std::fs::write(path("cifrado.fsp"), write(writer, &files)).unwrap();
    std::fs::write(path("checkpoint.json"), &files[1].1).unwrap();
    let later = Checkpoint::sign(&SEED, CASE, 9, GENESIS).to_file().unwrap();
    std::fs::write(path("depois.json"), later).unwrap();

    let run = |arguments: &[&str], input: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_forensight-verify"))
            .args(arguments)
            .current_dir(folder.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Se não ler nada, o canal pode já estar fechado.
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        let output = child.wait_with_output().unwrap();
        let text = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
        (output.status.code(), text)
    };
    let (status, said) = run(&["bom.zip"], "");
    assert_eq!(status, Some(0), "{said}");
    assert!(
        said.contains("O PACOTE CONFERE") && said.contains("ATENÇÃO"),
        "{said}"
    );
    // O que vem do pacote não controla o terminal.
    assert!(!said.contains('\u{1b}'), "{said}");
    let (status, said) = run(&["bom.zip", "--checkpoint", "checkpoint.json"], "");
    assert_eq!(status, Some(0), "{said}");
    assert!(said.contains("até ao evento 5"), "{said}");

    let (status, said) = run(&["bom.zip", "--checkpoint", "depois.json"], "");
    assert_eq!(status, Some(2), "{said}");
    assert!(!said.contains("REJEITADO"), "{said}");

    let (status, said) = run(&["mau.zip", "--extrair", "saida"], "");
    assert_eq!(status, Some(1), "{said}");
    assert!(
        said.contains("REJEITADO") && said.contains("foi alterado"),
        "{said}"
    );
    assert!(!path("saida").exists());

    let (status, said) = run(&["cifrado.fsp"], "0000\n");
    assert_eq!(status, Some(1), "{said}");
    assert!(said.contains("Confirme primeiro o código"), "{said}");
    let arguments = ["cifrado.fsp", "--extrair", "saida"];
    let (status, said) = run(&arguments, &format!("{}\r\n", code.to_uppercase()));
    assert_eq!(status, Some(0), "{said}");
    for (name, content) in &files {
        assert_eq!(std::fs::read(path("saida").join(name)).unwrap(), *content);
    }
    // Nunca por cima do que já lá está.
    let (status, _) = run(&arguments, &code);
    assert_eq!(status, Some(2));

    let wrong: [&[&str]; 6] = [
        &[],
        &["falta.zip"],
        &["bom.zip", "mau.zip"],
        &["bom.zip", "--outra"],
        &["bom.zip", "--extrair"],
        &["bom.zip", "--checkpoint", "bom.zip"],
    ];
    for arguments in wrong {
        let (status, said) = run(arguments, "");
        assert_eq!(status, Some(2), "{arguments:?} {said}");
    }
}
