//! Único código próprio com `unsafe`: as três funções importadas do host.
//! O guest não tem WASI, por isso não existe filesystem, rede, relógio nem ambiente.
use sqlite_evidence::{Limits, ReadAt, ReadError, analyze, wire::Encoder};

#[link(wasm_import_module = "fs")]
unsafe extern "C" {
    fn size(src: u32) -> i64;
    fn read_at(src: u32, off: i64, ptr: *mut u8, len: u32) -> i32;
    fn emit(ptr: *const u8, len: u32);
}

struct Host(u32, u64);
impl ReadAt for Host {
    fn size(&self) -> u64 {
        self.1
    }
    fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<(), ReadError> {
        // SAFETY: ptr/len descrevem `buf`, exclusivo durante a chamada; o host valida os limites.
        let r = unsafe { read_at(self.0, off as i64, buf.as_mut_ptr(), buf.len() as u32) };
        if r == 0 { Ok(()) } else { Err(ReadError) }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn run(max_steps: u64) {
    // SAFETY: sem ponteiros; devolve -1 quando a origem não existe.
    let open = |i| u64::try_from(unsafe { size(i) }).ok().map(|n| Host(i, n));
    let Some(db) = open(0) else { return };
    let wal = open(1);
    // SAFETY: o bloco é só lido pelo host durante a chamada.
    let mut enc = Encoder::new(|b: &[u8]| unsafe { emit(b.as_ptr(), b.len() as u32) });
    analyze(&db, wal.as_ref(), Limits { max_steps, ..Limits::default() }, &mut enc);
    enc.finish();
}
