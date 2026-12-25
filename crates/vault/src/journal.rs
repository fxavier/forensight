//! Selagem de um objeto, passo a passo, com um journal que sobrevive a uma interrupção.
//!
//! Em `<caso>/`, ao lado da `case.db`:
//! - `staging/<objeto>`: o que ainda está a ser escrito;
//! - `objects/<aa>/<objeto>`: objetos completos, que nunca mais se escrevem;
//! - `journal/<objeto>`: uma linha com a [`Entry`] e outra por cada passo concluído. Existe
//!   até a aplicação confirmar que registou o resultado na `case.db`.
//!
//! O journal não está cifrado: só leva identificadores. O hash e o nome do ficheiro ficam de fora,
//! porque permitiriam reconhecer ficheiros conhecidos sem abrir o caso.

use std::{
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
};

use platform_durability::{create_dir_all, move_new, sync_parent};
use protocol::Id;
use serde::{Deserialize, Serialize};

use crate::{
    VaultError,
    object::{Digest, ObjectReader, ObjectWriter, read_object},
};

/// A que pertence um objeto por selar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    pub case_id: Id,
    pub session_id: Id,
    pub plan_item_id: Id,
    pub object_id: Id,
}

/// Último passo concluído.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Escrita começada. O que há em `staging` pode estar incompleto.
    Staging,
    /// Conteúdo completo e durável, ainda por mudar de pasta.
    Hashed,
    /// No sítio definitivo.
    Moved,
    /// Falhou a verificação. Fica onde está, para exame.
    Quarantined,
}

impl State {
    const fn line(self) -> &'static str {
        match self {
            Self::Staging => "STAGING",
            Self::Hashed => "HASHED",
            Self::Moved => "MOVED",
            Self::Quarantined => "QUARANTINED",
        }
    }

    fn parse(line: &str) -> Option<Self> {
        [Self::Staging, Self::Hashed, Self::Moved, Self::Quarantined]
            .into_iter()
            .find(|state| state.line() == line)
    }
}

/// O que se apurou de um objeto que ficou por confirmar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pending {
    /// A escrita não chegou ao fim: não há objeto.
    Interrupted,
    /// Completo e verificado: só falta a aplicação registá-lo.
    Ready(Digest),
    /// Alterado, incompleto ou desaparecido.
    Quarantined,
}

/// Os ficheiros do cofre, na pasta que tem uma pasta por caso.
#[derive(Debug, Clone)]
pub struct Vault {
    cases: PathBuf,
    /// Recebe o nome de cada passo concluído. Só os testes o usam, para pararem os processos ali.
    step: fn(&'static str),
}

impl Vault {
    #[must_use]
    pub const fn new(cases: PathBuf) -> Self {
        Self::observed(cases, |_| {})
    }

