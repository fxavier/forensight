//! Execução dos parsers em Wasmtime, com limites.
//!
//! Um parser lê bytes hostis. Só tem três funções: o tamanho de uma fonte, ler dela e entregar um
//! bloco (`docs/06-INTEGRATION-CONTRACTS.md`, secção 9). Não tem WASI, ficheiros, rede nem relógio.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use wasmtime::{
    Caller, Config, Engine, Extern, Linker, Memory, Module, ResourceLimiter, Store, Trap,
};

/// O leitor de SQLite, tal como foi compilado com este executável.
pub const SQLITE: &[u8] = include_bytes!(env!("PARSER_SQLITE"));
/// O leitor de property lists, de JSON e de XML.
pub const STRUCTURED_TEXT: &[u8] = include_bytes!(env!("PARSER_STRUCTURED_TEXT"));
/// O leitor do EXIF das imagens.
pub const EXIF: &[u8] = include_bytes!(env!("PARSER_EXIF"));
/// O conversor de imagens.
pub const IMAGE: &[u8] = include_bytes!(env!("PARSER_IMAGE"));
/// O que diz o formato de cada ficheiro.
pub const SIGNATURE: &[u8] = include_bytes!(env!("PARSER_SIGNATURE"));
/// O leitor do texto dos documentos, e da lista de um ZIP.
pub const DOCUMENTS: &[u8] = include_bytes!(env!("PARSER_DOCUMENTS"));

const TICK: Duration = Duration::from_millis(10);
/// Mais do que qualquer parser usa. Só serve para que um módulo não peça tabelas sem fim.
const MAX_TABLE: usize = 10_000;

/// Os bytes que o parser pode ler.
pub trait Source {
    fn size(&self) -> u64;
    /// Enche `buffer` a partir de `offset`. Só se pede o que está dentro do tamanho.
    ///
    /// # Errors
    /// Se não se puder ler: porque o que falta não é culpa do conteúdo, a análise pára, a não ser que o
    /// parser possa passar à frente e dizê-lo.
    fn read(&mut self, offset: u64, buffer: &mut [u8]) -> Result<(), ReadFailure>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadFailure {
    /// Não vale a pena continuar.
    Lost,
    /// Só falta isto: o parser que o diga.
    Skipped,
}

/// Pela ordem que o parser espera. `None` se uma delas não existir.
pub type Sources = Vec<Option<Box<dyn Source + Send>>>;
/// Recebe cada bloco. `false` para parar.
pub type Output = Box<dyn FnMut(&[u8]) -> bool + Send>;

/// O que um parser pode gastar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Bytes de memória.
    pub memory: usize,
    /// Instruções. É o limite que conta: dá sempre o mesmo resultado, seja qual for a máquina.
    pub instructions: u64,
    /// Tempo a correr, sem o que se espera por bytes ou por quem recebe a saída.
    pub time: Duration,
    /// Bytes de saída.
    pub output: u64,
}

impl Limits {
    /// Cresce com o tamanho das fontes, e com mais nada. Uma base normal gasta umas 100 instruções por
    /// byte. O parser tem o seu próprio limite, que chega primeiro e avisa sem perder o que já leu: numa
    /// base feita para isso, são umas 7 000 por byte. Aqui há o triplo, e tempo para uma máquina lenta.
    #[must_use]
    pub const fn for_input(bytes: u64) -> Self {
        Self {
            memory: 64 << 20,
            instructions: bytes.saturating_mul(20_000).saturating_add(100_000_000_000),
            time: Duration::from_secs(600_u64.saturating_add(bytes >> 17)),
            output: bytes.saturating_mul(4).saturating_add(256 << 20),
        }
    }

    /// Dizer o que são muitos ficheiros. De cada um lê-se só uma parte, por maior que seja: conta quantos
    /// são, e não o que somam. O pior que se fez para isto gasta 66 milhões de instruções e 8 ms, e um
    /// normal 160 mil; a sua linha ocupa uns 100 bytes. Aqui há mais de quinze vezes isso, e tempo para uma máquina
    /// lenta.
    #[must_use]
    pub const fn for_files(count: u64) -> Self {
        Self {
            memory: 64 << 20,
            instructions: count
                .saturating_mul(1_000_000_000)
                .saturating_add(10_000_000_000),
            time: Duration::from_secs(600_u64.saturating_add(count)),
            output: count.saturating_mul(1 << 10).saturating_add(1 << 20),
        }
    }

