//! Corre o leitor em Wasmtime, com as opções e os limites do produto, e mede-o. Código descartável.
//!
//! ocr-runner medir    <guest.wasm> <opções> <det> <rec> <alfabeto> <pasta> <saida.jsonl>
//! ocr-runner importa  <guest.wasm>
//! ocr-runner estragar <guest.wasm> <opções> <det> <rec> <alfabeto> <pasta> <quantas>

#![forbid(unsafe_code)]

use std::{
    error::Error,
    fs,
    io::Write,
    path::Path,
    process::Command,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use wasmtime::{Caller, Config, Engine, Extern, Linker, Module, ResourceLimiter, Store, Trap};

type Res<T> = Result<T, Box<dyn Error>>;

#[derive(Clone, Copy)]
struct Limites {
    memoria: usize,
    instrucoes: u64,
    tempo: Duration,
}

/// 512 MiB: o limite do conversor de imagens. O tempo é folgado, para se medir mesmo o que não cumpre.
const LIMITES: Limites = Limites { memoria: 512 << 20, instrucoes: 2_000_000_000_000, tempo: Duration::from_secs(300) };

struct Estado {
    fontes: Vec<Arc<Vec<u8>>>,
    saida: Vec<u8>,
    limite: usize,
    memoria: usize,
    recusou: bool,
}

impl ResourceLimiter for Estado {
    fn memory_growing(&mut self, _: usize, pedida: usize, _: Option<usize>) -> wasmtime::Result<bool> {
        if pedida > self.limite {
            self.recusou = true;
            return Ok(false);
        }
        self.memoria = self.memoria.max(pedida);
        Ok(true)
    }
    fn table_growing(&mut self, _: usize, pedida: usize, _: Option<usize>) -> wasmtime::Result<bool> {
        Ok(pedida <= 10_000)
    }
}

struct Leitor {
    engine: Engine,
    module: Module,
    linker: Linker<Estado>,
}

struct Corrida {
    /// `Err` com a razão.
    fim: Result<(), String>,
    saida: Vec<u8>,
    segundos: f64,
    memoria: usize,
    instrucoes: u64,
}

fn dentro(dados: &mut [u8], ptr: u32, len: u32) -> wasmtime::Result<&mut [u8]> {
    let inicio = ptr as usize;
    dados.get_mut(inicio..inicio + len as usize).ok_or_else(|| wasmtime::Error::msg("fora da memória"))
}

impl Leitor {
    fn novo(wasm: &[u8]) -> Res<Self> {
        let mut config = Config::new();
        config.consume_fuel(true).epoch_interruption(true).max_wasm_stack(1 << 20);
        let engine = Engine::new(&config)?;
        let module = Module::new(&engine, wasm)?;
        let mut linker = Linker::new(&engine);
        linker.func_wrap("fs", "size", |c: Caller<'_, Estado>, id: u32| {
            c.data().fontes.get(id as usize).map_or(-1, |f| f.len() as i64)
        })?;
        linker.func_wrap("fs", "read_at", |mut c: Caller<'_, Estado>, id: u32, off: i64, ptr: u32, len: u32| {
            let Some(Extern::Memory(m)) = c.get_export("memory") else { return Err(wasmtime::Error::msg("sem memória")) };
            let (dados, estado) = m.data_and_store_mut(&mut c);
            let destino = dentro(dados, ptr, len)?;
            let origem = estado.fontes.get(id as usize).zip(usize::try_from(off).ok());
            Ok(match origem.and_then(|(f, off)| f.get(off..off.checked_add(destino.len())?)) {
                Some(bytes) => {
                    destino.copy_from_slice(bytes);
                    0_i32
                }
                None => 1,
            })
        })?;
        linker.func_wrap("fs", "emit", |mut c: Caller<'_, Estado>, ptr: u32, len: u32| {
            let Some(Extern::Memory(m)) = c.get_export("memory") else { return Err(wasmtime::Error::msg("sem memória")) };
            let (dados, estado) = m.data_and_store_mut(&mut c);
            let bloco = dentro(dados, ptr, len)?;
            if estado.saida.len() + bloco.len() > 1 << 20 {
                return Err(wasmtime::Error::msg("saída grande de mais"));
            }
            estado.saida.extend_from_slice(bloco);
            Ok(())
        })?;
        let relogio = engine.clone();
        thread::spawn(move || {
            loop {
                thread::sleep(Duration::from_millis(10));
                relogio.increment_epoch();
            }
        });
        Ok(Self { engine, module, linker })
    }

    /// Cada imagem tem memória nova, e lê os modelos outra vez.
    fn correr(&self, fontes: Vec<Arc<Vec<u8>>>, limites: Limites) -> Res<Corrida> {
        let inicio = Instant::now();
        let estado = Estado { fontes, saida: Vec::new(), limite: limites.memoria, memoria: 0, recusou: false };
        let mut store = Store::new(&self.engine, estado);
        store.limiter(|e| e);
        store.set_fuel(limites.instrucoes)?;
        store.set_epoch_deadline((limites.tempo.as_millis() / 10).max(1) as u64);
        let fim = self
            .linker
            .instantiate(&mut store, &self.module)
            .and_then(|i| i.get_typed_func::<(i32, i32), i32>(&mut store, "main"))
            .and_then(|f| f.call(&mut store, (0, 0)));
        let instrucoes = limites.instrucoes - store.get_fuel()?;
        let segundos = inicio.elapsed().as_secs_f64();
        let e = store.into_data();
        let fim = match fim {
            Ok(0) => Ok(()),
            Ok(n) => Err(format!("saiu com {n}")),
            Err(erro) => Err(match erro.downcast_ref::<Trap>() {
                Some(Trap::OutOfFuel) => "instruções".into(),
                Some(Trap::Interrupt) => "tempo".into(),
                _ if e.recusou => "memória".into(),
                Some(t) => format!("trap: {t}"),
                None => format!("{erro}"),
            }),
        };
        Ok(Corrida { fim, saida: e.saida, segundos, memoria: e.memoria, instrucoes })
    }
}

