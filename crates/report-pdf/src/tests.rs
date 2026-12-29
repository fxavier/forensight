use package_format::{Limitation, Report, ReportHashList, ReportMarkedFile, ReportVerification};
use serde_json::{Value, json};

use super::*;

const SHA: &str = "3f2a9c0d3f2a9c0d3f2a9c0d3f2a9c0d3f2a9c0d3f2a9c0d3f2a9c0d3f2a9c0d";

fn record(change: Value) -> Value {
    let mut one = json!({
        "analysisId": "a1", "application": "ANDROID", "chat": null, "chatName": null,
        "direction": "INCOMING", "durationSeconds": null, "files": [], "id": 1, "kind": "MESSAGE",
        "live": true, "mark": {"at": "2026-12-26T09:00:00Z", "by": "Rui (rui)", "note": null},
        "name": null, "names": [], "number": "+258841234567", "numberRecovered": false,
        "origin": "LIVE",
        "place": {"offset": 120, "page": 7, "rowNumber": "15", "version": null, "versionOffset": null},
        "recentlyDeleted": false, "recipients": null, "service": null, "state": null,
        "stillLive": null, "subject": null, "table": "sms", "text": "Olá", "textNote": null,
        "textUnreadable": false, "timeMs": 1_700_000_000_123_i64, "timePrecision": "MILLISECOND",
        "timeRaw": "1700000000123", "truncated": false, "video": null
    });
    for (name, value) in change.as_object().unwrap() {
        one[name] = value.clone();
    }
    one
}

fn report(records: Vec<Value>) -> Report {
    let item = |id: &str, path: &str| {
        json!({
            "groupId": null, "modifiedAtMs": null, "outcome": "ACQUIRED", "path": path,
            "planItemId": id, "reasonCode": null, "sizeBytes": 3,
            "object": {"acquiredAt": "2026-12-24T09:00:00Z", "hashOrigin": "HOST_ONLY",
                "incidents": [], "objectId": id, "sha256": SHA, "sizeBytes": 3, "state": "SEALED"}
        })
    };
    let mut lost = item("o3", "/origem/nao.jpg");
    lost["object"] = Value::Null;
    lost["outcome"] = json!("FAILED");
    lost["reasonCode"] = json!("SOURCE_UNREADABLE");
    let report = json!({
        "analyses": [{
            "complete": false, "finishedAt": null, "id": "a1", "journal": "NONE",
            "moduleHash": SHA, "notes": [{"code": "CALL_SETS", "count": 3, "subject": ""}], "objectId": "o1", "parserName": "sqlite", "parserVersion": "0.1.0",
            "sessionId": "s1", "sourcePath": "/origem/mmssms.db", "startedAt": "2026-12-25T10:00:00Z",
            "startedBy": "Rui (rui)", "status": "COMPLETED", "stopReason": null, "wal": "INCLUDED"
        }],
        "anchoring": {"lastAnchor": null, "signed": "CONSISTENT", "unanchored": 12,
            "unanchoredSince": null},
        "case": {"classification": "Reservado", "createdAt": "2026-12-20T08:00:00Z", "id": "c1",
            "number": "FS-2026-0001", "processNumber": "12/2026", "reference": "Praia",
            "status": "OPEN", "title": "Furto na praia"},
        "custody": {"broken": null, "events": [{"eventHash": SHA, "payload": {}, "prevHash": SHA,
            "seq": 1, "withheld": false}]},
        "excluded": [{"createdAt": "2026-12-20T08:00:00Z", "reason": "VOIDED", "sessionId": "s2",
            "sourceDescription": "Outro telefone", "total": 4,
            "voided": {"at": "2026-12-21T08:00:00Z", "by": "Ana (ana)", "reason": "Pasta errada"}}],
        "hashLists": [],
        "imports": [{
            "authorizationReference": null, "clearance": "CONFIRMED",
            "counts": {"acquired": 2, "failed": 1, "total": 3}, "createdAt": "2026-12-24T09:00:00Z",
            "finishedAt": "2026-12-24T09:05:00Z",
            "items": [item("o1", "/origem/mmssms.db"), item("o2", "/origem/IMG-1.jpg"), lost],
            "method": {"providerId": "import", "providerVersion": "0.1.0", "sourceType": "IMPORT"},
            "operator": "Zé (ze)", "planHash": SHA, "purpose": "Perícia", "sessionId": "s1",
            "sourceDescription": "Telefone preto", "status": "PARTIAL"
        }],
        "limitations": [{"code": "x", "text": "Os hashes foram calculados ao importar."}],
        "markedFiles": [],
        "records": records,
        "reportVersion": "1.3",
        "software": {"product": "ForenSight", "version": "0.1.0"},
        "verifications": []
    });
    serde_json::from_value(report).unwrap()
}

