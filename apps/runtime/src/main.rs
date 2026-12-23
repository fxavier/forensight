//! Broker e workers, num só executável com três modos.

#![forbid(unsafe_code)]

mod broker;

use std::{env, io, process::ExitCode};

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    match arguments.as_slice() {
        [mode] if mode == "broker" => {
            match broker::serve(io::stdin().lock(), io::stdout(), broker::HEARTBEAT_INTERVAL) {
                Ok(()) => ExitCode::SUCCESS,
                Err(fault) => {
                    eprintln!("forensight-runtime: {fault}");
                    ExitCode::FAILURE
                }
            }
        }
        // Falha sempre: sucesso sem trabalho feito seria um falso positivo.
        [mode] if mode == "acquire" || mode == "parse" => {
            eprintln!("forensight-runtime: modo ainda não implementado");
            ExitCode::from(2)
        }
        _ => {
            eprintln!("uso: forensight-runtime broker | acquire | parse");
            ExitCode::from(2)
        }
    }
}
