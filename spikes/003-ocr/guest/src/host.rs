//! As três funções do anfitrião: as mesmas de `crates/parsers/parser-api`, e mais nenhuma.

#[link(wasm_import_module = "fs")]
unsafe extern "C" {
    #[link_name = "size"]
    fn host_size(src: u32) -> i64;
    #[link_name = "read_at"]
    fn host_read_at(src: u32, off: i64, ptr: *mut u8, len: u32) -> i32;
    #[link_name = "emit"]
    fn host_emit(ptr: *const u8, len: u32);
}

pub fn fonte(id: u32) -> Result<Vec<u8>, String> {
    // SAFETY: sem ponteiros.
    let tamanho = usize::try_from(unsafe { host_size(id) }).map_err(|_| format!("falta a fonte {id}"))?;
    if tamanho > 100 << 20 {
        return Err(format!("a fonte {id} é grande de mais"));
    }
    let mut bytes = vec![0; tamanho];
    // SAFETY: ptr e len descrevem `bytes`, exclusivo durante a chamada; o anfitrião confirma os limites.
    match unsafe { host_read_at(id, 0, bytes.as_mut_ptr(), bytes.len() as u32) } {
        0 => Ok(bytes),
        _ => Err(format!("não se leu a fonte {id}")),
    }
}

pub fn emit(bloco: &[u8]) {
    // SAFETY: o anfitrião só lê o bloco, e só durante a chamada.
    unsafe { host_emit(bloco.as_ptr(), bloco.len() as u32) }
}