#[derive(Deserialize)]
struct Manifesto {
    imagens: Vec<Ficha>,
}

#[derive(Deserialize)]
struct Ficha {
    ficheiro: String,
    grupo: String,
    sha256: String,
}

#[derive(Serialize)]
struct Medida {
    ficheiro: String,
    grupo: String,
    segundos: f64,
    processador: f64,
    memoria: usize,
    instrucoes: u64,
    carga: String,
    erro: Option<String>,
    saida: String,
}

fn carga() -> String {
    let saida = Command::new("sysctl").args(["-n", "vm.loadavg"]).output();
    saida.map(|s| String::from_utf8_lossy(&s.stdout).trim().to_owned()).unwrap_or_default()
}

/// Segundos de processador deste processo: com a máquina ocupada, são eles que dizem o custo.
fn processador() -> f64 {
    let pid = std::process::id().to_string();
    let saida = Command::new("ps").args(["-o", "time=", "-p", &pid]).output();
    let texto = saida.map(|s| String::from_utf8_lossy(&s.stdout).trim().to_owned()).unwrap_or_default();
    texto.split(':').fold(0.0, |t, p| t * 60.0 + p.parse::<f64>().unwrap_or(f64::NAN))
}

fn ler(caminho: &str) -> Res<Arc<Vec<u8>>> {
    Ok(Arc::new(fs::read(caminho).map_err(|e| format!("{caminho}: {e}"))?))
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [comando, wasm, resto @ ..] = args.as_slice() else { return Err("falta o comando".into()) };
    let compilar = Instant::now();
    let leitor = Leitor::novo(&fs::read(wasm)?)?;
    eprintln!("compilado em {:.1} s", compilar.elapsed().as_secs_f64());
    if comando == "importa" {
        for i in leitor.module.imports() {
            println!("{}.{}", i.module(), i.name());
        }
        return Ok(());
    }
    let [opcoes, det, rec, alfabeto, pasta, ultimo] = resto else { return Err("faltam argumentos".into()) };
    let modelos = [Arc::new(opcoes.clone().into_bytes()), ler(det)?, ler(rec)?, ler(alfabeto)?];
    let fontes = |imagem: Vec<u8>| [Arc::new(imagem)].into_iter().chain(modelos.clone()).collect::<Vec<_>>();
    let manifesto: Manifesto = serde_json::from_slice(&fs::read(Path::new(pasta).join("manifesto.json"))?)?;
    let abrir = |f: &Ficha| -> Res<Vec<u8>> {
        let bytes = fs::read(Path::new(pasta).join(&f.ficheiro))?;
        let hash: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        if hash == f.sha256 { Ok(bytes) } else { Err(format!("{} mudou", f.ficheiro).into()) }
    };
    match comando.as_str() {
        "medir" => {
            let mut saida = fs::File::create(ultimo)?;
            for ficha in &manifesto.imagens {
                let imagem = abrir(ficha)?;
                let (antes, cpu) = (carga(), processador());
                let c = leitor.correr(fontes(imagem), LIMITES)?;
                let cpu = processador() - cpu;
                let medida = Medida {
                    ficheiro: ficha.ficheiro.clone(),
                    grupo: ficha.grupo.clone(),
                    segundos: c.segundos,
                    processador: cpu,
                    memoria: c.memoria,
                    instrucoes: c.instrucoes,
                    carga: antes,
                    erro: c.fim.err(),
                    saida: String::from_utf8_lossy(&c.saida).into_owned(),
                };
                writeln!(saida, "{}", serde_json::to_string(&medida)?)?;
            }
            Ok(())
        }
        "estragar" => estragar(&leitor, &manifesto, abrir, fontes, ultimo.parse()?),
        _ => Err("comando desconhecido".into()),
    }
}

