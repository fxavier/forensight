//! O que há para importar no ficheiro ou na pasta que a pessoa escolheu.
//!
//! Só lê atributos e listas de pastas: quem abre os ficheiros é o worker. O que não se pode importar
//! entra na mesma, com o motivo, para nunca ser omitido.

use std::{
    collections::HashMap,
    fs, io,
    path::{self, MAIN_SEPARATOR, Path, PathBuf},
};

use domain_acquisition::{HELPERS, database_name};
use protocol::{Id, PlanItem, ReasonCode, unix_ms};

use super::{device::Device, imports::new_id};
use crate::command::{CommandError, CommandErrorCode};

/// Máximo de itens de uma importação: o plano inteiro passa pela memória. Um telefone cheio dá centenas de
/// milhares.
const MAX_ITEMS: usize = 500_000;

pub(super) struct Source {
    pub path: String,
    pub name: String,
    pub items: Vec<PlanItem>,
    /// Só se vem de um telefone.
    pub device: Option<Device>,
}

/// Recusa o que não tenha nada que se possa importar.
pub(super) fn scan(path: &Path) -> Result<Source, CommandError> {
    let unusable = CommandErrorCode::SourceNotUsable;
    let text = path.to_str().ok_or(unusable)?;
    if !path.is_absolute() || !is_literal(path) {
        return Err(unusable.into());
    }
    let metadata = fs::symlink_metadata(path).map_err(|_| unusable)?;
    let items = if metadata.is_dir() {
        scan_folder(path, MAX_ITEMS)?
    } else {
        // Sem o que a acompanha, a uma base podem faltar as últimas alterações, e ninguém o veria.
        let mut items = vec![item(path)?];
        for helper in HELPERS {
            let helper = PathBuf::from(format!("{text}{helper}"));
            match fs::symlink_metadata(&helper) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                _ => items.push(item(&helper)?),
            }
        }
        group(&mut items)?;
        items
    };
    let chosen = if metadata.is_dir() { items.len() } else { 1 };
    if items
        .iter()
        .take(chosen)
        .all(|item| item.rejected.is_some())
    {
        return Err(unusable.into());
    }
    // A raiz de um disco não tem nome.
    let name = path.file_name().and_then(|name| name.to_str());
    Ok(Source {
        path: text.to_owned(),
        name: name.unwrap_or(text).to_owned(),
        items,
        device: None,
    })
}

/// Sem recursão: a profundidade é de quem fez a pasta. A ordem é sempre a mesma.
fn scan_folder(root: &Path, max: usize) -> Result<Vec<PlanItem>, CommandError> {
    let mut items = Vec::new();
    let mut pending = vec![root.to_owned()];
    while let Some(folder) = pending.pop() {
        let (mut paths, failure) = list(&folder, max);
        if let Some(error) = failure {
            items.push(rejected(&folder, true, ReasonCode::from(&error))?);
        }
        paths.sort_unstable();
        let first = items.len();
        let mut folders = Vec::new();
        for path in paths {
            let is_folder = fs::symlink_metadata(&path).is_ok_and(|found| found.is_dir());
            if !is_folder {
                items.push(item(&path)?);
            } else if path.to_str().is_some() && is_literal(&path) {
                folders.push(path);
            } else {
                items.push(rejected(&path, true, ReasonCode::InvalidPath)?);
            }
            if items.len() + folders.len() + pending.len() > max {
                return Err(CommandErrorCode::TooManyFiles.into());
            }
        }
        group(items.get_mut(first..).unwrap_or_default())?;
        pending.extend(folders.into_iter().rev());
    }
    Ok(items)
}

/// O que se conseguiu listar, e o erro que impediu o resto. Pára logo que passe de `max`.
fn list(folder: &Path, max: usize) -> (Vec<PathBuf>, Option<io::Error>) {
    let mut paths = Vec::new();
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => return (paths, Some(error)),
    };
    for entry in entries.take(max.saturating_add(1)) {
        match entry {
            Ok(entry) => paths.push(entry.path()),
            Err(error) => return (paths, Some(error)),
        }
    }
    (paths, None)
}