fn sample() -> Report {
    let file = json!({"caption": "a casa", "confirmed": true, "kind": "IMAGE", "mime": "image/jpeg",
        "name": null, "objectId": "o2", "otherExcluded": true, "path": "Media/IMG-1.jpg", "recovered": false,
        "sizeBytes": 3, "state": "PRESENT"});
    let gone = json!({"caption": null, "confirmed": null, "kind": "VIDEO", "mime": null,
        "name": "VID.mp4", "objectId": null, "otherExcluded": false, "path": "Media/VID.mp4", "recovered": false,
        "sizeBytes": null, "state": "EXCLUDED"});
    report(vec![
        record(
            json!({"text": "A POLÍCIA vem às 10 🚓👍🏽 \u{202e}oãçnetA", "names": [{"elsewhere": true, "path": "contacts2.db", "more": false,
            "name": "Ana Sitoe", "number": "+258841234567", "own": false, "uncertain": false}],
            "mark": {"at": "2026-12-26T09:00:00Z", "by": "Rui (rui)", "note": "Ver com calma: é o mesmo número."}}),
        ),
        record(
            json!({"id": 2, "application": "WHATSAPP", "direction": "OUTGOING",
            "chat": "120363841234000001@g.us", "chatName": "Obra 🏗️", "number": null, "table": "messages",
            "text": "Paga amanhã. ".repeat(60), "files": [file, gone]}),
        ),
        record(
            json!({"id": 3, "kind": "CALL", "direction": "INCOMING", "state": "MISSED",
            "durationSeconds": 0, "text": null, "table": "calls"}),
        ),
        record(
            json!({"id": 4, "kind": "CONTACT", "direction": null, "text": null, "timeMs": null,
            "timeRaw": null, "timePrecision": null, "name": "Ana", "chatName": "Aninha", "table": "contacts"}),
        ),
        record(
            json!({"id": 5, "live": false, "origin": "RECOVERED", "stillLive": false,
            "text": "apagada à pressa", "recentlyDeleted": false,
            "place": {"offset": 9, "page": 2, "rowNumber": null, "version": "WAL_OLD", "versionOffset": 4152}}),
        ),
    ])
}

/// Um ficheiro marcado, já identificado, e o que `change` disser de outra maneira.
fn marked(change: Value) -> ReportMarkedFile {
    let mut one = json!({
        "encryption": "NOT_SEEN", "format": "JPEG", "identification": "READ",
        "hashComparison": {"incomparable": null, "lists": []},
        "mark": {"at": "2026-12-29T09:00:00Z", "by": "Rui (rui)", "note": null},
        "nameMatch": "MATCH", "objectId": "o2", "originalPath": null, "partial": false,
        "path": "/origem/IMG-1.jpg", "proof": null, "sessionId": "s1", "sha256": SHA, "sizeBytes": 3
    });
    for (name, value) in change.as_object().unwrap() {
        one[name] = value.clone();
    }
    serde_json::from_value(one).unwrap()
}

/// A secção dos ficheiros marcados.
fn files(report: &Report) -> String {
    let all = written(report);
    let (_, rest) = all.split_once("3. Ficheiros marcados").unwrap();
    rest.split_once("4. Bases de onde vieram")
        .unwrap()
        .0
        .to_owned()
}

