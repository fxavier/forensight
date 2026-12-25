//! Compila os parsers para WebAssembly, para irem dentro do executável: a assinatura que o cobre
//! cobre-os também, e não há um ficheiro à parte que se possa trocar.

#![forbid(unsafe_code)]

use std::{env, error::Error, path::PathBuf, process::Command};

const TARGET: &str = "wasm32-unknown-unknown";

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
        .args(["--package", "parser-sqlite", "--bin", "parser-sqlite"])
        .arg("--target-dir")
        .arg(&output)
        .env("CARGO_PROFILE_RELEASE_PANIC", "abort")
        .env("CARGO_PROFILE_RELEASE_STRIP", "true")
        .env("CARGO_PROFILE_RELEASE_LTO", "true")
        .env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1");
    // O que é só da compilação de fora, como o clippy, não pode mudar o módulo.
    for name in [
        "CARGO_ENCODED_RUSTFLAGS",
        "RUSTFLAGS",
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
        "CARGO_BUILD_TARGET",
    ] {
        cargo.env_remove(name);
    }
    if !cargo.status()?.success() {
        return Err(
            format!("the parsers were not built; is the {TARGET} target installed?").into(),
        );
    }
    let module = output.join(TARGET).join("release/parser-sqlite.wasm");
    println!("cargo::rustc-env=PARSER_SQLITE={}", module.display());
    Ok(())
}
