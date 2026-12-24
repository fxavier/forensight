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
    // `rename` substituiria o destino; `hard_link` recusa-o, mas nem todos os volumes o têm.
    // ponytail: verificação seguida de `rename`; chega porque só o broker escreve no cofre.
    if to.try_exists()? {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)?;
    sync_parent(to)?;
    sync_parent(from)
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