/// BOOK-003: cada ficheiro marcado tem a sua origem, o hash e a nota, numa secção à parte dos registos.
#[test]
fn marked_files_have_a_section_of_their_own() {
    let mut report = sample();
    assert!(files(&report).contains("Nenhum."));
    report.marked_files = Some(vec![
        marked(json!({"originalPath": "CameraRollDomain/Media/IMG_1.JPG",
            "mark": {"at": "2026-12-29T09:00:00Z", "by": "Rui (rui)", "note": "a casa da praia"}})),
        marked(
            json!({"format": "ZIP", "nameMatch": "MISMATCH", "encryption": "ENCRYPTED", "proof": "ZIP_ENTRY",
            "partial": true, "path": "/origem/conta.pdf"}),
        ),
    ]);
    let all = files(&report);
    for part in [
        "3.1  Ficheiro",
        "Nome no telefone: CameraRollDomain/Media/IMG_1.JPG",
        "Ficheiro importado: /origem/IMG-1.jpg",
        "Origem: importação 5.1, Telefone preto",
        &format!("SHA-256: {SHA}"),
        "Tamanho: 3 bytes",
        "Formato reconhecido nos bytes: JPEG",
        "Extensão do nome: condiz com o formato",
        "sem sinais vistos. Não quer dizer que não haja",
        "Marcado por: Rui (rui), em 2026-12-29 09:00:00 UTC",
        "Nota de quem marcou: a casa da praia",
        "3.2  Ficheiro",
        "Formato reconhecido nos bytes: ZIP",
        "Extensão do nome: não condiz com o formato",
        "cifrado, segundo a própria estrutura",
        "num ficheiro de dentro do ZIP",
        "ao ficheiro falta uma parte",
    ] {
        assert!(all.contains(part), "{part}: {all}");
    }
    assert!(!all.contains("falhou uma verificação"));
    let item = &mut report.imports[0].items[1];
    item.object
        .as_mut()
        .unwrap()
        .incidents
        .push(package_format::Incident {
            detected_at: "2026-12-29T09:00:00Z".to_owned(),
            detected_by: "Rui (rui)".to_owned(),
            reason_code: "HASH_MISMATCH".to_owned(),
        });
    assert!(files(&report).contains("falhou uma verificação"));
}

fn hash_list(id: &str, name: &str) -> ReportHashList {
    serde_json::from_value(json!({
        "addedAt": "2026-12-29T08:00:00Z", "addedBy": "Rui (rui)", "hashes": 12, "id": id, "invalidLines": 0,
        "name": name, "origin": "Laboratório", "repeated": 0, "sha256": SHA, "sizeBytes": 780, "version": null
    }))
    .unwrap()
}

/// HASH-001: diz-se em que lista está cada ficheiro, com o nome dela, e nunca o que isso quer dizer.
#[test]
fn a_marked_file_says_which_hash_lists_have_it() {
    let mut report = sample();
    let compared = |why: Value, lists: Value| {
        marked(json!({"hashComparison": {"incomparable": why, "lists": lists}}))
    };
    report.marked_files = Some(vec![compared(Value::Null, json!([]))]);
    // Sem listas não há com que comparar, e não se diz que não está em nenhuma.
    assert!(!files(&report).contains("hashes"));
    // Com um relatório de antes, também não.
    report.hash_lists = None;
    assert!(!files(&report).contains("hashes"));

    let mut other = hash_list("l2", "Outra");
    (other.version, other.repeated, other.invalid_lines) = (Some("2026-12".to_owned()), 3, 4);
    report.hash_lists = Some(vec![hash_list("l1", "Casos antigos"), other]);
    let none = "Não está em nenhuma das listas de hashes em uso no caso. Isso não diz nada sobre o ficheiro.";
    let first = "Está na lista de hashes: Casos antigos";
    let second = "Está na lista de hashes: Outra (2026-12)";
    let encrypted = "O hash é o do ficheiro cifrado, de um backup cifrado de iPhone";
    let unopened = "É de um backup de iPhone por abrir";
    for (why, lists, says) in [
        (Value::Null, json!([]), &[none][..]),
        (Value::Null, json!(["l2"]), &[second]),
        (Value::Null, json!(["l1", "l2"]), &[first, second]),
        (json!("ENCRYPTED_BACKUP"), json!([]), &[encrypted]),
        (json!("UNOPENED_BACKUP"), json!(["l1"]), &[first, unopened]),
    ] {
        report.marked_files = Some(vec![compared(why, lists)]);
        let all = files(&report);
        for part in [none, first, second, encrypted, unopened] {
            assert_eq!(all.contains(part), says.contains(&part), "{part}: {all}");
        }
        for part in [
            "Listas de hashes em uso no caso",
            "não estar em nenhuma não diz nada sobre ele",
            "Origem: Laboratório",
            "Trazida por: Rui (rui), em 2026-12-29 08:00:00 UTC",
            "12 hashes SHA-256; linhas repetidas: 3; linhas que não eram um SHA-256, e não contam: 4",
        ] {
            assert!(all.contains(part), "{part}: {all}");
        }
    }
}