    /// Ler o texto de muitos documentos. O parser gasta de cada um só até um limite, por maior que seja, e di-lo:
    /// conta quantos são. O pior que se fez para isto gasta 14 mil milhões de instruções, 9 s numa máquina
    /// ocupada, 42 a 56 MiB de memória e 4,6 MiB de saída; um normal, uns milhões, 2 ms e
    /// 2 MiB. Aqui há três vezes as instruções, e quase o dobro da saída. Da memória sobra menos, mas o parser para
    /// quando tem 32 MiB a servir.
    #[must_use]
    pub const fn for_documents(count: u64) -> Self {
        Self {
            memory: 64 << 20,
            instructions: count
                .saturating_mul(50_000_000_000)
                .saturating_add(10_000_000_000),
            time: Duration::from_secs(600_u64.saturating_add(count.saturating_mul(30))),
            output: count.saturating_mul(8 << 20).saturating_add(1 << 20),
        }
    }

    /// Converter uma imagem. Aqui há quem espere: o tempo é curto, e a memória é a dos pontos de cor, que
    /// não se sabe pelo tamanho do ficheiro. As instruções chegam para uma fotografia de 108 milhões de pontos.
    #[must_use]
    pub const fn for_image() -> Self {
        Self {
            memory: 512 << 20,
            instructions: 200_000_000_000,
            time: Duration::from_secs(20),
            output: 16 << 20,
        }
    }

    /// Resumir uma imagem, para a comparar com outras: o mesmo que a converter, mas ninguém espera por ela, e uma
    /// máquina lenta não pode dar outro resultado. Só saem 8 bytes.
    #[must_use]
    pub const fn for_likeness() -> Self {
        Self {
            time: Duration::from_secs(300),
            output: 8,
            ..Self::for_image()
        }
    }
}

/// Porque um parser não chegou ao fim. O que já tinha entregue continua a servir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// Falhou, ou não cumpriu o contrato.
    Crashed,
    Memory,
    Instructions,
    Time,
    Output,
    /// Deixou de se poder ler a fonte.
    SourceLost,
    /// Quem recebe a saída já não a quer.
    Closed,
}

struct State {
    sources: Sources,
    output: Output,
    limits: Limits,
    written: u64,
    /// Porque o host parou o módulo. O erro do Wasmtime não o sabe dizer.
    stop: Option<Stop>,
    waiting: Arc<AtomicBool>,
}

impl State {
    fn stop(&mut self, stop: Stop) -> wasmtime::Error {
        self.stop = Some(stop);
        wasmtime::Error::msg("stopped by the host")
    }
}

impl ResourceLimiter for State {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired <= self.limits.memory {
            Ok(true)
        } else {
            Err(self.stop(Stop::Memory))
        }
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(desired <= MAX_TABLE)
    }

    fn instances(&self) -> usize {
        1
    }

    fn memories(&self) -> usize {
        1
    }

    fn tables(&self) -> usize {
        1
    }
}

/// Corre `module` até ao fim sobre `sources`, e entrega cada bloco a `output`.
///
/// # Errors
/// Se o módulo não chegar ao fim.
pub fn run(module: &[u8], sources: Sources, limits: Limits, output: Output) -> Result<(), Stop> {
    Compiled::new(module)?.run(sources, limits, output)
}

/// Um módulo pronto a correr mais do que uma vez: compilá-lo demora mais do que converter uma imagem.
pub struct Compiled {
    engine: Engine,
    module: Module,
}

impl Compiled {
    /// # Errors
    /// Se não for um módulo.
    pub fn new(module: &[u8]) -> Result<Self, Stop> {
        let mut config = Config::new();
        config
            .consume_fuel(true)
            .epoch_interruption(true)
            .max_wasm_stack(1 << 20);
        let engine = Engine::new(&config).map_err(|_| Stop::Crashed)?;
        let module = Module::new(&engine, module).map_err(|_| Stop::Crashed)?;
        Ok(Self { engine, module })
    }