fn item(path: &Path) -> Result<PlanItem, CommandError> {
    let Some(text) = path.to_str().filter(|_| is_literal(path)) else {
        return rejected(path, false, ReasonCode::InvalidPath);
    };
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) => return rejected(path, false, ReasonCode::from(&error)),
    };
    // Um link não se segue: podia apontar para fora do que a pessoa escolheu.
    if !metadata.is_file() {
        return rejected(path, false, ReasonCode::SourceNotAFile);
    }
    Ok(PlanItem {
        plan_item_id: new_id()?,
        path: text.to_owned(),
        size_bytes: metadata.len(),
        modified_at_ms: metadata.modified().ok().and_then(unix_ms),
        group_id: None,
        rejected: None,
    })
}

fn rejected(path: &Path, folder: bool, reason: ReasonCode) -> Result<PlanItem, CommandError> {
    let mut text = path.to_string_lossy().into_owned();
    // Com a barra no fim vê-se que falta uma pasta inteira.
    if folder && !text.ends_with(MAIN_SEPARATOR) {
        text.push(MAIN_SEPARATOR);
    }
    Ok(PlanItem {
        plan_item_id: new_id()?,
        path: text,
        size_bytes: 0,
        modified_at_ms: None,
        group_id: None,
        rejected: Some(reason),
    })
}

/// Se o sistema abre este nome tal como está escrito. O Windows tira pontos e espaços do fim e troca
/// nomes como `NUL` por dispositivos: ler-se-ia outra coisa, com o nome desta.
fn is_literal(path: &Path) -> bool {
    path::absolute(path).is_ok_and(|absolute| absolute == path)
}

