//! O ficheiro de um pacote a ser escrito, na pasta que a pessoa escolheu.

use std::{
    collections::VecDeque,
    fs::File,
    io::{self, ErrorKind},
    mem,
    path::PathBuf,
};

use package_format::{PackageWriter, object_name};
use protocol::{ExpectedObject, Id, PackageFile};
use zeroize::Zeroizing;

use crate::ingest::report;

/// Um pacote por acabar. Largá-lo apaga o ficheiro: um pacote incompleto não serve a ninguém, e em
/// claro teria evidência.
pub(crate) struct Package {
    path: PathBuf,
    /// `None` depois de acabar.
    writer: Option<PackageWriter<File>>,
    /// Os que faltam começar, antes dos objetos.
    files: VecDeque<PackageFile>,
}

impl Package {
    /// Devolve também o código, se for cifrado.
    ///
    /// # Errors
    /// Se já houver um ficheiro com esse nome ou se o disco falhar.
    pub(crate) fn create(
        path: PathBuf,
        sealed: bool,
        files: Vec<PackageFile>,
    ) -> io::Result<(Self, Option<Zeroizing<String>>)> {
        let file = File::create_new(&path)?;
        let mut package = Self {
            path,
            writer: None,
            files: files.into(),
        };
        // Daqui em diante, um erro apaga o ficheiro.
        let (writer, code) = if sealed {
            let (writer, code) = PackageWriter::sealed(file)?;
            (writer, Some(code))
        } else {
            (PackageWriter::clear(file), None)
        };
        package.writer = Some(writer);
        Ok((package, code))
    }

    fn writer(&mut self) -> io::Result<&mut PackageWriter<File>> {
        self.writer.as_mut().ok_or_else(invalid)
    }

    /// Junta conteúdo aos ficheiros declarados, passando ao seguinte quando um fica cheio.
    pub(crate) fn add(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            let mut missing = self.writer()?.missing();
            if missing == 0 {
                let next = self.files.pop_front().ok_or_else(invalid)?;
                self.writer()?.start(&next.name, next.size_bytes)?;
                missing = next.size_bytes;
            }
            let length = usize::try_from(missing).map_or(bytes.len(), |left| left.min(bytes.len()));
            let (now, later) = bytes.split_at(length);
            self.writer()?.write(now)?;
            bytes = later;
        }
        Ok(())
    }

    /// Se os ficheiros declarados estão completos: a seguir só vêm objetos.
    pub(crate) fn is_ready(&self) -> bool {
        self.files.is_empty()
            && self
                .writer
                .as_ref()
                .is_some_and(|writer| writer.missing() == 0)
    }

    pub(crate) fn start(&mut self, object: &ExpectedObject) -> io::Result<()> {
        let name = object_name(&String::from(object.object_id)).ok_or_else(invalid)?;
        self.writer()?.start(&name, object.size_bytes)
    }

    pub(crate) fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.writer()?.write(bytes)
    }

    /// Torna o pacote durável e devolve o tamanho do ficheiro.
    pub(crate) fn finish(&mut self) -> io::Result<u64> {
        let done = self
            .writer
            .take()
            .ok_or_else(invalid)?
            .finish()
            .and_then(|file| {
                file.sync_all()?;
                // Podem tirar a pen a seguir.
                platform_durability::sync_parent(&self.path)?;
                Ok(file.metadata()?.len())
            });
        if done.is_ok() {
            self.path.clear();
        }
        done
    }

    /// Apaga o ficheiro, se não acabou. Devolve se ele pode ter ficado.
    pub(crate) fn discard(&mut self) -> bool {
        // No Windows, um ficheiro aberto não se apaga.
        self.writer = None;
        let path = mem::take(&mut self.path);
        if path.as_os_str().is_empty() {
            return false;
        }
        let removed = platform_durability::remove(&path);
        if let Err(error) = removed {
            report(&error.into());
            return true;
        }
        false
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        self.discard();
    }
}

fn invalid() -> io::Error {
    ErrorKind::InvalidInput.into()
}

/// Um pacote à espera dos objetos, e a quem pertence.
pub(crate) struct Draft {
    pub(crate) id: Id,
    pub(crate) case_id: Id,
    pub(crate) vault_key: Zeroizing<[u8; 32]>,
    pub(crate) package: Package,
}