    /// Com `step` avisado de cada passo, por esta ordem: `JOURNAL`, `STAGING`, `WRITTEN`, `HASHED`,
    /// `PLACED`, `MOVED`, `VERIFIED`, `COMMITTING` e `COMMITTED`.
    #[must_use]
    pub const fn observed(cases: PathBuf, step: fn(&'static str)) -> Self {
        Self { cases, step }
    }

    /// Começa um objeto. Depois disto há sempre rasto dele no journal.
    ///
    /// # Errors
    /// Se já existir ou se o disco falhar.
    pub fn stage(&self, entry: Entry, vault_key: &[u8; 32]) -> Result<Staged, VaultError> {
        let paths = self.paths(&entry);
        for path in [&paths.journal, &paths.staging] {
            create_dir_all(path.parent().ok_or(VaultError::Internal)?)?;
        }
        let mut first = serde_json::to_string(&entry).map_err(|_| VaultError::Internal)?;
        first.push('\n');
        first.push_str(State::Staging.line());
        first.push('\n');
        let mut journal = File::create_new(&paths.journal)?;
        journal.write_all(first.as_bytes())?;
        journal.sync_all()?;
        sync_parent(&paths.journal)?;
        (self.step)("JOURNAL");
        let staging = File::create_new(&paths.staging)?;
        let writer = match ObjectWriter::new(staging, vault_key, entry.object_id) {
            Ok(writer) => writer,
            Err(error) => {
                paths.abandon()?;
                return Err(error);
            }
        };
        (self.step)("STAGING");
        Ok(Staged {
            writer,
            entry,
            paths,
            step: self.step,
        })
    }

    /// Objetos de um caso com o journal aberto. O segundo valor conta os registos ilegíveis. Um
    /// cortado antes do fim da primeira linha, e sem objeto nenhum, apaga-se: não chegou a começar.
    ///
    /// # Errors
    /// Se a pasta não puder ser lida.
    pub fn open_entries(&self, case_id: Id) -> Result<(Vec<(Entry, State)>, usize), VaultError> {
        self.sweep(case_id);
        let folder = self.cases.join(String::from(case_id)).join("journal");
        let files = match fs::read_dir(folder) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok((Vec::new(), 0)),
            files => files?,
        };
        let (mut entries, mut unreadable) = (Vec::new(), 0_usize);
        for file in files {
            let file = file?;
            let text = fs::read(file.path())?;
            if !text.contains(&b'\n') && self.never_started(case_id, &file.file_name())? {
                close(&file.path())?;
                continue;
            }
            match read_journal(&text) {
                // O nome e o conteúdo têm de concordar, ou os caminhos seriam de outro objeto.
                Some((entry, state))
                    if entry.case_id == case_id
                        && file.file_name() == *String::from(entry.object_id) =>
                {
                    entries.push((entry, state));
                }
                _ => unreadable = unreadable.saturating_add(1),
            }
        }
        entries.sort_by_key(|(entry, _)| String::from(entry.object_id));
        Ok((entries, unreadable))
    }

    /// Continua a selagem interrompida e verifica o resultado. `read` recebe os bytes já relidos.
    ///
    /// # Errors
    /// Se o disco falhar. Nesse caso nada mudou, e pode repetir-se.
    pub fn resume(
        &self,
        (entry, state): (Entry, State),
        vault_key: &[u8; 32],
        read: &mut dyn FnMut(u64),
    ) -> Result<Pending, VaultError> {
        let paths = self.paths(&entry);
        match state {
            State::Staging => return Ok(Pending::Interrupted),
            State::Quarantined => return Ok(Pending::Quarantined),
            State::Hashed => {
                // A mudança pode ter acontecido sem chegar ao journal.
                if !paths.object.try_exists()? && paths.staging.try_exists()? {
                    paths.move_to_objects()?;
                }
                (self.step)("PLACED");
                record(&paths.journal, State::Moved)?;
                (self.step)("MOVED");
            }
            State::Moved => {}
        }
        match verify(&paths.object, entry.object_id, vault_key, &mut |bytes| {
            read(bytes);
            Ok(())
        }) {
            Ok(digest) => {
                (self.step)("VERIFIED");
                Ok(Pending::Ready(digest))
            }
            Err(error) if is_loss(&error) => {
                record(&paths.journal, State::Quarantined)?;
                Ok(Pending::Quarantined)
            }
            Err(error) => Err(error),
        }
    }

    /// Relê, decifra e volta a calcular o hash de um objeto selado. `read` recebe os bytes já
    /// relidos, e pára a leitura se devolver um erro.
    ///
    /// # Errors
    /// [`VaultError::Integrity`] se tiver sido alterado; [`VaultError::Io`] se não puder ser lido;
    /// e os de `read`.
    pub fn verify(
        &self,
        case_id: Id,
        object_id: Id,
        vault_key: &[u8; 32],
        read: &mut dyn FnMut(u64) -> Result<(), VaultError>,
    ) -> Result<Digest, VaultError> {
        let path = object_path(&self.case(case_id), object_id);
        verify(&path, object_id, vault_key, read)
    }

