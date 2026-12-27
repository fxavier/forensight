//! Spike 002: código descartável. Só lê, e nunca mostra conteúdo, nomes ou números do telemóvel.

#![forbid(unsafe_code)]

use std::{
    collections::BTreeSet, env, error::Error, fs, io::Write, path::PathBuf, process::ExitCode,
    time::Instant,
};

use adb_client::{ADBDeviceExt, ADBListItemType, usb::ADBUSBDevice};
use sha2::{Digest, Sha256};

const USAGE: &str =
    "spike <chave> ligar | listar <pasta> <esperados.txt> | ler <ficheiro> <sha256> | mapa | repor";

/// Com `SPIKE_LOG=1`, os passos da biblioteca com o instante de cada um; ela regista cabeçalhos, nunca conteúdo.
struct Steps(Instant);

impl log::Log for Steps {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.target().starts_with("adb_client")
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("{:9.3} {}", self.0.elapsed().as_secs_f64(), record.args());
        }
    }
    fn flush(&self) {}
}

/// Repõe a ligação USB, como tirar e pôr o cabo: o telemóvel volta a apresentar-se.
fn reset() -> Result<(), Box<dyn Error>> {
    let wanted = adb_client::usb::find_all_connected_adb_devices()?;
    let wanted = wanted.first().ok_or("sem telemóvel")?;
    for device in rusb::devices()?.iter() {
        let found = device.device_descriptor()?;
        if (found.vendor_id(), found.product_id()) == (wanted.vendor_id, wanted.product_id) {
            println!("reposição: {:?}", device.open()?.reset());
        }
    }
    Ok(())
}

#[derive(Default)]
struct Hashed {
    hasher: Sha256,
    size: u64,
}

impl Write for Hashed {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.hasher.update(bytes);
        self.size += bytes.len() as u64;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn shell(device: &ADBUSBDevice, command: &str) -> Result<String, Box<dyn Error>> {
    let mut output = Vec::new();
    device.shell_command(command, Some(&mut output), None)?;
    Ok(String::from_utf8_lossy(&output).trim().to_owned())
}

/// Cada pergunta conta ou experimenta dentro do telemóvel: só o número ou o sim passa pelo cabo.
fn map(device: &ADBUSBDevice) -> Result<(), Box<dyn Error>> {
    for property in [
        "ro.product.manufacturer",
        "ro.product.model",
        "ro.build.version.release",
        "ro.build.version.security_patch",
    ] {
        println!(
            "{property}: {}",
            shell(device, &format!("getprop {property}"))?
        );
    }
    println!(
        "sha256sum: {}",
        shell(
            device,
            "command -v sha256sum >/dev/null && echo sim || echo nao"
        )?
    );
    for (name, uri) in [
        ("SMS", "content://sms"),
        ("MMS", "content://mms"),
        ("chamadas", "content://call_log/calls"),
        ("contactos", "content://com.android.contacts/contacts"),
    ] {
        let query = format!("content query --uri {uri} --projection _id 2>&1");
        let rows = shell(device, &format!("{query} | grep -c '^Row:'"))?;
        let refused = shell(device, &format!("{query} | grep -c -i 'exception\\|error'"))?;
        println!("{name}: {rows} registos, {refused} linhas de erro");
    }
    for (name, folder, pattern) in [
        ("imagens e vídeos da câmara", "/sdcard/DCIM", "*"),
        (
            "ficheiros do WhatsApp",
            "/sdcard/Android/media/com.whatsapp",
            "*",
        ),
        (
            "cópias cifradas do WhatsApp",
            "/sdcard/Android/media/com.whatsapp",
            "msgstore*.crypt1[45]",
        ),
    ] {
        let count = shell(
            device,
            &format!("find {folder} -type f -name '{pattern}' 2>/dev/null | wc -l"),
        )?;
        println!("{name}: {count}");
    }
    for (name, path) in [
        (
            "pasta privada do WhatsApp",
            "/data/data/com.whatsapp/databases",
        ),
        (
            "base de SMS",
            "/data/data/com.android.providers.telephony/databases",
        ),
        (
            "base de chamadas",
            "/data/data/com.android.providers.contacts/databases",
        ),
    ] {
        println!(
            "{name}: {}",
            shell(
                device,
                &format!("ls {path} >/dev/null 2>&1 && echo abre || echo recusada")
            )?
        );
    }
    Ok(())
}

fn run(arguments: &[String]) -> Result<(), Box<dyn Error>> {
    let (key, rest) = arguments.split_first().ok_or(USAGE)?;
    if rest == ["repor"] {
        return reset();
    }
    let started = Instant::now();
    let device = ADBUSBDevice::autodetect_with_custom_private_key(PathBuf::from(key))?;
    println!("ligado em {:?}", started.elapsed());
    let rest: Vec<_> = rest.iter().map(String::as_str).collect();
    match rest[..] {
        ["ligar"] => {}
        ["listar", folder, expected] => {
            let wanted = fs::read_to_string(expected)?;
            let wanted: BTreeSet<_> = wanted.lines().map(str::to_owned).collect();
            let found: BTreeSet<_> = device
                .list(folder)?
                .into_iter()
                .map(|item| match item {
                    ADBListItemType::File(item)
                    | ADBListItemType::Directory(item)
                    | ADBListItemType::Symlink(item)
                    | ADBListItemType::Fifo(item)
                    | ADBListItemType::CharacterDevice(item)
                    | ADBListItemType::BlockDevice(item)
                    | ADBListItemType::Socket(item)
                    | ADBListItemType::Other(item) => item.name,
                })
                .filter(|name| name != "." && name != "..")
                .collect();
            let (missing, extra) = (
                wanted.difference(&found).count(),
                found.difference(&wanted).count(),
            );
            println!(
                "{} encontrados, {missing} em falta, {extra} a mais",
                found.len()
            );
            if missing + extra > 0 {
                return Err("a lista não é igual".into());
            }
        }
        ["ler", path, wanted] => {
            let mut hashed = Hashed::default();
            let started = Instant::now();
            let result = device.pull(path, &mut hashed);
            let seconds = started.elapsed().as_secs_f64();
            println!(
                "{} bytes em {seconds:.1} s, {:.1} MiB/s",
                hashed.size,
                hashed.size as f64 / 1_048_576.0 / seconds
            );
            result?;
            if hex(&hashed.hasher.finalize()) != wanted {
                return Err("o SHA-256 não é o mesmo".into());
            }
            println!("SHA-256 igual");
        }
        ["mapa"] => map(&device)?,
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    if env::var_os("SPIKE_LOG").is_some() {
        log::set_boxed_logger(Box::new(Steps(Instant::now()))).expect("só se define uma vez");
        log::set_max_level(log::LevelFilter::Trace);
    }
    let arguments: Vec<_> = env::args().skip(1).collect();
    match run(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ERRO: {error}");
            ExitCode::FAILURE
        }
    }
}
