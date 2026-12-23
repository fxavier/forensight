//! O broker do produto com um keystore falso, em ficheiros. **Só para testes, nunca distribuído.**
//!
//! Uso: `test-broker broker <pasta de dados>`, com a pasta em `FORENSIGHT_TEST_KEYSTORE`; sem ela, a pasta é
//! `keystore`, ao lado do executável. Cada segredo é um ficheiro com o seu nome. Enquanto a pasta não existir, ou tiver um ficheiro `unavailable`, o keystore está
//! indisponível.

#![forbid(unsafe_code)]

use std::{
    env, fs,
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use platform_keystore::{KeyStore, Secret, Unavailable};
use zeroize::Zeroizing;

struct FileKeyStore(PathBuf);

impl FileKeyStore {
    fn check(&self) -> Result<(), Unavailable> {
        if self.0.is_dir() && !self.0.join("unavailable").exists() {
            Ok(())
        } else {
            Err(Unavailable::new("simulated"))
        }
    }
}

fn failure(error: &io::Error) -> Unavailable {
    Unavailable::new(error.kind().to_string())
}

impl KeyStore for FileKeyStore {
    fn get(&self, name: &str) -> Result<Option<Secret>, Unavailable> {
        self.check()?;
        match fs::read(self.0.join(name)) {
            Ok(bytes) => bytes
                .try_into()
                .map(|secret| Some(Zeroizing::new(secret)))
                .map_err(|_| Unavailable::new("wrong size")),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(failure(&error)),
        }
    }

    fn put(&self, name: &str, secret: &Secret) -> Result<(), Unavailable> {
        self.check()?;
        fs::File::create_new(self.0.join(name))
            .and_then(|mut file| file.write_all(secret.as_slice()))
            .map_err(|error| failure(&error))
    }
}

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    // A aplicação só dá ao broker o modo: os testes dela copiam o executável para a sua pasta.
    let folder = env::var_os("FORENSIGHT_TEST_KEYSTORE")
        .map(PathBuf::from)
        .or_else(|| Some(env::current_exe().ok()?.with_file_name("keystore")));
    match (arguments.as_slice(), folder) {
        ([mode, data], Some(folder)) if mode == "broker" => {
            forensight_runtime::run(FileKeyStore(folder), Path::new(data))
        }
        ([mode], _) if mode == "acquire" => forensight_runtime::acquire(),
        _ => {
            eprintln!(
                "usage: FORENSIGHT_TEST_KEYSTORE=<folder> test-broker broker <data folder> | acquire"
            );
            ExitCode::from(2)
        }
    }
}