    /// Como [`Vault::verify`], mas entrega o conteúdo a `sink`, em segmentos já autenticados. Só
    /// está completo se devolver sem erro.
    ///
    /// # Errors
    /// Os mesmos.
    pub fn read(
        &self,
        case_id: Id,
        object_id: Id,
        vault_key: &[u8; 32],
        sink: impl FnMut(&[u8]) -> Result<(), VaultError>,
    ) -> Result<Digest, VaultError> {
        let path = object_path(&self.case(case_id), object_id);
        read_object(File::open(path)?, vault_key, object_id, sink)
    }

    /// Abre um objeto para o ler aos pedaços, por qualquer ordem.
    ///
    /// # Errors
    /// Os de [`ObjectReader::new`], e se o objeto não existir.
    pub fn open(
        &self,
        case_id: Id,
        object_id: Id,
        vault_key: &[u8; 32],
    ) -> Result<ObjectReader<File>, VaultError> {
        let path = object_path(&self.case(case_id), object_id);
        ObjectReader::new(File::open(path)?, vault_key, object_id)
    }

    /// Fecha o journal de um objeto cujo resultado já está na `case.db`. Pode repetir-se.
    /// Não toca nos bytes, mesmo que estejam incompletos.
    ///
    /// # Errors
    /// Se o disco falhar.
    pub fn commit(&self, case_id: Id, object_id: Id) -> Result<(), VaultError> {
        (self.step)("COMMITTING");
        close(&journal_path(&self.case(case_id), object_id))?;
        (self.step)("COMMITTED");
        Ok(())
    }

    /// Um ficheiro sem nome, que desaparece quando se fecha, no disco dos casos: é o que tem espaço. Quem o
    /// pede só lá escreve cifrado.
    ///
    /// # Errors
    /// Se o disco falhar.
    pub fn scratch(&self, case_id: Id) -> Result<File, VaultError> {
        let folder = self.case(case_id).join("staging");
        create_dir_all(&folder)?;
        Ok(tempfile::tempfile_in(folder)?)
    }

    /// Apaga o que [`Vault::scratch`] deixou se a energia faltou. Os que estão em uso não se apagam: em Unix
    /// já não têm nome, e o Windows recusa. O que não sair agora fica para a próxima vez.
    fn sweep(&self, case_id: Id) {
        let folder = self.case(case_id).join("staging");
        for file in fs::read_dir(folder).into_iter().flatten().flatten() {
            // O nome que o `tempfile` dá. O de um objeto nunca tem um ponto.
            if file.file_name().to_string_lossy().starts_with(".tmp") {
                let _ = fs::remove_file(file.path());
            }
        }
    }

    /// Bytes que um objeto ocupa, onde quer que esteja. Zero se não existir.
    #[must_use]
    pub fn stored_size(&self, entry: &Entry) -> u64 {
        let paths = self.paths(entry);
        let found = fs::metadata(paths.object).or_else(|_| fs::metadata(paths.staging));
        found.map_or(0, |found| found.len())
    }

    /// Se não há bytes de um objeto com o nome deste journal.
    fn never_started(&self, case_id: Id, name: &OsStr) -> Result<bool, VaultError> {
        let id = name.to_str().map(|name| Id::try_from(name.to_owned()));
        let Some(Ok(object_id)) = id else {
            return Ok(false);
        };
        let case = self.case(case_id);
        let staging = case.join("staging").join(name);
        Ok(!staging.try_exists()? && !object_path(&case, object_id).try_exists()?)
    }

    pub(crate) fn case(&self, case_id: Id) -> PathBuf {
        self.cases.join(String::from(case_id))
    }

    fn paths(&self, entry: &Entry) -> Paths {
        let case = self.case(entry.case_id);
        Paths {
            journal: journal_path(&case, entry.object_id),
            staging: case.join("staging").join(String::from(entry.object_id)),
            object: object_path(&case, entry.object_id),
        }
    }
}

struct Paths {
    journal: PathBuf,
    staging: PathBuf,
    object: PathBuf,
}

impl Paths {
    /// Apaga o que se escreveu de um objeto que não chegou a estar completo, e o seu journal.
    fn abandon(&self) -> Result<(), VaultError> {
        remove(&self.staging)?;
        sync_parent(&self.staging)?;
        close(&self.journal)
    }

