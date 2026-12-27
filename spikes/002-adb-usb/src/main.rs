//! Spike 002: código descartável, que mede o cliente ADB do produto com um telefone verdadeiro.
//! Só lê, e nunca mostra conteúdo, nomes, números ou o número de série do telefone.

#![forbid(unsafe_code)]

use std::{
    collections::BTreeSet,
    env,
    error::Error,
    fs,
    io::Write as _,
    process::ExitCode,
    thread::sleep,
    time::{Duration, Instant},
};

use platform_usb::Link;
use protocol::{Id, PlanItem};
use provider_android::{AdbKey, Fault, Patience, Phone, ReadStop};
use sha2::{Digest, Sha256};

const USAGE: &str = "spike ver | <semente> ligar | <semente> listar <esperados.txt> | \
                     <semente> ler <sha256> | <semente> cabo <vezes> | <semente> perguntas";
/// A pasta que o `preparar.sh` cria. O resto do telefone só se conta.
const FOLDER: &str = "/storage/emulated/0/ForenSight-spike-002/";
/// C5: um corte tem de se notar em menos do que isto.
const NOTICED: Duration = Duration::from_secs(10);
/// Quanto o sistema pode levar a dizer que o telefone já não está no USB.
const GONE: Duration = Duration::from_secs(3);
/// Quanto se espera por quem está ao pé do telefone.
const PERSON: Duration = Duration::from_secs(180);

const QUESTIONS: [&str; 7] = [
    "content://sms",
    "content://call_log/calls",
    "content://com.android.contacts/data",
    "content://mms",
    "content://mms/part",
    "shell://getprop",
    "shell://packages",
];

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// O que o sistema vê no USB: identificadores do modelo, controlador e se há a interface ADB.
fn see() -> Result<()> {
    use nusb::MaybeFuture as _;
    for device in nusb::list_devices().wait()? {
        let adb = device
            .interfaces()
            .any(|of| (of.class(), of.subclass(), of.protocol()) == (0xff, 0x42, 0x01));
        #[cfg(windows)]
        let driver = device.driver().unwrap_or("nenhum").to_owned();
        #[cfg(not(windows))]
        let driver = "-";
        println!(
            "{:04x}:{:04x} controlador: {driver}, interfaces: {}, ADB: {adb}",
            device.vendor_id(),
            device.product_id(),
            device.interfaces().count()
        );
    }
    Ok(())
}

fn connect(key: &AdbKey) -> Result<Phone<Link>> {
    let phones = platform_usb::phones()?;
    let [phone] = phones.as_slice() else {
        return Err(format!("{} telefones com ADB", phones.len()).into());
    };
    let started = Instant::now();
    let link = phone.open().map_err(|error| format!("{error:?}"))?;
    let phone = Phone::connect(link, key, Patience::default(), Box::new(|| true))
        .map_err(|fault| format!("{fault:?}"))?;
    let info = phone.info();
    println!(
        "ligado em {:.1} s: {} {}, Android {}, correções {}, outros utilizadores: {:?}",
        started.elapsed().as_secs_f64(),
        info.manufacturer,
        info.model,
        info.android_version,
        info.security_patch,
        info.other_users
    );
    Ok(phone)
}

/// A lista completa do produto, da qual só saem os ficheiros do teste. Os outros contam-se.
fn list(phone: &mut Phone<Link>) -> Result<Vec<PlanItem>> {
    let started = Instant::now();
    let (mut ours, mut others, mut refused) = (Vec::new(), 0u32, 0u32);
    phone
        .list(&mut |found| {
            if found.path.starts_with(FOLDER) {
                ours.push(PlanItem {
                    plan_item_id: Id::random(),
                    path: found.path,
                    size_bytes: found.size_bytes,
                    modified_at_ms: found.modified_at_ms,
                    group_id: None,
                    rejected: found.rejected,
                });
            } else {
                others += 1;
                refused += u32::from(found.rejected.is_some());
            }
            Ok(())
        })
        .map_err(|stop| format!("{stop:?}"))?;
    println!(
        "lista em {:.1} s: {} do teste, {others} outros, {refused} destes recusados",
        started.elapsed().as_secs_f64(),
        ours.len()
    );
    Ok(ours)
}

fn big(phone: &mut Phone<Link>) -> Result<PlanItem> {
    let path = format!("{FOLDER}grande.bin");
    let found = list(phone)?.into_iter().find(|item| item.path == path);
    Ok(found.ok_or("falta o ficheiro grande")?)
}

/// Liga quando o telefone voltar, e diz porque ainda não ligou.
fn reconnect(key: &AdbKey) -> Result<Phone<Link>> {
    let started = Instant::now();
    let mut said = String::new();
    loop {
        match connect(key) {
            Ok(phone) => return Ok(phone),
            Err(error) if started.elapsed() > PERSON => return Err(error),
            Err(error) => {
                if error.to_string() != said {
                    said = error.to_string();
                    println!("à espera: {said}");
                }
                sleep(Duration::from_secs(1));
            }
        }
    }
}

