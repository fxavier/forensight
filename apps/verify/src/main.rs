//! Verificador independente de pacotes. Sem funções até à DF-008.2.

#![forbid(unsafe_code)]

use std::process::ExitCode;

// Falha sempre: sucesso sem trabalho feito seria um falso positivo.
fn main() -> ExitCode {
    eprintln!("forensight-verify: ainda não implementado");
    ExitCode::from(2)
}