/// Junta as bases SQLite aos seus ficheiros auxiliares, que estão na mesma pasta.
pub(super) fn group(items: &mut [PlanItem]) -> Result<(), CommandError> {
    let mut members: HashMap<&str, Vec<usize>> = HashMap::new();
    for (index, item) in items.iter().enumerate() {
        // Dois nomes que não são texto podem escrever-se da mesma maneira.
        if item.rejected == Some(ReasonCode::InvalidPath) {
            continue;
        }
        members
            .entry(database_name(&item.path))
            .or_default()
            .push(index);
    }
    let groups: Vec<Vec<usize>> = members
        .into_values()
        .filter(|members| members.len() > 1)
        .collect();
    for members in groups {
        let id: Id = new_id()?;
        for index in members {
            if let Some(item) = items.get_mut(index) {
                item.group_id = Some(id);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(files: &[&str]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        for file in files {
            let path = folder.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file).unwrap();
        }
        folder
    }

    /// Caminho dentro da pasta, com `/`, e motivo da recusa.
    fn found(folder: &tempfile::TempDir) -> Vec<(String, Option<ReasonCode>)> {
        let items = scan(folder.path()).unwrap().items;
        let root = format!("{}{MAIN_SEPARATOR}", folder.path().display());
        items
            .into_iter()
            .map(|item| {
                let inside = item.path.strip_prefix(&root).unwrap();
                (inside.replace(MAIN_SEPARATOR, "/"), item.rejected)
            })
            .collect()
    }

    #[test]
    fn a_folder_gives_every_file_below_it_in_a_fixed_order() {
        let folder = folder(&["b/2", "b/1", "a", "c/d/e", "c.txt"]);
        let expected = ["a", "c.txt", "b/1", "b/2", "c/d/e"];
        assert_eq!(found(&folder), expected.map(|name| (name.to_owned(), None)));
        let source = scan(folder.path()).unwrap();
        assert_eq!(source.items[4].size_bytes, 5);
        assert!(source.items[4].modified_at_ms.is_some());
    }

    #[test]
    fn a_database_chosen_alone_brings_its_helpers() {
        let folder = folder(&["a.db", "a.db-wal", "a.db-journal", "b.db", "b.db2"]);
        let of = |name: &str| scan(&folder.path().join(name)).unwrap();
        let source = of("a.db");
        assert_eq!(source.name, "a.db");
        let ends = ["a.db", "a.db-wal", "a.db-journal"];
        assert_eq!(source.items.len(), ends.len());
        for (item, end) in source.items.iter().zip(ends) {
            assert!(item.path.ends_with(end), "{end}");
            assert!(item.group_id.is_some() && item.group_id == source.items[0].group_id);
        }
        let alone = of("b.db").items;
        assert_eq!((alone.len(), alone[0].group_id), (1, None));
        assert_eq!(of("a.db-wal").items.len(), 1);
    }

    /// IMP-001.
    #[test]
    fn a_database_is_grouped_with_its_own_helpers_only() {
        let folder = folder(&[
            "a.db",
            "a.db-wal",
            "a.db-shm",
            "a.db-journal",
            "b.db",
            "c.db-wal",
            "x/a.db",
            "x/a.db-wal",
        ]);
        let items = scan(folder.path()).unwrap().items;
        let groups: Vec<_> = items.iter().map(|item| item.group_id).collect();
        // Pela ordem: a.db, a.db-journal, a.db-shm, a.db-wal, b.db, c.db-wal, x/a.db, x/a.db-wal.
        assert!(groups[0].is_some());
        assert!(groups[1..4].iter().all(|group| *group == groups[0]));
        assert_eq!(groups[4..6], [None, None]);
        assert!(groups[6].is_some() && groups[6] == groups[7]);
        assert_ne!(groups[6], groups[0]);
    }

    #[test]
    fn a_source_with_nothing_to_import_is_refused() {
        let empty = tempfile::tempdir().unwrap();
        fs::create_dir(empty.path().join("vazia")).unwrap();
        for path in [empty.path(), Path::new("relativo")] {
            let refused = scan(path).err().map(|error| error.code);
            assert_eq!(refused, Some(CommandErrorCode::SourceNotUsable));
        }
    }

    #[test]
    fn there_is_a_limit_of_files() {
        let folder = folder(&["1", "2", "x/3"]);
        assert_eq!(scan_folder(folder.path(), 3).unwrap().len(), 3);
        let refused = scan_folder(folder.path(), 2).unwrap_err();
        assert_eq!(refused.code, CommandErrorCode::TooManyFiles);
    }

    #[cfg(unix)]
    #[test]
    fn links_and_folders_that_cannot_be_read_are_listed_with_the_reason() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let outside = folder(&["segredo"]);
        let folder = folder(&["a", "fechada/b"]);
        symlink(outside.path(), folder.path().join("pasta")).unwrap();
        symlink(outside.path().join("segredo"), folder.path().join("link")).unwrap();
        let closed = folder.path().join("fechada");
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
        let found = found(&folder);
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
        let expected = [
            ("a", None),
            ("link", Some(ReasonCode::SourceNotAFile)),
            ("pasta", Some(ReasonCode::SourceNotAFile)),
            ("fechada/", Some(ReasonCode::PermissionDenied)),
        ];
        let expected = expected.map(|(name, reason)| (name.to_owned(), reason));
        assert_eq!(found, expected);
    }

    // O macOS não deixa criar nomes que não sejam UTF-8.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_name_that_is_not_text_is_rejected() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

        let folder = folder(&["a"]);
        let name = |bytes| folder.path().join(OsStr::from_bytes(bytes));
        fs::write(name(b"f\xff"), "x").unwrap();
        fs::write(name(b"f\xfe"), "x").unwrap();
        fs::create_dir(name(b"p\xff")).unwrap();
        fs::write(name(b"p\xff").join("dentro"), "x").unwrap();
        let expected = [
            ("a", None),
            ("f\u{fffd}", Some(ReasonCode::InvalidPath)),
            ("f\u{fffd}", Some(ReasonCode::InvalidPath)),
            ("p\u{fffd}/", Some(ReasonCode::InvalidPath)),
        ];
        let expected = expected.map(|(name, reason)| (name.to_owned(), reason));
        assert_eq!(found(&folder), expected);
        let items = scan(folder.path()).unwrap().items;
        assert!(items.iter().all(|item| item.group_id.is_none()));
    }

    #[cfg(windows)]
    #[test]
    fn names_that_windows_would_change_are_not_literal() {
        for name in [r"C:\a\b.", r"C:\a\b ", r"C:\a\..\b"] {
            assert!(!is_literal(Path::new(name)), "{name}");
        }
        assert!(is_literal(Path::new(r"C:\a\b.txt")));
        // Só se conseguem criar com um caminho literal.
        let folder = folder(&["a"]);
        let odd = format!(r"\\?\{}\b.", folder.path().display());
        fs::write(&odd, "x").unwrap();
        let found = found(&folder);
        fs::remove_file(&odd).unwrap();
        let expected = [("a", None), ("b.", Some(ReasonCode::InvalidPath))];
        let expected = expected.map(|(name, reason)| (name.to_owned(), reason));
        assert_eq!(found, expected);
    }
}
