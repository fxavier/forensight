//! IPC-001 e fuzzing dos dois formatos: nada do que chega pelo canal é de confiança.

#![forbid(unsafe_code)]

use std::{
    io::Cursor,
    num::NonZeroU64,
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

use proptest::{collection::vec, prelude::*};
use protocol::{
    DecodeError, Event, EventWindow, FrameKind, FramingError, Id, InboundSequences, Lookup,
    MAX_MESSAGE, Message, Outcome, Payload, Request, ResponseCache, SequenceError, WINDOW,
    read_frame, read_line, write_frame, write_message,
};
use serde_json::{Value, json};

const ID: &str = "0194f2c0-7a8a-7b00-a000-000000000001";

fn request() -> Value {
    json!({"protocolVersion": "1.0", "kind": "request", "type": "case.grant",
           "requestId": ID, "correlationId": ID, "payload": {}})
}

fn response() -> Value {
    json!({"protocolVersion": "1.0", "kind": "response", "type": "case.grant",
           "requestId": ID, "payload": {}})
}

fn event(sequence: u64) -> Value {
    json!({"protocolVersion": "1.0", "kind": "event", "type": "heartbeat", "correlationId": ID,
           "sequence": sequence, "occurredAt": "2026-12-23T09:30:00Z", "payload": {}})
}

fn with(mut message: Value, key: &str, value: Value) -> Value {
    message[key] = value;
    message
}

fn decode(message: &Value) -> Result<Message, DecodeError> {
    Message::decode(&serde_json::to_vec(message).unwrap())
}

fn decode_event(sequence: u64) -> Event {
    match decode(&event(sequence)) {
        Ok(Message::Event(event)) => event,
        other => panic!("expected an event, got {other:?}"),
    }
}

fn decode_request(message: &Value) -> Request {
    match decode(message) {
        Ok(Message::Request(request)) => request,
        other => panic!("expected a request, got {other:?}"),
    }
}

fn number(value: u64) -> NonZeroU64 {
    NonZeroU64::new(value).unwrap()
}

#[test]
fn a_wrong_major_version_is_told_apart_from_a_malformed_message() {
    for version in ["2.0", "0.9", "1", "1.", "1.x", ""] {
        let message = with(request(), "protocolVersion", json!(version));
        assert_eq!(
            decode(&message),
            Err(DecodeError::VersionMismatch),
            "{version}"
        );
    }
    assert!(decode(&with(request(), "protocolVersion", json!("1.7"))).is_ok());
}

#[test]
fn malformed_messages_are_rejected() {
    let upper = ID.to_uppercase();
    let cases = [
        ("not an object", json!([])),
        ("unknown kind", with(request(), "kind", json!("other"))),
        (
            "unknown field on a request",
            with(request(), "extra", json!(1)),
        ),
        (
            "id in another spelling",
            with(request(), "requestId", json!(upper)),
        ),
        ("bad type", with(request(), "type", json!("Case.grant"))),
        (
            "type with two dots",
            with(request(), "type", json!("a.b.c")),
        ),
        (
            "payload is not an object",
            with(request(), "payload", json!([1])),
        ),
        ("null payload", with(response(), "payload", Value::Null)),
        (
            "payload and error together",
            with(
                response(),
                "error",
                json!({"code": "INTERNAL_ERROR", "retryable": false}),
            ),
        ),
        (
            "null payload next to an error",
            with(
                with(response(), "payload", Value::Null),
                "error",
                json!({"code": "INTERNAL_ERROR", "retryable": false}),
            ),
        ),
        (
            "null correlation",
            with(response(), "correlationId", Value::Null),
        ),
        ("sequence zero", event(0)),
        (
            "local time",
            with(event(1), "occurredAt", json!("2026-12-23T09:30:00+02:00")),
        ),
        (
            "impossible date",
            with(event(1), "occurredAt", json!("2026-13-23T09:30:00Z")),
        ),
    ];
    for (name, message) in cases {
        assert_eq!(decode(&message), Err(DecodeError::Malformed), "{name}");
    }
    let mut neither = response();
    neither.as_object_mut().unwrap().remove("payload");
    assert_eq!(decode(&neither), Err(DecodeError::Malformed));
    let mut not_utf8 = serde_json::to_vec(&with(event(1), "extra", json!("?"))).unwrap();
    let position = not_utf8.iter().position(|byte| *byte == b'?').unwrap();
    not_utf8[position] = 0xff;
    assert_eq!(Message::decode(&not_utf8), Err(DecodeError::Malformed));
    let twice = br#"{"protocolVersion":"1.0","protocolVersion":"1.0","kind":"ack"}"#;
    assert_eq!(Message::decode(twice), Err(DecodeError::Malformed));
}

#[test]
fn unknown_fields_are_ignored_on_events() {
    assert!(decode(&with(event(1), "extra", json!(1))).is_ok());
}

#[test]
fn a_line_can_have_exactly_the_maximum_size() {
    let mut line = vec![b'a'; MAX_MESSAGE - 1];
    line.push(b'\n');
    line.extend(b"next\n");
    let mut input = Cursor::new(line);
    assert_eq!(
        read_line(&mut input).unwrap().unwrap().len(),
        MAX_MESSAGE - 1
    );
    assert_eq!(read_line(&mut input).unwrap().unwrap(), b"next");
    assert!(read_line(&mut input).unwrap().is_none());
}

#[test]
fn a_line_over_the_maximum_is_rejected() {
    let mut line = vec![b'a'; MAX_MESSAGE];
    line.push(b'\n');
    assert!(matches!(
        read_line(&mut Cursor::new(line)),
        Err(FramingError::TooLarge)
    ));

    let huge = json!({"text": "a".repeat(MAX_MESSAGE)});
    let mut output = Vec::new();
    assert!(matches!(
        write_message(&mut output, &huge),
        Err(FramingError::TooLarge)
    ));
    assert!(
        output.is_empty(),
        "a refused message must not be partly written"
    );
}

#[test]
fn a_line_cut_by_the_end_of_the_channel_is_rejected() {
    assert!(matches!(
        read_line(&mut Cursor::new(b"{}")),
        Err(FramingError::Truncated)
    ));
}

#[test]
fn frames_are_limited_before_memory_is_reserved() {
    let frame = |kind: u8, length: u32, body: &[u8]| {
        let mut bytes = vec![kind];
        bytes.extend(length.to_le_bytes());
        bytes.extend(body);
        read_frame(&mut Cursor::new(bytes))
    };
    let limit = u32::try_from(MAX_MESSAGE).unwrap();
    assert!(matches!(
        frame(2, limit + 1, b""),
        Err(FramingError::TooLarge)
    ));
    assert!(matches!(
        frame(2, u32::MAX, b""),
        Err(FramingError::TooLarge)
    ));
    assert!(matches!(frame(2, 4, b"abc"), Err(FramingError::Truncated)));
    assert!(matches!(frame(9, 0, b""), Err(FramingError::UnknownKind)));
    assert!(frame(1, limit, &vec![0; MAX_MESSAGE]).unwrap().is_some());

    let mut output = Vec::new();
    let refused = write_frame(&mut output, FrameKind::Data, &vec![0; MAX_MESSAGE + 1]);
    assert!(matches!(refused, Err(FramingError::TooLarge)));
    assert!(output.is_empty());
}

#[test]
fn a_gap_or_a_repetition_is_rejected_without_changing_the_state() {
    let mut sequences = InboundSequences::default();
    assert_eq!(sequences.accept(&decode_event(2)), Err(SequenceError));
    sequences.accept(&decode_event(1)).unwrap();
    assert_eq!(sequences.accept(&decode_event(1)), Err(SequenceError));
    assert_eq!(sequences.accept(&decode_event(3)), Err(SequenceError));
    sequences.accept(&decode_event(2)).unwrap();
}

#[test]
fn the_sender_blocks_when_the_window_is_full() {
    let window = Arc::new(EventWindow::default());
    for expected in 1..=WINDOW {
        assert_eq!(window.reserve(), Some(number(expected)));
    }
    let (sent, received) = mpsc::channel();
    let sender = {
        let window = Arc::clone(&window);
        thread::spawn(move || {
            while let Some(sequence) = window.reserve() {
                sent.send(sequence).unwrap();
            }
        })
    };
    let pause = Duration::from_millis(200);
    assert!(
        received.recv_timeout(pause).is_err(),
        "sent beyond the window"
    );

    window.acknowledge(number(2)).unwrap();
    let wait = Duration::from_secs(10);
    assert_eq!(received.recv_timeout(wait), Ok(number(WINDOW + 1)));
    assert_eq!(received.recv_timeout(wait), Ok(number(WINDOW + 2)));
    assert!(
        received.recv_timeout(pause).is_err(),
        "sent beyond the window"
    );

    window.close();
    sender.join().unwrap();
}

#[test]
fn an_impossible_acknowledgement_is_rejected() {
    let window = EventWindow::default();
    assert_eq!(window.acknowledge(number(1)), Err(SequenceError));
    window.reserve();
    window.reserve();
    window.acknowledge(number(2)).unwrap();
    assert_eq!(window.acknowledge(number(1)), Err(SequenceError));
}

/// O que se pode perder nunca enche a janela: ficaria à espera dele o que não se pode.
#[test]
fn half_of_the_window_is_kept_for_what_matters() {
    let window = EventWindow::default();
    for _ in 0..WINDOW / 2 {
        assert!(window.has_room());
        window.reserve();
    }
    assert!(!window.has_room());
    window.acknowledge(number(1)).unwrap();
    assert!(window.has_room());
}

#[test]
fn a_repeated_request_gets_the_original_response() {
    let mut cache = ResponseCache::new(2);
    let first = decode_request(&request());
    assert_eq!(cache.lookup(&first), Lookup::New);

    let answer = first.respond(Outcome::Payload(Payload::new()));
    cache.store(&first, answer.clone());
    assert_eq!(cache.lookup(&first), Lookup::Repeated(answer));

    let changed = decode_request(&with(request(), "payload", json!({"other": true})));
    assert_eq!(cache.lookup(&changed), Lookup::Conflict);
}

#[test]
fn the_cache_forgets_only_the_oldest_response() {
    let mut cache = ResponseCache::new(2);
    let requests: Vec<_> = (0..3)
        .map(|_| Request {
            request_id: Id::random(),
            ..decode_request(&request())
        })
        .collect();
    for request in &requests {
        cache.store(request, request.respond(Outcome::Payload(Payload::new())));
    }
    let found: Vec<_> = requests
        .iter()
        .map(|r| cache.lookup(r) != Lookup::New)
        .collect();
    assert_eq!(found, [false, true, true]);
}

#[test]
fn the_cache_is_limited_in_bytes() {
    let mut cache = ResponseCache::new(256);
    let text = "a".repeat(MAX_MESSAGE / 2);
    let requests: Vec<_> = (0..32)
        .map(|_| Request {
            request_id: Id::random(),
            ..decode_request(&request())
        })
        .collect();
    for request in &requests {
        let Value::Object(payload) = json!({ "text": text }) else {
            unreachable!()
        };
        cache.store(request, request.respond(Outcome::Payload(payload)));
    }
    let kept = requests
        .iter()
        .filter(|r| cache.lookup(r) != Lookup::New)
        .count();
    assert_eq!(
        kept, 15,
        "8 MiB hold fifteen responses of just over 512 KiB"
    );
}

/// Mensagem válida com um campo trocado por um valor qualquer.
fn mutated_message() -> impl Strategy<Value = Value> {
    let keys = [
        "protocolVersion",
        "kind",
        "type",
        "requestId",
        "correlationId",
        "payload",
        "error",
        "sequence",
        "occurredAt",
        "extra",
    ];
    let value = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        ".{0,40}".prop_map(Value::from),
        Just(json!({})),
        Just(json!([])),
        Just(json!("request")),
        Just(json!("response")),
        Just(json!("event")),
        Just(json!("ack")),
    ];
    let base = prop_oneof![Just(request()), Just(response()), Just(event(1))];
    (base, prop::sample::select(keys.to_vec()), value).prop_map(|(m, k, v)| with(m, k, v))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 4096, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn random_lines_never_break_the_reader(bytes in vec(any::<u8>(), 0..2048)) {
        let mut input = Cursor::new(bytes);
        while let Ok(Some(line)) = read_line(&mut input) {
            prop_assert!(!line.contains(&b'\n'));
            let _ = Message::decode(&line);
        }
    }

    // O que é aceite tem de sobreviver a uma ida e volta: não há interpretações ambíguas.
    #[test]
    fn whatever_is_accepted_survives_a_round_trip(message in mutated_message()) {
        if let Ok(decoded) = decode(&message) {
            let mut line = Vec::new();
            write_message(&mut line, &decoded).unwrap();
            let line = read_line(&mut Cursor::new(line)).unwrap().unwrap();
            prop_assert_eq!(Message::decode(&line), Ok(decoded));
        }
    }

    #[test]
    fn random_frames_never_break_the_reader(
        kind in 0u8..4, length in 0u32..64, body in vec(any::<u8>(), 0..64)
    ) {
        let mut bytes = vec![kind];
        bytes.extend(length.to_le_bytes());
        bytes.extend(&body);
        let mut input = Cursor::new(bytes);
        while let Ok(Some(frame)) = read_frame(&mut input) {
            prop_assert!(frame.payload.len() <= body.len());
        }
    }

    #[test]
    fn frames_survive_a_round_trip(payload in vec(any::<u8>(), 0..4096), data in any::<bool>()) {
        let kind = if data { FrameKind::Data } else { FrameKind::Control };
        let mut bytes = Vec::new();
        write_frame(&mut bytes, kind, &payload).unwrap();
        let mut input = Cursor::new(bytes);
        let frame = read_frame(&mut input).unwrap().unwrap();
        prop_assert_eq!(frame.kind, kind);
        prop_assert_eq!(frame.payload, payload);
        prop_assert!(read_frame(&mut input).unwrap().is_none());
    }
}

#[test]
fn secrets_never_appear_in_debug_output() {
    let request: protocol::VaultUnlockRequest = serde_json::from_value(json!({
        "userId": ID, "keyVersion": 1, "password": "palavra-passe",
        "key": {"publicKey": "00", "wrappedPrivateKey": "00", "kdfParams": "x"}
    }))
    .unwrap();
    assert_eq!(request.password.expose(), "palavra-passe");
    assert!(!format!("{request:?}").contains("palavra-passe"));
}