    /// Como [`run`]. Cada vez tem memória nova: nada passa de uma para a outra.
    ///
    /// # Errors
    /// Se o módulo não chegar ao fim.
    pub fn run(&self, sources: Sources, limits: Limits, output: Output) -> Result<(), Stop> {
        counted(self, sources, limits, output, &mut 0)
    }
}

/// O mesmo, e diz as instruções que sobraram.
fn counted(
    Compiled { engine, module }: &Compiled,
    sources: Sources,
    limits: Limits,
    output: Output,
    left: &mut u64,
) -> Result<(), Stop> {
    let crashed = |_| Stop::Crashed;
    let mut linker = Linker::new(engine);
    link(&mut linker).map_err(crashed)?;

    let waiting = Arc::new(AtomicBool::new(false));
    let state = State {
        sources,
        output,
        limits,
        written: 0,
        stop: None,
        waiting: Arc::clone(&waiting),
    };
    let mut store = Store::new(engine, state);
    store.limiter(|state| state);
    store.set_fuel(limits.instructions).map_err(crashed)?;
    let ticks = limits.time.as_millis() / TICK.as_millis();
    store.set_epoch_deadline(u64::try_from(ticks).unwrap_or(u64::MAX).max(1));
    start_clock(engine.clone(), &waiting)?;
    drop(waiting);

    let result = linker
        .instantiate(&mut store, module)
        .and_then(|instance| instance.get_typed_func::<(i32, i32), i32>(&mut store, "main"))
        .and_then(|main| main.call(&mut store, (0, 0)));
    *left = store.get_fuel().unwrap_or(0);
    match result {
        Ok(0) => Ok(()),
        Ok(_) => Err(Stop::Crashed),
        Err(error) => {
            Err(store
                .data()
                .stop
                .unwrap_or_else(|| match error.downcast_ref::<Trap>() {
                    Some(Trap::OutOfFuel) => Stop::Instructions,
                    Some(Trap::Interrupt) => Stop::Time,
                    _ => Stop::Crashed,
                }))
        }
    }
}

/// O relógio que interrompe o módulo. Pára enquanto o host trabalha por ele, e acaba com quem tem `waiting`.
fn start_clock(engine: Engine, waiting: &Arc<AtomicBool>) -> Result<(), Stop> {
    let waiting = Arc::downgrade(waiting);
    let clock = thread::Builder::new().name("parser clock".to_owned());
    let clock = clock.spawn(move || {
        loop {
            thread::sleep(TICK);
            let Some(waiting) = waiting.upgrade() else {
                return;
            };
            if !waiting.load(Ordering::Relaxed) {
                engine.increment_epoch();
            }
        }
    });
    clock.map(|_| ()).map_err(|_| Stop::Crashed)
}

/// As três funções, e mais nenhuma. Tudo o que vem do módulo é confirmado aqui.
fn link(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    linker.func_wrap("fs", "size", |caller: Caller<'_, State>, id: u32| {
        let source = usize::try_from(id)
            .ok()
            .and_then(|id| caller.data().sources.get(id));
        let size = source.and_then(Option::as_ref).map(|source| source.size());
        size.and_then(|size| i64::try_from(size).ok()).unwrap_or(-1)
    })?;
    linker.func_wrap(
        "fs",
        "read_at",
        |mut caller: Caller<'_, State>, id: u32, offset: i64, pointer: u32, length: u32| {
            let memory = memory(&mut caller)?;
            let (data, state) = memory.data_and_store_mut(&mut caller);
            let Some(buffer) = slice(data, pointer, length) else {
                return Err(state.stop(Stop::Crashed));
            };
            let source = usize::try_from(id)
                .ok()
                .and_then(|id| state.sources.get_mut(id)?.as_mut());
            let (Some(source), Ok(offset)) = (source, u64::try_from(offset)) else {
                return Ok(1);
            };
            let end = offset.checked_add(u64::from(length));
            if end.is_none_or(|end| end > source.size()) {
                return Ok(1);
            }
            state.waiting.store(true, Ordering::Relaxed);
            let read = source.read(offset, buffer);
            state.waiting.store(false, Ordering::Relaxed);
            match read {
                Ok(()) => Ok(0_i32),
                Err(ReadFailure::Skipped) => Ok(1),
                Err(ReadFailure::Lost) => Err(state.stop(Stop::SourceLost)),
            }
        },
    )?;
    linker.func_wrap(
        "fs",
        "emit",
        |mut caller: Caller<'_, State>, pointer: u32, length: u32| {
            let memory = memory(&mut caller)?;
            let (data, state) = memory.data_and_store_mut(&mut caller);
            let Some(block) = slice(data, pointer, length) else {
                return Err(state.stop(Stop::Crashed));
            };
            state.written = state.written.saturating_add(u64::from(length));
            if state.written > state.limits.output {
                return Err(state.stop(Stop::Output));
            }
            state.waiting.store(true, Ordering::Relaxed);
            let wanted = (state.output)(block);
            state.waiting.store(false, Ordering::Relaxed);
            if wanted {
                Ok(())
            } else {
                Err(state.stop(Stop::Closed))
            }
        },
    )?;
    Ok(())
}

