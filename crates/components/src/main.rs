//! Ferramenta de quem publica uma versão. Não vai no instalador.

#![forbid(unsafe_code)]

use std::{
    env,
    error::Error,
    fs::{self, OpenOptions},
    io::Write as _,
    path::Path,
    process::ExitCode,
};

use components::{COMPONENTS, Components, hex, public_key, unhex};

const USAGE: &str = "\
Uso: forensight-components nova-chave <ficheiro>
     forensight-components chave-publica <ficheiro>
     forensight-components assinar <ficheiro da chave> <pasta> <nome>...

A chave assina as versões publicadas. Guarde-a cifrada e fora deste computador:
quem a tiver pode fazer passar um serviço de evidência por verdadeiro.";

fn seed(path: &str) -> Result<[u8; 32], Box<dyn Error>> {
    let text = fs::read_to_string(path)?;
    unhex(text.trim()).ok_or_else(|| "o ficheiro não tem uma chave".into())
}

fn run(arguments: &[String]) -> Result<(), Box<dyn Error>> {
    match arguments {
        [command, path] if command == "nova-chave" => {
            let mut seed = [0; 32];
            getrandom::fill(&mut seed)?;
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt as _;
                options.mode(0o600);
            }
            let mut file = options.open(path)?;
            writeln!(file, "{}", hex(&seed))?;
            file.sync_all()?;
            println!("{}", public_key(&seed));
        }
        [command, path] if command == "chave-publica" => println!("{}", public_key(&seed(path)?)),
        [command, key, folder, names @ ..] if command == "assinar" && !names.is_empty() => {
            let folder = Path::new(folder);
            let version = env!("CARGO_PKG_VERSION");
            let components = Components::sign(&seed(key)?, version, folder, names)?;
            let text = serde_json::to_string_pretty(&components)? + "\n";
            fs::write(folder.join(COMPONENTS), text)?;
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args().skip(1).collect();
    match run(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