    fn move_to_objects(&self) -> Result<(), VaultError> {
        create_dir_all(self.object.parent().ok_or(VaultError::Internal)?)?;
        Ok(move_new(&self.staging, &self.object)?)
    }
}

fn journal_path(case: &Path, object_id: Id) -> PathBuf {
    case.join("journal").join(String::from(object_id))
}

fn object_path(case: &Path, object_id: Id) -> PathBuf {
    let name = String::from(object_id);
    let prefix: String = name.chars().take(2).collect();
    case.join("objects").join(prefix).join(name)
}

/// Um objeto a ser escrito. Largá-lo sem o selar equivale a uma interrupção.
pub struct Staged {
    writer: ObjectWriter<File>,
    entry: Entry,
    paths: Paths,
    step: fn(&'static str),
}

impl Staged {
    /// # Errors
    /// Se o disco falhar ou estiver cheio.
    pub fn write(&mut self, data: &[u8]) -> Result<(), VaultError> {
        self.writer.write(data)
    }

    /// Torna o objeto durável, muda-o de pasta, relê-o do disco e confirma o hash.
    /// `read` recebe os bytes já relidos.
    ///
    /// # Errors
    /// [`VaultError::Integrity`] se o que está no disco não for o que foi escrito: o objeto fica
    /// em quarentena. Se o disco falhar antes de o objeto estar dado como completo, não fica nada. Com outro erro, o journal
    /// continua aberto e [`Vault::resume`] prossegue.
    pub fn seal(
        self,
        vault_key: &[u8; 32],
        read: &mut dyn FnMut(u64),
    ) -> Result<Digest, VaultError> {
        let Self {
            writer,
            entry,
            paths,
            step,
        } = self;
        // Fecha o ficheiro: no Windows, um ficheiro aberto não muda de pasta.
        let finished = writer.finish().and_then(|(written, file)| {
            file.sync_all()?;
            step("WRITTEN");
            Ok(written)
        });
        let written = match finished {
            Ok(written) => written,
            Err(error) => {
                paths.abandon()?;
                return Err(error);
            }
        };
        if let Err(error) = record(&paths.journal, State::Hashed) {
            // A linha pode ter chegado ao disco. Primeiro o journal: ao contrário, ele daria por
            // completo um objeto já apagado. Se não sair, fica tudo, e o objeto aproveita-se.
            close(&paths.journal)?;
            sync_parent(&paths.journal)?;
            remove(&paths.staging)?;
            return Err(error);
        }
        step("HASHED");
        paths.move_to_objects()?;
        step("PLACED");
        record(&paths.journal, State::Moved)?;
        step("MOVED");
        match verify(&paths.object, entry.object_id, vault_key, &mut |bytes| {
            read(bytes);
            Ok(())
        }) {
            Ok(digest) if digest == written => {
                step("VERIFIED");
                Ok(digest)
            }
            Err(error) if !is_loss(&error) => Err(error),
            _ => {
                record(&paths.journal, State::Quarantined)?;
                Err(VaultError::Integrity)
            }
        }
    }