fn memory(caller: &mut Caller<'_, State>) -> wasmtime::Result<Memory> {
    match caller.get_export("memory") {
        Some(Extern::Memory(memory)) => Ok(memory),
        _ => Err(caller.data_mut().stop(Stop::Crashed)),
    }
}

/// `None` se não estiver toda na memória do módulo.
fn slice(data: &mut [u8], pointer: u32, length: u32) -> Option<&mut [u8]> {
    let start = usize::try_from(pointer).ok()?;
    let end = start.checked_add(usize::try_from(length).ok()?)?;
    data.get_mut(start..end)
}

/// Os documentos com que se experimenta o parser deles.
#[cfg(test)]
#[path = "../../parsers/documents/tests/documents/build.rs"]
#[allow(dead_code)]
mod build;

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    struct Bytes(&'static [u8]);

    impl Source for Bytes {
        fn size(&self) -> u64 {
            self.0.len() as u64
        }
        fn read(&mut self, offset: u64, buffer: &mut [u8]) -> Result<(), ReadFailure> {
            if self.0 == b"skip" {
                return Err(ReadFailure::Skipped);
            }
            if self.0 == b"lost" {
                return Err(ReadFailure::Lost);
            }
            let start = usize::try_from(offset).unwrap();
            buffer.copy_from_slice(&self.0[start..start + buffer.len()]);
            Ok(())
        }
    }

    const SMALL: Limits = Limits {
        memory: 4 << 16,
        instructions: 1_000_000,
        time: Duration::from_secs(60),
        output: 100,
    };

    /// Corre o corpo de um `main` escrito à mão, com uma página de memória.
    fn guest(body: &str, source: &'static [u8], limits: Limits) -> (Result<(), Stop>, Vec<u8>) {
        let module = wat::parse_str(format!(
            r#"(module
                (import "fs" "size" (func $size (param i32) (result i64)))
                (import "fs" "read_at" (func $read (param i32 i64 i32 i32) (result i32)))
                (import "fs" "emit" (func $emit (param i32 i32)))
                (memory (export "memory") 1)
                (func (export "main") (param i32 i32) (result i32) {body}))"#
        ))
        .unwrap();
        let written = Arc::new(Mutex::new(Vec::new()));
        let copy = Arc::clone(&written);
        let output = move |block: &[u8]| {
            copy.lock().unwrap().extend_from_slice(block);
            block != b"stop"
        };
        let sources: Sources = vec![Some(Box::new(Bytes(source)))];
        let result = run(&module, sources, limits, Box::new(output));
        let written = written.lock().unwrap().clone();
        (result, written)
    }

    #[test]
    fn a_guest_reads_and_writes_through_the_host() {
        let body = "(drop (call $read (i32.const 0) (i64.const 1) (i32.const 8) (i32.const 3)))
            (call $emit (i32.const 8) (i32.wrap_i64 (call $size (i32.const 0)))) (i32.const 0)";
        assert_eq!(guest(body, b"prova", SMALL), (Ok(()), b"rov\0\0".to_vec()));
    }

    /// Pedir o que não existe é um resultado para o parser, e não uma paragem.
    #[test]
    fn what_is_not_there_is_refused() {
        for read in [
            "(i32.const 1) (i64.const 0) (i32.const 0) (i32.const 1)",
            "(i32.const -1) (i64.const 0) (i32.const 0) (i32.const 1)",
            "(i32.const 0) (i64.const -1) (i32.const 0) (i32.const 1)",
            "(i32.const 0) (i64.const 5) (i32.const 0) (i32.const 1)",
            "(i32.const 0) (i64.const 9223372036854775807) (i32.const 0) (i32.const 1)",
        ] {
            // Dá zero, que é acabar bem, só se a leitura foi recusada e a memória não mudou.
            let body = format!(
                "(i32.or (i32.ne (call $read {read}) (i32.const 1)) (i32.load8_u (i32.const 0)))"
            );
            assert_eq!(guest(&body, b"prova", SMALL).0, Ok(()), "{read}");
        }
        // Uma fonte que não se conseguiu ler, e que se pode passar à frente.
        let skipped = "(i32.ne (i32.const 1)
            (call $read (i32.const 0) (i64.const 0) (i32.const 0) (i32.const 1)))";
        assert_eq!(guest(skipped, b"skip", SMALL).0, Ok(()));
        let missing = "(i32.wrap_i64 (i64.add (call $size (i32.const 7)) (i64.const 1)))";
        assert_eq!(guest(missing, b"", SMALL).0, Ok(()));
    }

    #[test]
    fn every_way_of_misbehaving_stops_the_guest() {
        let emit = |pointer: &str, length: &str| {
            format!("(call $emit (i32.const {pointer}) (i32.const {length})) (i32.const 0)")
        };
        let stop = "(i32.store (i32.const 0) (i32.const 0x706f7473))
            (call $emit (i32.const 0) (i32.const 4)) (i32.const 0)";
        let grow = "(drop (memory.grow (i32.const 9))) (i32.const 0)";
        let lost = "(call $read (i32.const 0) (i64.const 0) (i32.const 0) (i32.const 1))";
        let outside = "(call $read (i32.const 0) (i64.const 0) (i32.const 65535) (i32.const 2))";
        for (body, expected) in [
            ("unreachable".to_owned(), Stop::Crashed),
            ("(i32.const 1)".to_owned(), Stop::Crashed),
            (
                "(call 3 (i32.const 0) (i32.const 0))".to_owned(),
                Stop::Crashed,
            ),
            (
                "(loop $l (br $l)) (i32.const 0)".to_owned(),
                Stop::Instructions,
            ),
            (grow.to_owned(), Stop::Memory),
            (emit("0", "101"), Stop::Output),
            (emit("65535", "2"), Stop::Crashed),
            (emit("-1", "2"), Stop::Crashed),
            (outside.to_owned(), Stop::Crashed),
            (lost.to_owned(), Stop::SourceLost),
            (stop.to_owned(), Stop::Closed),
        ] {
            assert_eq!(guest(&body, b"lost", SMALL).0, Err(expected), "{body}");
        }
    }

    #[test]
    fn time_stops_a_guest_that_still_has_instructions_left() {
        let limits = Limits {
            instructions: u64::MAX,
            time: Duration::from_millis(50),
            ..SMALL
        };
        let forever = "(loop $l (br $l)) (i32.const 0)";
        assert_eq!(guest(forever, b"", limits).0, Err(Stop::Time));
    }

    /// Um disco lento, ou quem demora a guardar, não gasta o tempo do parser.
    #[test]
    fn waiting_for_the_host_does_not_count_as_time() {
        let module = wat::parse_str(
            r#"(module (import "fs" "emit" (func $emit (param i32 i32)))
                (memory (export "memory") 1)
                (func (export "main") (param i32 i32) (result i32)
                  (call $emit (i32.const 0) (i32.const 1)) (i32.const 0)))"#,
        );
        let limits = Limits {
            time: Duration::from_millis(100),
            ..SMALL
        };
        let slow = |_: &[u8]| {
            thread::sleep(Duration::from_millis(500));
            true
        };
        assert_eq!(
            run(&module.unwrap(), Vec::new(), limits, Box::new(slow)),
            Ok(())
        );
    }

    /// Um processo converte muitas imagens: a segunda não vê o que a primeira deixou, nem o que gastou.
    #[test]
    fn a_compiled_module_starts_afresh_each_time() {
        let module = wat::parse_str(
            r#"(module (import "fs" "emit" (func $emit (param i32 i32)))
                (memory (export "memory") 1)
                (func (export "main") (param i32 i32) (result i32)
                  (i32.store8 (i32.const 0) (i32.add (i32.load8_u (i32.const 0)) (i32.const 1)))
                  (call $emit (i32.const 0) (i32.const 1)) (i32.const 0)))"#,
        );
        let module = Compiled::new(&module.unwrap()).unwrap();
        let limits = Limits {
            instructions: 20,
            output: 1,
            ..SMALL
        };
        for _ in 0..3 {
            let first = |block: &[u8]| block == [1];
            assert_eq!(module.run(Vec::new(), limits, Box::new(first)), Ok(()));
        }
    }

    #[test]
    fn a_module_that_asks_for_anything_else_does_not_start() {
        for module in [
            r#"(module (import "wasi_snapshot_preview1" "proc_exit" (func (param i32))))"#,
            r#"(module (import "fs" "open" (func (param i32))))"#,
            "(module)",
        ] {
            let module = wat::parse_str(module).unwrap();
            let result = run(&module, Vec::new(), SMALL, Box::new(|_| true));
            assert_eq!(result, Err(Stop::Crashed));
        }
        assert_eq!(
            run(b"nada", Vec::new(), SMALL, Box::new(|_| true)),
            Err(Stop::Crashed)
        );
    }

    #[test]
    fn the_product_modules_import_only_the_three_functions() {
        for module in [SQLITE, STRUCTURED_TEXT, EXIF, IMAGE, SIGNATURE, DOCUMENTS] {
            let module = Module::new(&Engine::default(), module).unwrap();
            let mut imports: Vec<_> = module
                .imports()
                .map(|import| format!("{}.{}", import.module(), import.name()))
                .collect();
            imports.sort();
            assert_eq!(imports, ["fs.emit", "fs.read_at", "fs.size"]);
        }
        // Sem nenhuma fonte não há nada a dizer.
        let limits = Limits::for_input(0);
        assert_eq!(run(SQLITE, Vec::new(), limits, Box::new(|_| false)), Ok(()));
    }

    /// Medição, e não verificação: `FORENSIGHT_IMAGES` é uma pasta com imagens.
    #[test]
    #[ignore = "precisa de imagens"]
    fn measure_images() {
        use std::time::Instant;

        let folder = std::env::var_os("FORENSIGHT_IMAGES").unwrap();
        let started = Instant::now();
        let module = Compiled::new(IMAGE).unwrap();
        println!("compilar: {:?}", started.elapsed());
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let bytes: &'static [u8] = std::fs::read(&path).unwrap().leak();
            let written = Arc::new(Mutex::new(Vec::new()));
            let copy = Arc::clone(&written);
            let output = move |block: &[u8]| {
                copy.lock().unwrap().extend_from_slice(block);
                true
            };
            let (started, mut left) = (Instant::now(), 0);
            // Na fonte 1, o módulo resume a imagem em vez de a mostrar.
            let (limits, source): (_, Sources) =
                if std::env::var_os("FORENSIGHT_LIKENESS").is_some() {
                    let source: Sources = vec![None, Some(Box::new(Bytes(bytes)))];
                    (Limits::for_likeness(), source)
                } else {
                    (Limits::for_image(), vec![Some(Box::new(Bytes(bytes)))])
                };
            let result = counted(&module, source, limits, Box::new(output), &mut left);
            let written = written.lock().unwrap();
            println!(
                "{}: {result:?}, {} bytes, {:?}, {} instruções, saída {} {:?}",
                path.display(),
                bytes.len(),
                started.elapsed(),
                limits.instructions - left,
                written.len(),
                &written[..written.len().min(16)]
            );
        }
    }

    /// FILE-001: o ficheiro mais caro que se conhece cabe à larga na parte de cada um. Muitos juntos não param o
    /// trabalho.
    #[test]
    fn the_worst_file_fits_its_share_of_the_limits() {
        let mut pdf = b"%PDF-1.4\nxref\n0 1\ntrailer<<".to_vec();
        let end = b"\nstartxref\n9\n%%EOF";
        // Tudo o que se lê de um ficheiro, nem mais um byte: maior, só se lia o princípio e o fim.
        pdf.extend(b"/A 1".repeat(((192 << 10) - pdf.len() - end.len()) / 4));
        pdf.extend(end);
        let module = Compiled::new(SIGNATURE).unwrap();
        let limits = Limits::for_files(1);
        let sources: Sources = vec![Some(Box::new(Bytes(pdf.leak())))];
        let (started, mut left) = (std::time::Instant::now(), 0);
        let result = counted(&module, sources, limits, Box::new(|_| true), &mut left);
        assert_eq!(result, Ok(()));
        let spent = limits.instructions - left;
        println!("{spent} instruções, {:?}", started.elapsed());
        let share = Limits::for_files(2).instructions - limits.instructions;
        assert!(spent > 0 && spent * 4 < share, "{spent} de {share}");
    }

    /// Células sem nada, e mais do que o parser lê: para ele antes de o Wasmtime o parar, e diz que cortou.
    #[test]
    fn the_worst_document_fits_its_share_of_the_limits() {
        fit(crate::build::worst());
    }

    /// Pequenos, e percorridos muitas vezes.
    #[test]
    fn a_document_walked_again_fits_its_share_of_the_limits() {
        fit(crate::build::again());
    }

    #[test]
    fn a_pdf_walked_again_fits_its_share_of_the_limits() {
        fit(crate::build::again_pdf());
    }

    fn fit(files: Vec<(&'static str, Vec<u8>)>) {
        let module = Compiled::new(DOCUMENTS).unwrap();
        let limits = Limits::for_documents(1);
        let two = Limits::for_documents(2);
        let share = two.instructions - limits.instructions;
        for (name, bytes) in files {
            let sources: Sources = vec![Some(Box::new(Bytes(bytes.leak())))];
            let (started, mut left) = (std::time::Instant::now(), 0);
            let written = Arc::new(Mutex::new(0));
            let copy = Arc::clone(&written);
            let output = move |block: &[u8]| {
                *copy.lock().unwrap() += block.len() as u64;
                true
            };
            let result = counted(&module, sources, limits, Box::new(output), &mut left);
            assert_eq!(result, Ok(()), "{name}");
            let (spent, written) = (limits.instructions - left, *written.lock().unwrap());
            println!(
                "{name}: {spent} instruções, saem {written} bytes, {:?}",
                started.elapsed()
            );
            assert!(spent > 0 && spent * 3 < share, "{name}: {spent} de {share}");
            assert!(written < two.output - limits.output, "{name}: {written}");
        }
    }

    /// A memória de um módulo não diminui: um ficheiro que a encheu não pode fazer cair os que vêm depois.
    #[test]
    fn heavy_documents_one_after_the_other_fit_in_the_memory() {
        let module = Compiled::new(DOCUMENTS).unwrap();
        // Com estas fontes, umas enchem a memória até quase ao limite, e as outras passam dele.
        let heavy: Vec<&'static [u8]> = [8, 11, 12, 16, 64]
            .map(|count| &*crate::build::kept_fonts(count).leak())
            .into();
        for first in &heavy {
            let order = [first, &heavy[1], first, &heavy[3]];
            let sources = order.map(|bytes| Some(Box::new(Bytes(bytes)) as Box<_>));
            let limits = Limits::for_documents(4);
            let result = module.run(sources.into(), limits, Box::new(|_| true));
            assert_eq!(result, Ok(()));
        }
    }

    /// Medição, e não verificação: `FORENSIGHT_FILES` é uma pasta com ficheiros por identificar. Cada um vai
    /// sozinho, para se saber quanto gasta o pior; o que se gasta sem nenhum desconta-se.
    #[test]
    #[ignore = "precisa de ficheiros"]
    fn measure_files() {
        measure(SIGNATURE, Limits::for_files(1));
    }

    /// O mesmo, para o texto dos documentos.
    #[test]
    #[ignore = "precisa de ficheiros"]
    fn measure_documents() {
        println!("{} bytes de módulo", DOCUMENTS.len());
        measure(DOCUMENTS, Limits::for_documents(1));
    }

    fn measure(module: &[u8], limits: Limits) {
        let module = Compiled::new(module).unwrap();
        let spent = |sources: Sources| {
            let written = Arc::new(Mutex::new(0));
            let copy = Arc::clone(&written);
            let output = move |block: &[u8]| {
                *copy.lock().unwrap() += block.len();
                true
            };
            let mut left = 0;
            let started = std::time::Instant::now();
            let result = counted(&module, sources, limits, Box::new(output), &mut left);
            assert_eq!(result, Ok(()));
            let written = *written.lock().unwrap();
            (limits.instructions - left, written, started.elapsed())
        };
        let (alone, header, _) = spent(Vec::new());
        println!("sem ficheiros: {alone} instruções, saem {header} bytes");
        let folder = std::env::var_os("FORENSIGHT_FILES").unwrap();
        let mut found = Vec::new();
        // A menor memória, em MiB, com que chega ao fim.
        let memory = |path: &std::path::Path| {
            let bytes: &'static [u8] = std::fs::read(path).unwrap().leak();
            (1..=limits.memory >> 20).find(|size| {
                let limits = Limits {
                    memory: size << 20,
                    ..limits
                };
                let sources: Sources = vec![Some(Box::new(Bytes(bytes)))];
                module.run(sources, limits, Box::new(|_| true)).is_ok()
            })
        };
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let bytes: &'static [u8] = std::fs::read(&path).unwrap().leak();
            let (instructions, written, took) = spent(vec![Some(Box::new(Bytes(bytes)))]);
            found.push((instructions - alone, written - header, took, path));
        }
        found.sort_unstable();
        let whole: u64 = found.iter().map(|(instructions, ..)| instructions).sum();
        println!("em média, {} instruções", whole / found.len() as u64);
        for (instructions, written, took, path) in found.iter().rev().take(20) {
            let name = path.file_name().unwrap().display();
            println!(
                "{name}: {instructions} instruções, {took:?}, saem {written} bytes, {:?} MiB",
                memory(path)
            );
        }
    }

    /// Medição, e não verificação: `FORENSIGHT_DATABASES` é uma pasta com bases SQLite, cada uma com o
    /// seu `-wal` e o seu `-journal` se os tiver.
    #[test]
    #[ignore = "precisa de bases grandes e demora"]
    fn measure_databases() {
        use std::{fs::File, io::Read as _, io::Seek as _, io::SeekFrom, time::Instant};

        struct Disk(File, u64);
        impl Source for Disk {
            fn size(&self) -> u64 {
                self.1
            }
            fn read(&mut self, offset: u64, buffer: &mut [u8]) -> Result<(), ReadFailure> {
                self.0.seek(SeekFrom::Start(offset)).unwrap();
                self.0.read_exact(buffer).map_err(|_| ReadFailure::Lost)
            }
        }

        let folder = std::env::var_os("FORENSIGHT_DATABASES").unwrap();
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            if name.ends_with("-wal") || name.ends_with("-journal") {
                continue;
            }
            let open = |path: &std::path::Path| {
                let file = File::open(path).ok()?;
                let size = file.metadata().unwrap().len();
                Some((Box::new(Disk(file, size)) as Box<dyn Source + Send>, size))
            };
            let beside = |suffix| open(&path.with_file_name(format!("{name}{suffix}")));
            let (wal, journal) = (beside("-wal"), beside("-journal"));
            let (database, size) = open(&path).unwrap();
            let beside = [wal, journal];
            let size = size + beside.iter().flatten().map(|(_, size)| size).sum::<u64>();
            let limits = Limits::for_input(size);
            let written = Arc::new(Mutex::new(0));
            let copy = Arc::clone(&written);
            let output = move |block: &[u8]| {
                *copy.lock().unwrap() += block.len();
                true
            };
            let mut left = 0;
            let started = Instant::now();
            let result = counted(
                &Compiled::new(SQLITE).unwrap(),
                std::iter::once(Some(database))
                    .chain(beside.map(|file| file.map(|(file, _)| file)))
                    .collect(),
                limits,
                Box::new(output),
                &mut left,
            );
            println!(
                "{name}: {result:?}, {size} bytes, {:?}, {} de {} instruções, saíram {} de {}",
                started.elapsed(),
                limits.instructions - left,
                limits.instructions,
                written.lock().unwrap(),
                limits.output
            );
        }
    }
}