/// Se o telefone sai mesmo do USB: um erro com o cabo posto não é um corte.
fn unplugged() -> Result<bool> {
    let started = Instant::now();
    while started.elapsed() < GONE {
        if platform_usb::phones()?.is_empty() {
            return Ok(true);
        }
        sleep(Duration::from_millis(50));
    }
    Ok(false)
}

/// Lê o ficheiro grande. Devolve o resultado, os bytes, e há quanto tempo não chegava nada quando acabou.
fn read(
    phone: &mut Phone<Link>,
    item: &PlanItem,
) -> (std::result::Result<String, ReadStop>, u64, Duration) {
    let (mut hasher, mut size) = (Sha256::new(), 0u64);
    let started = Instant::now();
    let mut last = started;
    let result = phone.read(item, &mut |bytes| {
        hasher.update(bytes);
        size += bytes.len() as u64;
        last = Instant::now();
        Ok(())
    });
    let silent = last.elapsed();
    let seconds = started.elapsed().as_secs_f64();
    println!(
        "{size} bytes em {seconds:.1} s, {:.1} MiB/s",
        size as f64 / 1_048_576.0 / seconds
    );
    let result = result.map(|()| hex::encode(hasher.finalize()));
    (result, size, silent)
}

/// C5: de cada vez, espera pelo telefone, começa a ler, e quem está ao pé tira o cabo.
fn cable(key: &AdbKey, times: u32) -> Result<()> {
    let mut item = None;
    for turn in 1..=times {
        let mut phone = reconnect(key)?;
        // A lista demora: basta a da primeira vez.
        let item = match &mut item {
            Some(item) => item,
            none => none.insert(big(&mut phone)?),
        };
        println!("falta o corte {turn} de {times}: conte até três e TIRE O CABO");
        std::io::stdout().flush()?;
        let (result, size, silent) = read(&mut phone, item);
        let stop = result.err().ok_or("acabou com sucesso: o cabo não saiu")?;
        if stop != ReadStop::Phone(Fault::Lost) || size == 0 || !unplugged()? {
            return Err(format!("não foi um corte a meio: {stop:?}, {size} bytes").into());
        }
        println!(
            "corte notado {:.1} s depois dos últimos bytes. Volte a pôr o cabo.",
            silent.as_secs_f64()
        );
        if silent >= NOTICED {
            return Err("demorou demais a notar".into());
        }
    }
    // E no fim volta a funcionar, sem reiniciar nada.
    reconnect(key)?;
    println!("{times} em {times}, e voltou a ligar");
    Ok(())
}

fn run(arguments: &[String]) -> Result<()> {
    let arguments: Vec<_> = arguments.iter().map(String::as_str).collect();
    let (seed, what) = match arguments[..] {
        ["ver"] => return see(),
        [seed, ref what @ ..] => (seed, what),
        [] => return Err(USAGE.into()),
    };
    let seed = hex::decode(fs::read_to_string(seed)?.trim())?;
    let seed = seed.try_into().map_err(|_| "a semente tem 32 bytes")?;
    let key = AdbKey::from_seed(seed).ok_or("sem chave")?;
    match *what {
        ["ligar"] => drop(connect(&key)?),
        ["listar", expected] => {
            let wanted = fs::read_to_string(expected)?;
            let wanted: BTreeSet<_> = wanted.lines().map(str::to_owned).collect();
            let folder = format!("{FOLDER}lista/");
            let found: BTreeSet<_> = list(&mut connect(&key)?)?
                .into_iter()
                .filter(|item| item.rejected.is_none())
                .filter_map(|item| Some(item.path.strip_prefix(&folder)?.to_owned()))
                .collect();
            let missing = wanted.difference(&found).count();
            let extra = found.difference(&wanted).count();
            println!(
                "{} encontrados, {missing} em falta, {extra} a mais",
                found.len()
            );
            if missing + extra > 0 || wanted.is_empty() {
                return Err("a lista não é igual".into());
            }
        }
        ["ler", wanted] => {
            let mut phone = connect(&key)?;
            let item = big(&mut phone)?;
            if read(&mut phone, &item)
                .0
                .map_err(|stop| format!("{stop:?}"))?
                != wanted.trim()
            {
                return Err("o SHA-256 não é o mesmo".into());
            }
            println!("SHA-256 igual");
        }
        // O que o produto pergunta ao sistema: só quantos bytes vieram, e em quanto tempo.
        ["perguntas"] => {
            let mut phone = connect(&key)?;
            for path in QUESTIONS {
                let item = PlanItem {
                    plan_item_id: Id::random(),
                    path: path.to_owned(),
                    size_bytes: 0,
                    modified_at_ms: None,
                    group_id: None,
                    rejected: None,
                };
                let (started, mut size) = (Instant::now(), 0);
                let result = phone.read(&item, &mut |bytes| {
                    size += bytes.len();
                    Ok(())
                });
                let seconds = started.elapsed().as_secs_f64();
                println!("{path}: {result:?}, {size} bytes em {seconds:.1} s");
            }
        }
        ["cabo", times] => cable(&key, times.parse()?)?,
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args().skip(1).collect();
    match run(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ERRO: {error}");
            ExitCode::FAILURE
        }
    }
}