    /// Desiste de um objeto incompleto, porque a leitura falhou ou foi cancelada, e liberta o
    /// espaço.
    ///
    /// # Errors
    /// Se o disco falhar.
    pub fn discard(self) -> Result<(), VaultError> {
        drop(self.writer);
        self.paths.abandon()
    }
}

/// O objeto não existe ou não é o que foi escrito. Outra falha de leitura pode ser passageira.
fn is_loss(error: &VaultError) -> bool {
    match error {
        VaultError::Integrity => true,
        VaultError::Io(error) => error.kind() == ErrorKind::NotFound,
        VaultError::TooLarge | VaultError::Stopped | VaultError::Internal => false,
    }
}

fn verify(
    path: &Path,
    object_id: Id,
    vault_key: &[u8; 32],
    read: &mut dyn FnMut(u64) -> Result<(), VaultError>,
) -> Result<Digest, VaultError> {
    read_object(File::open(path)?, vault_key, object_id, |piece| {
        read(u64::try_from(piece.len()).map_err(|_| VaultError::TooLarge)?)
    })
}

/// Acrescenta um passo. Já durável quando devolve, exceto [`State::Moved`]: se esse se perder, vale
/// [`State::Hashed`], e [`Vault::resume`] encontra o objeto no sítio. Com milhares de ficheiros
/// pequenos, o que demora são estas esperas pelo disco.
fn record(journal: &Path, state: State) -> Result<(), VaultError> {
    // Sem uma linha cortada antes: juntar-se-ia a esta e as duas ficariam ilegíveis.
    let text = fs::read(journal)?;
    let complete = text
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |last| last.saturating_add(1));
    let mut file = OpenOptions::new().append(true).open(journal)?;
    if complete < text.len() {
        file.write_all(b"\n")?;
    }
    file.write_all(format!("{}\n", state.line()).as_bytes())?;
    if state != State::Moved {
        file.sync_all()?;
    }
    Ok(())
}

/// A entrada e o último passo. `None` se a entrada não se ler.
fn read_journal(text: &[u8]) -> Option<(Entry, State)> {
    // Depois de uma falha de energia, o fim pode ser lixo: uma linha que não se lê não conta.
    let text = String::from_utf8_lossy(text);
    let (first, steps) = text.split_once('\n')?;
    let entry = serde_json::from_str(first).ok()?;
    // Uma linha cortada é um passo que não chegou a concluir-se: vale o anterior.
    let state = steps.lines().filter_map(State::parse).next_back();
    Some((entry, state.unwrap_or(State::Staging)))
}

/// Apaga um journal. Não espera pelo disco: se ele voltar a aparecer, o objeto já está na `case.db`
/// e fecha-se outra vez.
fn close(journal: &Path) -> Result<(), VaultError> {
    Ok(remove(journal)?)
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    const KEY: [u8; 32] = [7; 32];
    const CONTENT: &[u8] = b"conteudo do ficheiro";

    struct Fixture {
        folder: TempDir,
        vault: Vault,
        entry: Entry,
        paths: Paths,
    }

    fn fixture() -> Fixture {
        let folder = tempfile::tempdir().unwrap();
        let vault = Vault::new(folder.path().join("cases"));
        let entry = Entry {
            case_id: Id::random(),
            session_id: Id::random(),
            plan_item_id: Id::random(),
            object_id: Id::random(),
        };
        let paths = vault.paths(&entry);
        Fixture {
            folder,
            vault,
            entry,
            paths,
        }
    }

    impl Fixture {
        fn staged(&self) -> Staged {
            let mut staged = self.vault.stage(self.entry, &KEY).unwrap();
            staged.write(CONTENT).unwrap();
            staged
        }

        fn sealed(&self) -> Digest {
            self.staged().seal(&KEY, &mut |_| {}).unwrap()
        }

        fn state(&self) -> Option<State> {
            let (entries, unreadable) = self.vault.open_entries(self.entry.case_id).unwrap();
            assert_eq!(unreadable, 0);
            entries.first().map(|(entry, state)| {
                assert_eq!(*entry, self.entry);
                *state
            })
        }

        fn resume(&self) -> Pending {
            let state = self.state().unwrap();
            self.vault
                .resume((self.entry, state), &KEY, &mut |_| {})
                .unwrap()
        }

        /// Repõe o journal como estava depois de `states`.
        fn rewind(&self, states: &[&str]) {
            let text = fs::read_to_string(&self.paths.journal).unwrap();
            let first = text.lines().next().unwrap();
            let lines = [&[first], states].concat().join("\n");
            fs::write(&self.paths.journal, lines + "\n").unwrap();
        }
    }

    #[test]
    fn an_object_is_sealed_verified_and_leaves_the_journal_when_committed() {
        let case = fixture();
        let staged = case.staged();
        assert_eq!(case.state(), Some(State::Staging));
        assert!(!case.paths.object.exists());
        let mut read = 0;
        let digest = staged.seal(&KEY, &mut |bytes| read += bytes).unwrap();
        assert_eq!((digest.size, read), (20, 20));
        assert_eq!(case.state(), Some(State::Moved));
        assert!(!case.paths.staging.exists());

        for _ in 0..2 {
            let id = case.entry;
            case.vault.commit(id.case_id, id.object_id).unwrap();
            assert_eq!(case.state(), None);
        }
        let id = case.entry;
        let verified = case
            .vault
            .verify(id.case_id, id.object_id, &KEY, &mut |_| Ok(()));
        assert_eq!(verified.unwrap(), digest);
    }

    #[test]
    fn nothing_readable_is_left_on_disk() {
        let case = fixture();
        case.sealed();
        let mut folders = vec![case.folder.path().to_owned()];
        let mut files = 0;
        while let Some(folder) = folders.pop() {
            for item in fs::read_dir(folder).unwrap() {
                let path = item.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    files += 1;
                    let bytes = fs::read(&path).unwrap();
                    assert!(!bytes.windows(8).any(|part| part == &CONTENT[..8]));
                }
            }
        }
        assert_eq!(files, 2);
    }

