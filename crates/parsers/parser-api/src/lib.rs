//! Ligação guest dos parsers. Única crate fora de `platform/` onde `unsafe` é permitido, com `SAFETY`
//! em cada bloco.
//!
//! Um parser não tem WASI: do exterior só existem o tamanho e os bytes das fontes, e a saída
//! (`docs/06-INTEGRATION-CONTRACTS.md`, secção 9).

use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicUsize, Ordering},
};

/// Acesso aleatório a bytes já autenticados.
pub trait ReadAt {
    fn size(&self) -> u64;
    /// Preenche `buf` por completo ou falha.
    fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<(), ReadError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadError;

impl ReadAt for [u8] {
    fn size(&self) -> u64 {
        self.len() as u64
    }
    fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<(), ReadError> {
        let start = usize::try_from(off).map_err(|_| ReadError)?;
        let end = start.checked_add(buf.len()).ok_or(ReadError)?;
        buf.copy_from_slice(self.get(start..end).ok_or(ReadError)?);
        Ok(())
    }
}

impl<T: ReadAt + ?Sized> ReadAt for &T {
    fn size(&self) -> u64 {
        (**self).size()
    }
    fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<(), ReadError> {
        (**self).read_at(off, buf)
    }
}

/// Uma fonte que o host abriu para este trabalho.
pub struct Source {
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    id: u32,
    size: u64,
}

impl Source {
    /// `None` quando o host não deu esta fonte.
    pub fn open(id: u32) -> Option<Self> {
        host::size(id).map(|size| Source { id, size })
    }
}

impl ReadAt for Source {
    fn size(&self) -> u64 {
        self.size
    }
    fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<(), ReadError> {
        host::read_at(self.id, off, buf)
    }
}

/// Entrega um bloco de saída ao host.
pub fn emit(block: &[u8]) {
    host::emit(block);
}

/// A memória do módulo, a contar quanto dela está a servir. O tamanho do módulo não chega: nunca diminui, e o que um
/// ficheiro libertou serve ao seguinte. Só conta num módulo que a declare com `#[global_allocator]`.
pub struct Counted;

static USED: AtomicUsize = AtomicUsize::new(0);

/// Quantos bytes estão a servir agora.
pub fn memory() -> usize {
    USED.load(Ordering::Relaxed)
}

// SAFETY: quem reserva e liberta é sempre o `System`, com os mesmos argumentos. Aqui só se conta.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        USED.fetch_add(layout.size(), Ordering::Relaxed);
        // SAFETY: o mesmo contrato de quem chama.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        USED.fetch_add(layout.size(), Ordering::Relaxed);
        // SAFETY: o mesmo contrato de quem chama.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        USED.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: `pointer` veio daqui, e daqui só sai o que o `System` deu.
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        USED.fetch_add(size, Ordering::Relaxed);
        USED.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: `pointer` veio daqui, e daqui só sai o que o `System` deu.
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[cfg(target_arch = "wasm32")]
mod host {
    use crate::ReadError;

    mod import {
        #[link(wasm_import_module = "fs")]
        unsafe extern "C" {
            pub fn size(src: u32) -> i64;
            pub fn read_at(src: u32, off: i64, ptr: *mut u8, len: u32) -> i32;
            pub fn emit(ptr: *const u8, len: u32);
        }
    }

    pub fn size(id: u32) -> Option<u64> {
        // SAFETY: sem ponteiros; devolve -1 quando a fonte não existe.
        u64::try_from(unsafe { import::size(id) }).ok()
    }

    pub fn read_at(id: u32, off: u64, buf: &mut [u8]) -> Result<(), ReadError> {
        let off = i64::try_from(off).map_err(|_| ReadError)?;
        // Em wasm32, `usize` tem 32 bits: o comprimento cabe sempre.
        // SAFETY: ptr e len descrevem `buf`, exclusivo durante a chamada; o host valida os limites.
        let failed = unsafe { import::read_at(id, off, buf.as_mut_ptr(), buf.len() as u32) };
        if failed == 0 { Ok(()) } else { Err(ReadError) }
    }

    pub fn emit(block: &[u8]) {
        // SAFETY: o host só lê o bloco, e só durante a chamada.
        unsafe { import::emit(block.as_ptr(), block.len() as u32) }
    }
}

/// Fora do WebAssembly não há host: os testes nativos chamam a biblioteca do parser.
#[cfg(not(target_arch = "wasm32"))]
mod host {
    use crate::ReadError;

    pub fn size(_id: u32) -> Option<u64> {
        None
    }
    pub fn read_at(_id: u32, _off: u64, _buf: &mut [u8]) -> Result<(), ReadError> {
        Err(ReadError)
    }
    pub fn emit(_block: &[u8]) {}
}
