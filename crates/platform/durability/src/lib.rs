//! Escrita durável por SO. `unsafe` permitido, com `SAFETY` em cada bloco.
//!
//! O conteúdo de um ficheiro fica durável com [`std::fs::File::sync_all`]; aqui está o que falta:
//! os nomes, que vivem na pasta.

use std::{fs, io, path::Path};

/// Cria a pasta e as que faltarem acima dela, e torna os nomes delas duráveis.
///
/// # Errors
/// Se alguma não puder ser criada.
pub fn create_dir_all(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        create_dir_all(parent)?;
    }
    match fs::create_dir(path) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
        _ => sync_parent(path),
    }
}

/// Torna durável o nome de um ficheiro acabado de criar ou de apagar.
///
/// No Windows não faz nada: o NTFS regista os nomes no seu próprio journal, e não há forma
/// documentada de esvaziar uma pasta.
///
/// # Errors
/// Se a pasta não puder ser aberta ou esvaziada.
pub fn sync_parent(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    if let Some(parent) = path.parent() {
        fs::File::open(parent)?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Entrega ao disco o que se escreveu num ficheiro, sem esperar que ele esvazie a sua própria memória.
///
/// Só fica durável depois de um [`fs::File::sync_all`] a seguir, de qualquer ficheiro do mesmo volume: assim, muitos
/// ficheiros esperam uma vez só. Onde não há esta diferença, espera já.
///
/// # Errors
/// Se a escrita falhar.
#[cfg(target_os = "macos")]
pub fn hand_over(file: &fs::File) -> io::Result<()> {
    use std::os::fd::AsRawFd as _;
    loop {
        // SAFETY: o descritor é de um ficheiro aberto, emprestado durante a chamada.
        if unsafe { libc::fsync(file.as_raw_fd()) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// # Errors
/// Se a escrita falhar.
#[cfg(windows)]
pub fn hand_over(file: &fs::File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle as _;
    use windows_sys::{
        Wdk::Storage::FileSystem::NtFlushBuffersFileEx,
        Win32::{
            Foundation::{
                RtlNtStatusToDosError, STATUS_INVALID_DEVICE_REQUEST, STATUS_INVALID_PARAMETER,
                STATUS_NOT_IMPLEMENTED, STATUS_NOT_SUPPORTED, STATUS_SUCCESS,
            },
            System::IO::IO_STATUS_BLOCK,
        },
    };
    /// De `ntifs.h`: conteúdo e metadados, sem mandar o disco esvaziar a memória dele.
    const FLUSH_FLAGS_NO_SYNC: u32 = 2;
    let mut status = IO_STATUS_BLOCK::default();
    // SAFETY: o ficheiro está aberto durante a chamada e é síncrono, por isso nada escreve em `status`, que é desta
    // função, depois de ela devolver. Não há parâmetros.
    let done = unsafe {
        NtFlushBuffersFileEx(
            file.as_raw_handle(),
            FLUSH_FLAGS_NO_SYNC,
            std::ptr::null(),
            0,
            &raw mut status,
        )
    };
    match done {
        STATUS_SUCCESS => Ok(()),
        // Este volume não o sabe fazer. Outro erro não se repete: à segunda, podia parecer que correu bem.
        STATUS_INVALID_DEVICE_REQUEST
        | STATUS_INVALID_PARAMETER
        | STATUS_NOT_IMPLEMENTED
        | STATUS_NOT_SUPPORTED => file.sync_all(),
        // SAFETY: só traduz um número.
        error => Err(io::Error::from_raw_os_error(
            unsafe { RtlNtStatusToDosError(error) }.cast_signed(),
        )),
    }
}

/// # Errors
/// Se a escrita falhar.
#[cfg(not(any(target_os = "macos", windows)))]
pub fn hand_over(file: &fs::File) -> io::Result<()> {
    file.sync_all()
}

/// O mesmo que [`hand_over`], para os nomes que há numa pasta. No Windows não faz nada, como [`sync_parent`].
///
/// # Errors
/// Se a pasta não puder ser aberta ou esvaziada.
pub fn hand_over_folder(folder: &Path) -> io::Result<()> {
    #[cfg(unix)]
    hand_over(&fs::File::open(folder)?)?;
    #[cfg(not(unix))]
    let _ = folder;
    Ok(())
}

/// Os bytes que este utilizador ainda pode escrever no volume desta pasta.
///
/// # Errors
/// Se a pasta não existir ou o sistema não o disser.
#[cfg(unix)]
pub fn free_space(folder: &Path) -> io::Result<u64> {
    // No macOS, o `statvfs` conta os blocos em 32 bits.
    #[cfg(target_vendor = "apple")]
    use libc::statfs as query;
    #[cfg(not(target_vendor = "apple"))]
    use libc::statvfs as query;
    use std::{ffi::CString, mem::MaybeUninit, os::unix::ffi::OsStrExt as _};
    let folder = CString::new(folder.as_os_str().as_bytes())?;
    let mut space = MaybeUninit::<query>::uninit();
    // SAFETY: o caminho acaba em zero e `space` tem o tamanho certo; os dois vivem durante a chamada.
    if unsafe { query(folder.as_ptr(), space.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a chamada correu bem, e por isso preencheu-o.
    let space = unsafe { space.assume_init() };
    #[cfg(target_vendor = "apple")]
    let block = space.f_bsize;
    #[cfg(not(target_vendor = "apple"))]
    let block = space.f_frsize;
    #[allow(
        clippy::useless_conversion,
        clippy::unnecessary_cast,
        reason = "o tamanho destes números muda de sistema para sistema"
    )]
    Ok((space.f_bavail as u64).saturating_mul(block as u64))
}

/// # Errors
/// Se a pasta não existir ou o sistema não o disser.
#[cfg(windows)]
pub fn free_space(folder: &Path) -> io::Result<u64> {
    use std::{os::windows::ffi::OsStrExt as _, ptr::null_mut};
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut folder: Vec<u16> = fs::canonicalize(folder)?
        .as_os_str()
        .encode_wide()
        .collect();
    folder.push(0);
    let mut free = 0;
    // SAFETY: o caminho acaba em zero, e ele e `free` vivem durante a chamada. Os outros dois são opcionais.
    if unsafe { GetDiskFreeSpaceExW(folder.as_ptr(), &raw mut free, null_mut(), null_mut()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(free)
}

/// Apaga um ficheiro que pode já não existir.
///
/// # Errors
/// Se ele pode ter ficado: também quando a pasta desapareceu, como a de uma pen que se tirou.
pub fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                && path.parent().is_some_and(Path::is_dir) =>
        {
            Ok(())
        }
        done => done,
    }
}

/// Move um ficheiro dentro do mesmo volume, de forma atómica e durável. Nunca substitui o destino.
///
/// # Errors
/// [`io::ErrorKind::AlreadyExists`] se o destino existir; outros se a mudança falhar.
#[cfg(unix)]
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    rename_new(from, to)?;
    sync_parent(to)?;
    sync_parent(from)
}

/// Como [`move_new`], mas em Unix só fica durável com [`hand_over_folder`] das duas pastas e um
/// [`fs::File::sync_all`] a seguir.
///
/// # Errors
/// Os mesmos.
#[cfg(unix)]
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    // `rename` substituiria o destino; `hard_link` recusa-o, mas nem todos os volumes o têm.
    // ponytail: verificação seguida de `rename`; chega porque só o broker escreve no cofre.
    if to.try_exists()? {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

/// No Windows, a própria mudança já espera.
///
/// # Errors
/// Os de [`move_new`].
#[cfg(windows)]
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    move_new(from, to)
}

/// Move um ficheiro dentro do mesmo volume, de forma atómica e durável. Nunca substitui o destino.
///
/// # Errors
/// [`io::ErrorKind::AlreadyExists`] se o destino existir; outros se a mudança falhar.
#[cfg(windows)]
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};

    // A forma absoluta e literal aceita caminhos com mais de 260 caracteres.
    let wide = |path: &Path| -> io::Result<Vec<u16>> {
        let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let path = fs::canonicalize(parent)?.join(name);
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        wide.push(0);
        Ok(wide)
    };
    let (from, to) = (wide(from)?, wide(to)?);
    // SAFETY: os dois ponteiros são de vetores vivos durante a chamada e terminados em zero.
    // Sem MOVEFILE_REPLACE_EXISTING, um destino existente faz falhar a chamada.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_removed_file_is_only_gone_if_its_folder_is_still_there() {
        let folder = tempfile::tempdir().unwrap();
        let pen = folder.path().join("pen");
        fs::create_dir(&pen).unwrap();
        let file = pen.join("a");
        fs::write(&file, "x").unwrap();
        remove(&file).unwrap();
        assert!(!file.exists());
        remove(&file).unwrap();
        fs::remove_dir(&pen).unwrap();
        assert!(remove(&file).is_err());
    }

    #[test]
    fn a_folder_says_how_much_still_fits() {
        let folder = tempfile::tempdir().unwrap();
        assert!(free_space(folder.path()).unwrap() > 0);
        assert!(free_space(&folder.path().join("missing")).is_err());
    }

    #[test]
    fn a_move_never_replaces_what_is_already_there() {
        let folder = tempfile::tempdir().unwrap();
        let deep = folder.path().join("a/b/c");
        create_dir_all(&deep).unwrap();
        create_dir_all(&deep).unwrap();
        let (from, to) = (folder.path().join("from"), deep.join("to"));
        fs::write(&from, "novo").unwrap();
        move_new(&from, &to).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"novo");
        assert!(!from.exists());

        fs::write(&from, "outro").unwrap();
        let error = move_new(&from, &to).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&to).unwrap(), b"novo");
        assert_eq!(fs::read(&from).unwrap(), b"outro");
    }
}