    #[test]
    fn a_forgotten_temporary_file_is_removed_and_an_object_is_not() {
        let case = fixture();
        drop(case.staged());
        let forgotten = case.paths.staging.with_file_name(".tmpAbC123");
        fs::write(&forgotten, b"x").unwrap();
        case.vault.open_entries(case.entry.case_id).unwrap();
        assert!(!forgotten.exists() && case.paths.staging.exists());
    }

    #[test]
    fn an_interruption_at_any_step_is_reconciled() {
        let case = fixture();
        drop(case.staged());
        assert_eq!(case.resume(), Pending::Interrupted);
        assert!(case.paths.staging.exists());

        // Completo, mas por mudar de pasta.
        let case = fixture();
        let digest = case.sealed();
        fs::rename(&case.paths.object, &case.paths.staging).unwrap();
        case.rewind(&["STAGING", "HASHED"]);
        assert_eq!(case.resume(), Pending::Ready(digest));
        assert_eq!(case.state(), Some(State::Moved));

        // Mudou de pasta e o journal não o soube, mesmo com a linha cortada a meio.
        fs::write(&case.paths.journal, {
            let text = fs::read_to_string(&case.paths.journal).unwrap();
            let first = text.lines().next().unwrap().to_owned();
            first + "\nSTAGING\nHASHED\nMOV"
        })
        .unwrap();
        assert_eq!(case.state(), Some(State::Hashed));
        assert_eq!(case.resume(), Pending::Ready(digest));
        assert_eq!(case.state(), Some(State::Moved));
        assert_eq!(case.resume(), Pending::Ready(digest));
    }

    #[test]
    fn a_changed_or_missing_object_is_quarantined_and_never_deleted() {
        let case = fixture();
        case.sealed();
        let mut bytes = fs::read(&case.paths.object).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(&case.paths.object, &bytes).unwrap();
        for _ in 0..2 {
            assert_eq!(case.resume(), Pending::Quarantined);
            assert_eq!(case.state(), Some(State::Quarantined));
        }
        assert_eq!(fs::read(&case.paths.object).unwrap(), bytes);

        let case = fixture();
        case.sealed();
        fs::remove_file(&case.paths.object).unwrap();
        assert_eq!(case.resume(), Pending::Quarantined);
    }

    /// O que conta é o que está no disco: aqui, um objeto válido que não é o que foi escrito.
    #[cfg(unix)]
    #[test]
    fn sealing_rereads_the_disk() {
        let case = fixture();
        let staged = case.staged();
        let mut other = ObjectWriter::new(Vec::new(), &KEY, case.entry.object_id).unwrap();
        other.write(b"outro conteudo").unwrap();
        fs::remove_file(&case.paths.staging).unwrap();
        fs::write(&case.paths.staging, other.finish().unwrap().1).unwrap();
        let sealed = staged.seal(&KEY, &mut |_| {});
        assert!(matches!(sealed, Err(VaultError::Integrity)));
        assert_eq!(case.state(), Some(State::Quarantined));
    }