/// O que não se identificou não ganha um formato, nem uma opinião sobre o nome ou a cifra.
#[test]
fn a_marked_file_that_was_not_identified_says_so() {
    let mut report = sample();
    let pending = "Formato reconhecido nos bytes: por identificar";
    // Tentou-se e não se conseguiu: não é o mesmo que ninguém ter tentado.
    let unreadable = "Formato reconhecido nos bytes: não foi possível ler o ficheiro";
    for (state, says, other) in [
        ("PENDING", pending, unreadable),
        ("UNREADABLE", unreadable, pending),
    ] {
        report.marked_files = Some(vec![marked(json!({"identification": state,
            "encryption": null, "format": null, "nameMatch": null, "partial": null}))]);
        let all = files(&report);
        assert!(all.contains(says), "{all}");
        for part in [other, "Cifra", "Extensão", "JPEG"] {
            assert!(!all.contains(part), "{part}: {all}");
        }
    }
    // De um vazio não se diz que não se viu cifra.
    report.marked_files = Some(vec![marked(json!({"format": "EMPTY", "sizeBytes": 0}))]);
    let all = files(&report);
    assert!(
        all.contains("bytes: Vazio") && !all.contains("Cifra"),
        "{all}"
    );
}

fn written(report: &Report) -> String {
    let mut layout = layout::Layout::new().unwrap();
    sections::write(&mut layout, report, "relatorio.json", SHA);
    layout.plain()
}

/// De que telefone veio uma extração, e o que ficou nele.
#[test]
fn an_extraction_says_which_phone_and_what_was_left_in_it() {
    let mut report = sample();
    assert!(!written(&report).contains("Telefone:"));
    let device = json!({"androidVersion": "13", "clockMs": 1_700_000_000_000_i64, "manufacturer": "samsung",
        "model": "SM-A515F", "securityPatch": "2023-08-01", "serial": "R58"});
    let omitted = json!([{"area": "RECORDS", "files": 7, "sizeBytes": 0},
        {"area": "MEDIA", "files": 2, "sizeBytes": 10, "rejected": 0},
        {"area": "OTHER", "files": 0, "sizeBytes": 0, "rejected": 3}]);
    let mut event = report.custody.events[0].clone();
    event.payload = json!({"action": "IMPORT_CONFIRMED", "detail": {"sessionId": "s1",
        "device": {"device": device, "omitted": omitted, "workstationClockMs": null}}});
    report.custody.events.push(event);
    let all = written(&report);
    for part in [
        "samsung SM-A515F, número de série R58",
        "telefone: 2023-11-14 22:13:20",
        "computador: não se sabe",
        "Mensagens SMS e MMS, chamadas, contactos e a descrição do telefone",
        "Outras fotografias, vídeos e áudio (2 ficheiros)",
        "Outros ficheiros (0 ficheiros; itens que não se podiam ler: 3)",
    ] {
        assert!(all.contains(part), "{part}: {all}");
    }
}

/// Só se lê o utilizador principal de um Android: se há mais, ou não se sabe, o relatório di-lo.
#[test]
fn an_extraction_says_when_the_phone_has_other_users() {
    let said = |others: serde_json::Value| {
        let mut report = sample();
        let mut device = json!({"manufacturer": "samsung", "model": "SM-A515F", "serial": "R58"});
        if !others.is_null() {
            device["otherUsers"] = others;
        }
        let mut event = report.custody.events[0].clone();
        event.payload = json!({"action": "IMPORT_CONFIRMED", "detail": {"sessionId": "s1",
            "device": {"device": device, "omitted": [], "workstationClockMs": null}}});
        report.custody.events.push(event);
        written(&report)
    };
    assert!(!said(json!(0)).contains("Utilizadores ou perfis"));
    assert!(said(json!(1)).contains("Não foi extraído"));
    assert!(said(json!(2)).contains("2 além do principal"));
    assert!(said(json!(null)).contains("não se sabe se há mais do que o principal"));
}

/// Uma pasta sem nada pode ser uma que o telefone não leu: não é um problema, mas o relatório di-lo.
#[test]
fn an_extraction_says_how_many_folders_came_with_nothing() {
    let said = |bare: u64, kept: bool| {
        let mut report = sample();
        let mut event = report.custody.events[0].clone();
        event.payload = json!({"action": "IMPORT_CONFIRMED", "detail": {"sessionId": "s1", "device": {
            "device": {"model": "SM-A515F", "bareFolders": bare}, "omitted": [], "workstationClockMs": null}}});
        report.custody.events.push(event);
        if kept {
            report.imports[0].bare_folders = vec!["/storage/emulated/0/Vazia/".to_owned()];
        }
        written(&report)
    };
    assert!(said(309, true).contains("/storage/emulated/0/Vazia/"));
    assert!(!said(309, true).contains("não ficou registado"));
    assert!(said(309, false).contains("não ficou registado"));
    assert!(said(309, true).contains("309. O telefone responde"));
    assert!(!said(0, false).contains("vieram sem nada"));
}

