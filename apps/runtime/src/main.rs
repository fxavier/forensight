//! Broker e workers, num só executável com três modos.

#![forbid(unsafe_code)]

use std::{env, path::Path, process::ExitCode};

use forensight_runtime::Vault;
use platform_keystore::NativeKeyStore;

/// Nome dos segredos do produto no keystore do SO. Mudá-lo perde-os.
const KEYSTORE_SERVICE: &str = "mz.forensight.desktop";

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    match arguments.as_slice() {
        [mode, folder] if mode == "broker" => {
            let vault = Vault::new(Path::new(folder).join("cases"));
            forensight_runtime::run(NativeKeyStore::new(KEYSTORE_SERVICE), vault)
        }
        [mode] if mode == "acquire" => forensight_runtime::acquire(),
        // Falha sempre: sucesso sem trabalho feito seria um falso positivo.
        [mode] if mode == "parse" => {
            eprintln!("forensight-runtime: modo ainda não implementado");
            ExitCode::from(2)
        }
        _ => {
            eprintln!("uso: forensight-runtime broker <pasta de dados> | acquire | parse");
            ExitCode::from(2)
        }
    }
}
