use package_format::Report;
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
            "moduleHash": SHA, "objectId": "o1", "parserName": "sqlite", "parserVersion": "0.1.0",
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
        "records": records,
        "reportVersion": "1.1",
        "software": {"product": "ForenSight", "version": "0.1.0"},
        "verifications": []
    });
    serde_json::from_value(report).unwrap()
}

fn sample() -> Report {
    let file = json!({"caption": "a casa", "confirmed": true, "kind": "IMAGE", "mime": "image/jpeg",
        "name": null, "objectId": "o2", "path": "Media/IMG-1.jpg", "recovered": false,
        "sizeBytes": 3, "state": "PRESENT"});
    let gone = json!({"caption": null, "confirmed": null, "kind": "VIDEO", "mime": null,
        "name": "VID.mp4", "objectId": null, "path": "Media/VID.mp4", "recovered": false,
        "sizeBytes": null, "state": "EXCLUDED"});
    report(vec![
        record(
            json!({"text": "A POLÍCIA vem às 10 🚓👍🏽 \u{202e}oãçnetA", "names": [{"more": false,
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

fn written(report: &Report) -> String {
    let mut layout = layout::Layout::new().unwrap();
    sections::write(&mut layout, report, "relatorio.json", SHA);
    layout.plain()
}

/// PDF-001: o que se marcou está todo, com a origem, e o que foi recuperado fica à parte e diz que o foi.
#[test]
fn recovered_records_are_never_among_the_live_ones() {
    let all = written(&sample());
    let (live, rest) = all
        .split_once("2. Registos marcados que foram recuperados")
        .unwrap();
    let (lost, rest) = rest.split_once("3. Bases de onde vieram").unwrap();
    assert!(
        live.contains("A POLÍCIA vem às 10 🚓👍🏽 [U+202E]oãçnetA"),
        "{live}"
    );
    for part in [
        "1.1  Mensagem recebida, 2023-11-14 22:13:20.123 UTC",
        "Ana Sitoe",
        "Ver com calma: é o mesmo número.",
        "Conversa: Obra 🏗 (120363841234000001@g.us)",
        "Está neste caso: /origem/IMG-1.jpg. SHA-256: 3f2a",
        "numa importação que ficou de fora",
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
        "/origem/nao.jpg (FAILED, SOURCE_UNREADABLE)",
        "anulada por Ana (ana)",
        "ninguém declarou",
        "nunca se fez",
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
    let report = report(records.into());
    let all = written(&report);
    assert!(all.contains("O resto deste texto está no report.json"));
    assert!(all.contains("data impossível: 1700000000123"));
    assert!(render(&report, "relatorio.json", SHA).is_ok());
}