/// De um iPhone, o que o backup dele não tem.
#[test]
fn a_backup_says_what_apple_leaves_out() {
    let mut report = sample();
    let mut event = report.custody.events[0].clone();
    event.payload = json!({"action": "IMPORT_CONFIRMED", "detail": {"sessionId": "s1", "device": {
        "device": {"manufacturer": "Apple", "model": "iPhone12,1", "serial": "F2", "clockMs": null,
            "iphone": {"iosVersion": "17.5.1", "udid": "0000", "encryptsBackup": false, "usedBytes": null}},
        "omitted": [], "workstationClockMs": null}}});
    report.custody.events.push(event);
    let all = written(&report);
    for part in [
        "Apple iPhone12,1",
        "iOS 17.5.1",
        "não inclui o registo de chamadas",
    ] {
        assert!(all.contains(part), "{part}: {all}");
    }
    assert!(!all.contains("Android ,"));
    assert!(!all.contains("Utilizadores ou perfis"));
}

/// PDF-001: o que se marcou está todo, com a origem, e o que foi recuperado fica à parte e diz que o foi.
#[test]
fn recovered_records_are_never_among_the_live_ones() {
    let all = written(&sample());
    let (live, rest) = all
        .split_once("2. Registos marcados que foram recuperados")
        .unwrap();
    let (lost, rest) = rest.split_once("3. Ficheiros marcados").unwrap();
    assert!(
        live.contains("A POLÍCIA vem às 10 🚓👍🏽 [U+202E]oãçnetA"),
        "{live}"
    );
    for part in [
        "1.1  Mensagem recebida, 2023-11-14 22:13:20.123 UTC",
        "Ana Sitoe",
        "Ver com calma: é o mesmo número.",
        "Nome da conversa: Obra 🏗 Conversa: 120363841234000001@g.us",
        "há outro ficheiro com este nome, ou com o conteúdo que a mensagem diz. Ficheiro importado: /origem/IMG-1.jpg SHA-256: 3f2a",
        "Está em: contacts2.db",
        "Veja em 4.1 o aviso",
        "há pelo menos um ficheiro com este nome",
        "1.3  Chamada recebida (não atendida)",
        "Nome que deu a si próprio no WhatsApp: Aninha",
    ] {
        assert!(live.contains(part), "{part}: {live}");
    }
    assert!(!live.contains("RECUPERADO") && !live.contains("apagada à pressa"));
    assert!(
        lost.contains("RECUPERADO de uma alteração anterior, no ficheiro «-wal»"),
        "{lost}"
    );
    assert!(lost.contains("apagada à pressa") && lost.contains("byte 4152"));
    for part in [
        "Não se leu toda",
        "FAILED, SOURCE_UNREADABLE: /origem/nao.jpg",
        "O iPhone juntou 3 chamadas com outras.",
        "Anulada por: Ana (ana)",
        "ninguém declarou",
        "Este relatório não tem nenhuma.",
    ] {
        assert!(rest.contains(part), "{part}: {rest}");
    }
    assert!(all.contains(SHA));
}

/// PDF-001: o mesmo relatório dá os mesmos bytes.
#[test]
fn the_same_report_gives_the_same_pdf() {
    let bytes = render(&sample(), "relatorio.json", SHA).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert_eq!(render(&sample(), "relatorio.json", SHA).unwrap(), bytes);
    if let Ok(path) = std::env::var("FORENSIGHT_PDF") {
        std::fs::write(path, bytes).unwrap();
    }
}

/// PDF-002: textos feitos para estragar a página não param o relatório nem saem dela.
#[test]
fn hostile_text_still_gives_a_pdf() {
    let everything: String = (0..=0xffff_u32).filter_map(char::from_u32).collect();
    let records = [
        everything,
        "\n".repeat(50_000),
        "x".repeat(200_000),
        "\u{301}".repeat(5_000),
        "🚓\u{200d}".repeat(5_000),
        String::new(),
    ];
    let records =
        records.map(|text| record(json!({"text": text, "chatName": text, "timeMs": i64::MIN})));
    let mut report = report(records.into());
    let name = "\n\u{202e}\u{301}x".repeat(20_000);
    report.marked_files = Some(vec![marked(
        json!({"path": name, "originalPath": name, "format": name, "mark": {"at": name, "by": name, "note": name}}),
    )]);
    let all = written(&report);
    assert!(all.contains("O resto do texto de cima está no ficheiro de referência"));
    assert!(all.contains("data impossível") && all.contains("segundo: 1700000000123"));
    assert!(render(&report, "relatorio.json", SHA).is_ok());
}

