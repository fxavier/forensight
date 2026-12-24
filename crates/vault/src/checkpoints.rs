//! Os checkpoints que o broker já assinou, em `<caso>/checkpoints/<posição>`.
//!
//! Servem para não assinar uma posição anterior. Não estão cifrados: só levam um hash e uma
//! assinatura. Quem controla a máquina pode apagá-los; contra isso só vale uma cópia fora dela.

use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    path::PathBuf,
};

use platform_durability::{create_dir_all, move_new};
use protocol::Id;

use crate::{Vault, VaultError};

/// O que ainda está a ser escrito. Como tudo o que não seja um número, não conta.
const UNFINISHED: &str = "tmp";

impl Vault {
    /// Posição e conteúdo do checkpoint mais avançado de um caso.
    ///
    /// # Errors
    /// Se o disco falhar.
    pub fn last_checkpoint(&self, case_id: Id) -> Result<Option<(i64, Vec<u8>)>, VaultError> {
        let folder = self.checkpoints(case_id);
        let entries = match fs::read_dir(&folder) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            entries => entries?,
        };
        let mut last = None;
        for entry in entries {
            let name = entry?.file_name();
            let seq = name.to_str().and_then(|name| name.parse::<i64>().ok());
            // `+7` e `007` não são nomes que se tenham escrito aqui.
            last = last.max(seq.filter(|seq| *seq.to_string() == *name));
        }
        let Some(seq) = last else {
            return Ok(None);
        };
        Ok(Some((seq, fs::read(folder.join(seq.to_string()))?)))
    }

    /// Guarda um checkpoint. Só devolve depois de ele resistir a uma falha de energia.
    ///
    /// # Errors
    /// Se já houver um com esta posição ou se o disco falhar.
    pub fn store_checkpoint(
        &self,
        case_id: Id,
        seq: i64,
        content: &[u8],
    ) -> Result<(), VaultError> {
        let folder = self.checkpoints(case_id);
        create_dir_all(&folder)?;
        let unfinished = folder.join(UNFINISHED);
        let mut file = File::create(&unfinished)?;
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);
        Ok(move_new(&unfinished, &folder.join(seq.to_string()))?)
    }

    fn checkpoints(&self, case_id: Id) -> PathBuf {
        self.case(case_id).join("checkpoints")
    }
}
