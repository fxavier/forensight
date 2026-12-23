//! Broker e workers. Sem modos até à DF-002.

#![forbid(unsafe_code)]

use std::process::ExitCode;

// Falha sempre: sucesso sem trabalho feito seria um falso positivo.
fn main() -> ExitCode {
    eprintln!("forensight-runtime: ainda não implementado");
    ExitCode::from(2)
}
