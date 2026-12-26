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
    process::{Command, ExitCode},
    sync::Arc,
};

use forensight_runtime::Vault;
use platform_keystore::{KeyStore, Secret, Unavailable};
use protocol::DeviceFailure;
use provider_ios::Found;
use test_iphone::FakeIphone;
use test_phone::FakePhone;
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

/// Se houver um ficheiro `stop-at` ao lado do executável com `<quem> <passo> <pid da aplicação>`,
/// mata ali um dos processos, ou os dois, sem lhes dar tempo para nada. Só uma vez.
fn stop_here(step: &'static str) {
    let Ok(path) = env::current_exe().map(|path| path.with_file_name("stop-at")) else {
        return;
    };
    let Ok(text) = fs::read_to_string(&path) else {
        return;
    };
    let mut words = text.split_whitespace();
    let (Some(who), Some(at), Some(app)) = (words.next(), words.next(), words.next()) else {
        return;
    };
    if at != step {
        return;
    }
    let _ = fs::remove_file(path);
    if who != "broker" {
        kill(app);
    }
    if who != "app" {
        kill(&std::process::id().to_string());
        // Até o sinal chegar.
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}

fn kill(pid: &str) {
    let command = if cfg!(windows) {
        Command::new("taskkill").args(["/F", "/PID", pid]).status()
    } else {
        Command::new("kill").args(["-KILL", pid]).status()
    };
    // Vai para o stderr: o stdout é do protocolo.
    eprintln!("test-broker: killed {pid}: {command:?}");
}

fn fake_phone() -> Result<FakePhone, DeviceFailure> {
    let folder = env::current_exe().map(|path| path.with_file_name("phone"));
    folder
        .and_then(|folder| FakePhone::from_folder(&folder))
        .map_err(|_| DeviceFailure::NoAccess)?
        .ok_or(DeviceFailure::NotFound)
}

fn fake_iphones() -> Result<Vec<Found>, DeviceFailure> {
    let folder = env::current_exe().map_err(|_| DeviceFailure::NoAccess)?;
    if folder.with_file_name("no-apple-service").exists() {
        return Err(DeviceFailure::AppleServiceMissing);
    }
    let phone = FakeIphone::from_folder(&folder.with_file_name("iphone"));
    let phone = phone.map_err(|_| DeviceFailure::NoAccess)?;
    let found = phone.map(|phone| Found {
        udid: phone.udid().replace('-', ""),
        provider: Arc::new(phone),
    });
    Ok(found.into_iter().collect())
}

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    // A aplicação só dá ao broker o modo: os testes dela copiam o executável para a sua pasta.
    let folder = env::var_os("FORENSIGHT_TEST_KEYSTORE")
        .map(PathBuf::from)
        .or_else(|| Some(env::current_exe().ok()?.with_file_name("keystore")));
    match (arguments.as_slice(), folder) {
        ([mode, data], Some(folder)) if mode == "broker" => {
            let vault = Vault::observed(Path::new(data).join("cases"), stop_here);
            forensight_runtime::run(FileKeyStore(folder), vault)
        }
        ([mode], _) if mode == "acquire" => forensight_runtime::acquire(),
        // Nunca o USB nem o serviço da Apple: num teste, só os telefones falsos das pastas `phone` e `iphone`, ao lado do
        // executável.
        ([mode], _) if mode == "device" => forensight_runtime::device(fake_phone, fake_iphones),
        ([mode], _) if mode == "parse" => forensight_runtime::parse(),
        _ => {
            eprintln!(
                "usage: FORENSIGHT_TEST_KEYSTORE=<folder> test-broker broker <data folder> | acquire | device | parse"
            );
            ExitCode::from(2)
        }
    }
}