/// PDF-002: um texto do telefone não passa por uma linha do relatório, por mais que a imite.
#[test]
fn what_comes_from_the_phone_never_looks_like_the_report() {
    const FORGED: &str = "FALSO";
    let hostile = [
        "x\nFALSO: RECUPERADO\r\nFALSO: Marcado por: Ana",
        &format!("x{}FALSO: Marcado por: Ana", " ".repeat(400)),
        &format!("{} FALSO", "FALSO ".repeat(60)),
    ];
    let records = hostile.map(|text| {
        let file = json!({"caption": text, "confirmed": null, "kind": "IMAGE", "mime": text,
            "name": text, "objectId": null, "otherExcluded": false, "path": text, "recovered": false, "sizeBytes": 3,
            "state": "MISSING"});
        record(
            json!({"text": text, "subject": text, "chat": text, "chatName": text,
            "name": text, "number": text, "recipients": text, "service": text, "table": text,
            "timeMs": null, "timeRaw": text, "files": [file],
            "names": [{"elsewhere": false, "more": false, "name": text, "number": text,
                "own": false, "path": text, "uncertain": true}],
            "mark": {"at": "2026-12-26T09:00:00Z", "by": "Rui (rui)", "note": text}}),
        )
    });
    let mut report = report(records.into());
    report.analyses[0].source_path = hostile[0].to_owned();
    report.imports[0].source_description = hostile[0].to_owned();
    for item in &mut report.imports[0].items {
        item.path = hostile[0].to_owned();
    }
    let files = hostile.map(|text| {
        marked(
            json!({"path": text, "originalPath": text, "format": text, "nameMatch": text,
            "encryption": text, "proof": text, "sha256": text,
            "mark": {"at": "2026-12-26T09:00:00Z", "by": "Rui (rui)", "note": text}}),
        )
    });
    report.marked_files = Some(files.into());
    let mut list = hash_list("l", hostile[0]);
    (list.version, list.origin) = (Some(hostile[0].to_owned()), hostile[2].to_owned());
    report.hash_lists = Some(vec![list]);
    let mut layout = layout::Layout::new().unwrap();
    sections::write(&mut layout, &report, "relatorio.json", SHA);
    for line in layout.first_lines() {
        let forged = line.find(FORGED);
        let label = line.find(':').or_else(|| line.find('•'));
        assert!(forged.is_none() || label < forged, "{line}");
    }
    assert!(layout.bold().iter().all(|line| !line.contains(FORGED)));
    // Só o que uma pessoa escreve muda de linha: o resto mostra o código.
    assert!(layout.plain().contains("x[U+000A]FALSO"));
}

/// O que não se sabe diz-se que não se sabe.
#[test]
fn what_is_not_known_is_never_stated() {
    let cut = json!({"text": null, "textUnreadable": true, "truncated": true, "timeMs": null,
        "timeRaw": null});
    let call = json!({"id": 2, "kind": "CALL", "service": "WhatsApp", "text": null,
        "origin": "WAL_ONLY"});
    let mut report = report(vec![record(cut), record(call)]);
    report.verifications = vec![ReportVerification {
        checked: 1,
        failed: 0,
        finished_at: "2026-12-25T09:00:00Z".to_owned(),
        object_id: Some("o1".to_owned()),
        quarantined: 2,
        result: "COMPLETED".to_owned(),
        started_at: "2026-12-25T09:00:00Z".to_owned(),
        total: 1,
        verified_by: "Rui (rui)".to_owned(),
    }];
    report.limitations.push(Limitation {
        code: "VERIFICATION_NOT_RECORDED".to_owned(),
        text: String::new(),
    });
    let all = written(&report);
    for part in [
        "1.1 Mensagem recebida, não se sabe a data",
        "Pode ter um texto, que estava na parte que falta",
        "Com vídeo: não se sabe",
        "Na base, só nas alterações mais recentes",
        "Foi só a este ficheiro: /origem/mmssms.db",
        "2 em quarentena, que não se verificaram",
        "Houve uma verificação que não se conseguiu registar",
    ] {
        assert!(all.replace("  ", " ").contains(part), "{part}: {all}");
    }
}
