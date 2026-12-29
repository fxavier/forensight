//! Compila os parsers para WebAssembly, para irem dentro do executável: a assinatura que o cobre
//! cobre-os também, e não há um ficheiro à parte que se possa trocar.

#![forbid(unsafe_code)]

use std::{env, error::Error, path::PathBuf, process::Command};

const TARGET: &str = "wasm32-unknown-unknown";
/// A variável com que cada um chega ao código, e a sua crate.
const PARSERS: [(&str, &str); 6] = [
    ("PARSER_SQLITE", "parser-sqlite"),
    ("PARSER_STRUCTURED_TEXT", "parser-structured-text"),
    ("PARSER_EXIF", "parser-exif"),
    ("PARSER_IMAGE", "parser-image"),
    ("PARSER_SIGNATURE", "parser-signature"),
    ("PARSER_DOCUMENTS", "parser-documents"),
];

fn main() -> Result<(), Box<dyn Error>> {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../..");
    for path in [
        "crates/parsers",
        "Cargo.lock",
        "Cargo.toml",
        "rust-toolchain.toml",
    ] {
        println!("cargo::rerun-if-changed={}", root.join(path).display());
    }
    // Uma pasta própria: o cargo que nos chamou tem o trinco da outra.
    let output = PathBuf::from(env::var("OUT_DIR")?).join("parsers");
    let mut cargo = Command::new(env::var("CARGO")?);
    cargo
        .current_dir(&root)
        .args(["build", "--release", "--locked", "--target", TARGET])
        .args(PARSERS.iter().flat_map(|(_, name)| ["--package", name]))
        .arg("--bins")
        .arg("--target-dir")
        .arg(&output);
    // O que é só da compilação de fora, como o clippy, não pode mudar o módulo.
    for (name, _) in env::vars_os() {
        let known = name.to_str().is_some_and(|name| {
            name.contains("RUSTFLAGS")
                || name.starts_with("RUSTC_")
                || name.starts_with("CARGO_BUILD_")
                || name.starts_with("CARGO_PROFILE_")
                || name.starts_with("CARGO_TARGET_")
        });
        if known {
            cargo.env_remove(name);
        }
    }
    cargo
        .env("CARGO_PROFILE_RELEASE_PANIC", "abort")
        .env("CARGO_PROFILE_RELEASE_STRIP", "true")
        .env("CARGO_PROFILE_RELEASE_LTO", "true")
        .env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1");
    if !cargo.status()?.success() {
        return Err(
            format!("the parsers were not built; is the {TARGET} target installed?").into(),
        );
    }
    for (variable, name) in PARSERS {
        let module = output.join(TARGET).join("release").join(name);
        println!("cargo::rustc-env={variable}={}.wasm", module.display());
    }
    Ok(())
}