/// Entradas truncadas, alteradas e ao acaso, e cada um dos limites. Depois de cada falha, o anfitrião tem
/// de continuar a ler bem uma imagem boa: confirma-se de 100 em 100, e depois de cada limite.
fn estragar(
    leitor: &Leitor,
    manifesto: &Manifesto,
    abrir: impl Fn(&Ficha) -> Res<Vec<u8>>,
    fontes: impl Fn(Vec<u8>) -> Vec<Arc<Vec<u8>>>,
    quantas: usize,
) -> Res<()> {
    let boa = abrir(manifesto.imagens.iter().find(|i| i.grupo == "captura").ok_or("sem capturas")?)?;
    let certa = leitor.correr(fontes(boa.clone()), LIMITES)?;
    certa.fim.clone()?;
    let confirmar = || -> Res<()> {
        let c = leitor.correr(fontes(boa.clone()), LIMITES)?;
        if c.fim.is_ok() && c.saida == certa.saida { Ok(()) } else { Err("o anfitrião deixou de ler bem".into()) }
    };
    let curtas = [
        ("memória", Limites { memoria: 64 << 20, ..LIMITES }),
        ("instruções", Limites { instrucoes: 100_000_000, ..LIMITES }),
        ("tempo", Limites { tempo: Duration::from_millis(100), ..LIMITES }),
    ];
    for (razao, limites) in curtas {
        let c = leitor.correr(fontes(boa.clone()), limites)?;
        println!("limite de {razao}: {:?}", c.fim);
        if c.fim != Err(razao.to_owned()) {
            return Err(format!("esperava-se {razao}").into());
        }
        confirmar()?;
    }
    // As mais pequenas, para o teste não levar horas.
    let mut sementes: Vec<Vec<u8>> = manifesto.imagens.iter().map(&abrir).collect::<Res<_>>()?;
    sementes.sort_by_key(Vec::len);
    sementes.truncate(12);
    let mut x = 0x9e37_79b9_7f4a_7c15_u64;
    let mut sorteio = move |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n.max(1) as u64) as usize
    };
    let mut contas = std::collections::BTreeMap::<String, usize>::new();
    let mut pior = 0.0_f64;
    for n in 0..quantas {
        let mut bytes = sementes[sorteio(sementes.len())].clone();
        match n % 4 {
            0 => bytes.truncate(sorteio(bytes.len())),
            1 => (0..1 + sorteio(20)).for_each(|_| {
                let i = sorteio(bytes.len());
                bytes[i] = sorteio(256) as u8;
            }),
            // Só o princípio: medidas, tabelas e cabeçalhos.
            2 => (0..1 + sorteio(6)).for_each(|_| {
                let i = sorteio(bytes.len().min(700));
                bytes[i] = sorteio(256) as u8;
            }),
            _ => bytes = (0..sorteio(20_000)).map(|_| sorteio(256) as u8).collect(),
        }
        let c = leitor.correr(fontes(bytes), LIMITES)?;
        pior = pior.max(c.segundos);
        let como = match c.fim {
            Ok(()) => "leu-se na mesma".to_owned(),
            Err(razao) => format!("erro: {}", razao.lines().next().unwrap_or_default()),
        };
        *contas.entry(como).or_default() += 1;
        if n % 100 == 99 {
            confirmar()?;
        }
    }
    confirmar()?;
    println!("{quantas} entradas estragadas, a mais demorada em {pior:.1} s, o anfitrião continuou: {contas:#?}");
    Ok(())
}
