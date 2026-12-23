//! Mantém `contracts/` igual aos tipos Rust.
//!
//! Para regenerar: `UPDATE_CONTRACTS=1 cargo test -p protocol contracts`.

use std::{fs, path::PathBuf};

use schemars::{JsonSchema, schema_for};

use crate::{EvidenceManifest, ExecutionGrant, Message};

fn directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contracts")
}

fn check<T: JsonSchema>(name: &str) {
    let path = directory().join(format!("{name}.schema.json"));
    let generated = serde_json::to_string_pretty(&schema_for!(T)).unwrap() + "\n";
    if std::env::var_os("UPDATE_CONTRACTS").is_some() {
        fs::write(&path, &generated).unwrap();
    }
    assert!(
        fs::read_to_string(&path).unwrap() == generated,
        "{name}.schema.json is out of date; run UPDATE_CONTRACTS=1 cargo test -p protocol contracts"
    );
}

#[test]
fn schemas_match_the_rust_types() {
    check::<Message>("ipc-envelope");
    check::<ExecutionGrant>("execution-grant");
    check::<EvidenceManifest>("evidence-manifest");
}

#[test]
fn every_example_is_accepted_and_written_back_unchanged() {
    let mut seen = 0;
    for entry in fs::read_dir(directory().join("examples")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        let bytes = fs::read(&path).unwrap();
        let original: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let written = match name.split('.').next().unwrap() {
            "ipc-envelope" => serde_json::to_value(Message::decode(&bytes).unwrap()),
            "execution-grant" => {
                serde_json::to_value(serde_json::from_slice::<ExecutionGrant>(&bytes).unwrap())
            }
            "evidence-manifest" => {
                serde_json::to_value(serde_json::from_slice::<EvidenceManifest>(&bytes).unwrap())
            }
            other => panic!("no Rust type for example {other}"),
        };
        assert_eq!(written.unwrap(), original, "{name}");
        seen += 1;
    }
    assert!(seen >= 7, "only {seen} examples found");
}