    #[test]
    fn an_object_is_never_written_twice() {
        let case = fixture();
        let digest = case.sealed();
        let before = fs::read(&case.paths.object).unwrap();
        let again = case.vault.stage(case.entry, &KEY);
        assert!(matches!(again.err(), Some(VaultError::Io(error))
            if error.kind() == ErrorKind::AlreadyExists));
        // Nem com o journal já fechado.
        let id = case.entry;
        case.vault.commit(id.case_id, id.object_id).unwrap();
        let sealed = case.staged().seal(&KEY, &mut |_| {});
        assert!(matches!(sealed, Err(VaultError::Io(_))));
        assert_eq!(fs::read(&case.paths.object).unwrap(), before);
        let verified = case
            .vault
            .verify(id.case_id, id.object_id, &KEY, &mut |_| Ok(()));
        assert_eq!(verified.unwrap(), digest);
    }

    #[test]
    fn giving_up_frees_the_space() {
        let case = fixture();
        case.staged().discard().unwrap();
        assert_eq!(case.state(), None);
        assert!(!case.paths.staging.exists());
    }

    #[test]
    fn an_unreadable_journal_is_reported_and_kept() {
        let case = fixture();
        case.sealed();
        fs::write(&case.paths.journal, "{\n").unwrap();
        let (entries, unreadable) = case.vault.open_entries(case.entry.case_id).unwrap();
        assert_eq!((entries.len(), unreadable), (0, 1));
        assert!(case.paths.journal.exists());
        // De outro caso ou com outro nome também não serve.
        let other = Entry {
            object_id: Id::random(),
            ..case.entry
        };
        let text = serde_json::to_string(&other).unwrap() + "\nSTAGING\n";
        fs::write(&case.paths.journal, text).unwrap();
        let (entries, unreadable) = case.vault.open_entries(case.entry.case_id).unwrap();
        assert_eq!((entries.len(), unreadable), (0, 1));
    }

    /// O journal nunca pode dar por completo um objeto cujos bytes se apagaram.
    #[cfg(unix)]
    #[test]
    fn a_step_that_cannot_be_recorded_never_leaves_a_journal_without_its_object() {
        use std::os::unix::fs::PermissionsExt;
        let allow = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        };
        let case = fixture();
        let staged = case.staged();
        allow(&case.paths.journal, 0o400);
        assert!(staged.seal(&KEY, &mut |_| {}).is_err());
        assert!(!case.paths.journal.exists() && !case.paths.staging.exists());

        // Nem o journal se consegue apagar.
        let case = fixture();
        let staged = case.staged();
        let folder = case.paths.journal.parent().unwrap();
        allow(&case.paths.journal, 0o400);
        allow(folder, 0o500);
        let sealed = staged.seal(&KEY, &mut |_| {});
        allow(folder, 0o700);
        assert!(sealed.is_err());
        assert!(case.paths.journal.exists() && case.paths.staging.exists());
    }

    #[test]
    fn a_journal_cut_by_a_power_loss_still_says_where_it_was() {
        let case = fixture();
        let digest = case.sealed();
        let first = fs::read(&case.paths.journal).unwrap();
        let end = first.iter().position(|byte| *byte == b'\n').unwrap();
        for tail in [
            &b"\nSTAGING\nHASHED\n\0\0\0"[..],
            b"\nSTAGING\nHASHED\nMO\xff\xfe",
        ] {
            fs::write(&case.paths.journal, [&first[..end], tail].concat()).unwrap();
            assert_eq!(case.state(), Some(State::Hashed));
            assert_eq!(case.resume(), Pending::Ready(digest));
        }
        // Sem a primeira linha, e com o objeto lá: diz-se, e não se apaga.
        for broken in [&first[..9], &[0; 50]] {
            fs::write(&case.paths.journal, broken).unwrap();
            let (entries, unreadable) = case.vault.open_entries(case.entry.case_id).unwrap();
            assert_eq!((entries.len(), unreadable), (0, 1));
        }
        // Sem objeto nenhum, não chegou a começar.
        fs::remove_file(&case.paths.object).unwrap();
        assert_eq!(case.state(), None);
        assert!(!case.paths.journal.exists());
    }
}
