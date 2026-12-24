//! `forensight-verify`: confirma um pacote de evidência na linha de comandos.
//!
//! Termina com 0 se o pacote confere, 1 se é rejeitado e 2 se não se conseguiu verificar.

#![forbid(unsafe_code)]

use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use domain_custody::Checkpoint;
use forensight_verify::{Options, Refusal, Verified, verify};
use package_format::ReadError;

const USAGE: &str = "\
Uso: forensight-verify <pacote> [--checkpoint <ficheiro>] [--extrair <pasta nova>]

  --checkpoint  confirma também que a custódia contém este ponto de controlo
  --extrair     escreve o conteúdo do pacote nesta pasta, que não pode existir

Se o pacote estiver cifrado, o código é pedido, ou lido da entrada.";

struct Arguments {
    package: PathBuf,
    checkpoint: Option<PathBuf>,
    folder: Option<PathBuf>,
}

fn arguments(given: impl Iterator<Item = OsString>) -> Option<Arguments> {
    let (mut package, mut checkpoint, mut folder) = (None, None, None);
    let mut given = given;
    while let Some(argument) = given.next() {
        let place = match argument.to_str() {
            Some("--checkpoint") => &mut checkpoint,
            Some("--extrair") => &mut folder,
            Some(option) if option.starts_with('-') => return None,
            _ => {
                if package.replace(PathBuf::from(argument)).is_some() {
                    return None;
                }
                continue;
            }
        };
        if place.replace(PathBuf::from(given.next()?)).is_some() {
            return None;
        }
    }
    Some(Arguments {
        package: package?,
        checkpoint,
        folder,
    })
}

fn read_checkpoint(path: &Path) -> Option<Checkpoint> {
    let mut text = String::new();
    File::open(path)
        .and_then(|file| file.take(64 * 1024).read_to_string(&mut text))
        .ok()?;
    serde_json::from_str(&text).ok()
}

fn ask_code() -> io::Result<String> {
    // Vai para o outro canal: a saída pode estar a ser guardada.
    let mut prompt = io::stderr();
    prompt.write_all("O pacote está cifrado. Código: ".as_bytes())?;
    prompt.flush()?;
    let mut code = String::new();
    io::stdin().read_line(&mut code)?;
    Ok(code)
}

fn run(arguments: &Arguments) -> Result<ExitCode, String> {
    let checkpoint = match &arguments.checkpoint {
        Some(path) => {
            let read = read_checkpoint(path);
            Some(read.ok_or("O ficheiro indicado não é um ponto de controlo que se consiga ler.")?)
        }
        None => None,
    };
    let mut options = Options {
        checkpoint: checkpoint.as_ref(),
        ..Options::default()
    };
    let open = || {
        let file = File::open(&arguments.package);
        file.map_err(|error| format!("Não se conseguiu abrir o pacote: {error}."))
    };
    // Só para saber se é preciso o código: não lê mais do que o princípio.
    let mut start = [0; 8];
    let sealed = open()?.read_exact(&mut start).is_ok() && package_format::is_sealed(&start);
    let code = if sealed {
        ask_code().map_err(|error| format!("Não se conseguiu ler o código: {error}."))?
    } else {
        String::new()
    };
    options.code = sealed.then_some(code.as_str());
    let input = open()?;
    if let Some(folder) = &arguments.folder {
        fs::create_dir(folder)
            .map_err(|error| format!("Não se conseguiu criar a pasta para extrair: {error}."))?;
        options.extract_to = Some(folder);
    }
    let result = verify(input, &options);
    if let (Err(_), Some(folder)) = (&result, &arguments.folder) {
        // Foi criada aqui, e o que tem não está confirmado.
        if fs::remove_dir_all(folder).is_err() {
            eprintln!("Atenção: apague a pasta extraída, que não está confirmada.");
        }
    }
    match result {
        Ok(verified) => {
            print(&verified);
            Ok(ExitCode::SUCCESS)
        }
        Err(
            refusal @ (Refusal::Extract(_)
            | Refusal::LaterCheckpoint
            | Refusal::Read(ReadError::Io(_))),
        ) => Err(refusal.to_string()),
        Err(refusal) => {
            println!("REJEITADO\n{}", clean(&refusal.to_string()));
            Ok(ExitCode::from(1))
        }
    }
}

/// O texto vem do pacote: sem isto, podia apagar o ecrã e escrever outro resultado.
fn clean(text: &str) -> String {
    let shown = text.chars().map(|letter| {
        let hidden = letter.is_control()
            || matches!(letter, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        if hidden { '\u{fffd}' } else { letter }
    });
    shown.collect()
}

fn print(found: &Verified) {
    println!("O PACOTE CONFERE: nada mudou desde que foi assinado.\n");
    println!(
        "Caso: {} ({})",
        clean(&found.case_number),
        clean(&found.reference)
    );
    println!(
        "Exportado com: ForenSight {}",
        clean(&found.product_version)
    );
    println!("Cifrado: {}", if found.sealed { "sim" } else { "não" });
    println!(
        "Ficheiros de evidência: {} ({} bytes)",
        found.objects, found.object_bytes
    );
    println!(
        "Eventos da cadeia de custódia: {}, dos quais {} sem detalhe",
        found.events, found.withheld
    );
    println!("Importações que ficaram de fora: {}", found.excluded);
    println!("SHA-256 do manifesto: {}", found.manifest_sha256);
    println!("Chave que assinou: {}", found.public_key);
    match found.checkpoint {
        Some((seq, true)) => println!(
            "\nA cadeia de custódia contém o ponto de controlo indicado, até ao evento {seq}, assinado com a mesma chave."
        ),
        Some((seq, false)) => println!(
            "\nA cadeia de custódia contém o ponto de controlo indicado, até ao evento {seq}, mas ele foi assinado com outra chave. É o que acontece se o caso mudou de computador. Confirme com quem exportou."
        ),
        None => println!(
            "\nATENÇÃO: isto não prova quem assinou. Peça a quem exportou, por outra via, o SHA-256 do manifesto, e confirme que é igual a este."
        ),
    }
}

fn main() -> ExitCode {
    let Some(arguments) = arguments(env::args_os().skip(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    run(&arguments).unwrap_or_else(|problem| {
        eprintln!("NÃO VERIFICADO\n{problem}");
        ExitCode::from(2)
    })
}
