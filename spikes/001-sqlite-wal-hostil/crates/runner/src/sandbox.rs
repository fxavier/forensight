//! Executa o parser em Wasmtime. O host só expõe leitura, tamanho e saída.
use sqlite_evidence::ReadAt;
use std::rc::Rc;
use std::time::Duration;
use wasmtime::{Caller, Config, Engine, Extern, InstancePre, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};

pub const GUEST_MEMORY: usize = 64 << 20;
const TICK: Duration = Duration::from_millis(10);

pub type Src = Rc<dyn ReadAt>;
type Out<'a> = Box<dyn FnMut(&[u8]) -> Result<(), &'static str> + 'a>;

pub struct State {
    src: [Option<Src>; 2],
    out: Out<'static>,
    limits: StoreLimits,
    pub peak: usize,
    scratch: Vec<u8>,
}

pub struct Sandbox {
    engine: Engine,
    pre: InstancePre<State>,
}

impl Sandbox {
    pub fn new(wasm: &[u8]) -> wasmtime::Result<Self> {
        let mut c = Config::new();
        c.consume_fuel(true).epoch_interruption(true).max_wasm_stack(1 << 20);
        let engine = Engine::new(&c)?;
        let module = Module::new(&engine, wasm)?;
        let mut l: Linker<State> = Linker::new(&engine);
        l.func_wrap("fs", "size", |c: Caller<'_, State>, i: u32| -> i64 {
            c.data().src.get(i as usize).and_then(|s| s.as_ref()).and_then(|s| i64::try_from(s.size()).ok()).unwrap_or(-1)
        })?;
        l.func_wrap("fs", "read_at", |mut c: Caller<'_, State>, i: u32, off: i64, ptr: u32, len: u32| -> wasmtime::Result<i32> {
            let Some(Extern::Memory(m)) = c.get_export("memory") else { wasmtime::bail!("sem memória") };
            let (data, st) = m.data_and_store_mut(&mut c);
            let end = (ptr as usize).checked_add(len as usize);
            let Some(dst) = end.and_then(|e| data.get_mut(ptr as usize..e)) else { wasmtime::bail!("read_at fora da memória do guest") };
            let Some(Some(s)) = st.src.get(i as usize) else { return Ok(1) };
            Ok(i32::from(u64::try_from(off).ok().and_then(|o| s.read_at(o, dst).ok()).is_none()))
        })?;
        l.func_wrap("fs", "emit", |mut c: Caller<'_, State>, ptr: u32, len: u32| -> wasmtime::Result<()> {
            let Some(Extern::Memory(m)) = c.get_export("memory") else { wasmtime::bail!("sem memória") };
            let (data, st) = m.data_and_store_mut(&mut c);
            st.peak = st.peak.max(data.len());
            let end = (ptr as usize).checked_add(len as usize);
            let Some(b) = end.and_then(|e| data.get(ptr as usize..e)) else { wasmtime::bail!("emit fora da memória do guest") };
            st.scratch.clear();
            st.scratch.extend_from_slice(b);
            let State { out, scratch, .. } = st;
            out(scratch).map_err(wasmtime::Error::msg)
        })?;
        let pre = l.instantiate_pre(&module)?;
        // Relógio de interrupção: garante paragem mesmo que o combustível seja generoso.
        let e = engine.weak();
        std::thread::spawn(move || {
            while let Some(e) = e.upgrade() {
                e.increment_epoch();
                drop(e);
                std::thread::sleep(TICK);
            }
        });
        Ok(Sandbox { engine, pre })
    }

    /// Devolve o pico de memória linear do guest.
    pub fn run(&self, db: Src, wal: Option<Src>, steps: u64, fuel: u64, wall: Duration, out: Out<'static>) -> wasmtime::Result<usize> {
        let limits = StoreLimitsBuilder::new().memory_size(GUEST_MEMORY).instances(1).memories(1).tables(1).table_elements(10_000).trap_on_grow_failure(true).build();
        let mut st = Store::new(&self.engine, State { src: [Some(db), wal], out, limits, peak: 0, scratch: Vec::new() });
        st.limiter(|s| &mut s.limits);
        st.set_fuel(fuel)?;
        st.set_epoch_deadline((wall.as_millis() / TICK.as_millis()) as u64 + 1);
        let i = self.pre.instantiate(&mut st)?;
        i.get_typed_func::<u64, ()>(&mut st, "run")?.call(&mut st, steps)?;
        let end = i.get_memory(&mut st, "memory").map_or(0, |m| m.data_size(&st));
        Ok(end.max(st.data().peak))
    }
}
