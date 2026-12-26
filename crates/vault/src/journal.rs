//! Selagem de objetos, em lotes e passo a passo, com um journal que sobrevive a uma interrupção.
//!
//! Em `<caso>/`, ao lado da `case.db`:
//! - `staging/<objeto>`: o que ainda está a ser escrito;
//! - `objects/<aa>/<objeto>`: objetos completos, que nunca mais se escrevem;
//! - `journal/<objeto>`: o journal de um lote, com o nome do primeiro objeto dele. Uma linha com a [`Entry`] de cada
//!   objeto, `STAGING`, e depois uma linha por cada passo concluído, `<passo> <objeto>`. Existe até a aplicação
//!   confirmar que registou o resultado de todos na `case.db`.
//!
//! Com milhares de ficheiros pequenos, o que demora são as esperas pelo disco. Por isso cada passo se faz a todos os
//! objetos do lote e se espera uma vez só, e nenhum passo começa sem o anterior estar durável.
//!
//! O journal não está cifrado: só leva identificadores. O hash e o nome do ficheiro ficam de fora,
//! porque permitiriam reconhecer ficheiros conhecidos sem abrir o caso.

use std::{
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use platform_durability::{
    create_dir_all, hand_over, hand_over_folder, move_new, rename_new, sync_parent,
};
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
    /// Já não há nada a apurar: a aplicação registou-o, ou nunca chegou a haver objeto.
    Closed,
}

impl State {
    const fn line(self) -> &'static str {
        match self {
            Self::Staging => "STAGING",
            Self::Hashed => "HASHED",
            Self::Moved => "MOVED",
            Self::Quarantined => "QUARANTINED",
            Self::Closed => "CLOSED",
        }
    }

    fn parse(line: &str) -> Option<Self> {
        let all = [
            Self::Staging,
            Self::Hashed,
            Self::Moved,
            Self::Quarantined,
            Self::Closed,
        ];
        all.into_iter().find(|state| state.line() == line)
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
    /// Os journals abertos, com o que falta fechar em cada um.
    // ponytail: uma lista, porque há poucos ao mesmo tempo. Um mapa se deixar de ser assim.
    open: Arc<Mutex<Journals>>,
}

/// Onde está cada journal aberto, e os objetos que nele faltam fechar.
type Journals = Vec<(PathBuf, Vec<Id>)>;

impl Vault {
    #[must_use]
    pub fn new(cases: PathBuf) -> Self {
        Self::observed(cases, |_| {})
    }

    /// Com `step` avisado de cada passo, por esta ordem: `JOURNAL`, `STAGING`, `WRITTEN`, `HASHED`,
    /// `PLACED`, `MOVED`, `VERIFIED`, `COMMITTING` e `COMMITTED`. `STAGING`, `PLACED` e `VERIFIED` são de cada objeto,
    /// e os outros de cada lote.
    #[must_use]
    pub fn observed(cases: PathBuf, step: fn(&'static str)) -> Self {
        Self {
            cases,
            step,
            open: Arc::default(),
        }
    }

    /// Começa um lote de objetos do mesmo caso. Depois disto há sempre rasto deles no journal.
    ///
    /// # Errors
    /// Se já existir ou se o disco falhar.
    pub fn begin(&self, entries: Vec<Entry>) -> Result<Batch, VaultError> {
        let first = entries.first().ok_or(VaultError::Internal)?;
        if entries.iter().any(|entry| entry.case_id != first.case_id) {
            return Err(VaultError::Internal);
        }
        let case = self.case(first.case_id);
        for folder in ["journal", "staging"] {
            create_dir_all(&case.join(folder))?;
        }
        let path = journal_path(&case, first.object_id);
        let mut text = String::new();
        for entry in &entries {
            text += &serde_json::to_string(entry).map_err(|_| VaultError::Internal)?;
            text.push('\n');
        }
        text += State::Staging.line();
        text.push('\n');
        // Quem procura os que ficaram abertos não pode ver este a meio.
        let mut open = self.journals();
        let mut journal = OpenOptions::new()
            .append(true)
            .create_new(true)
            .open(&path)?;
        journal.write_all(text.as_bytes())?;
        journal.sync_all()?;
        sync_parent(&path)?;
        let objects = entries.iter().map(|entry| entry.object_id).collect();
        open.push((path.clone(), objects));
        drop(open);
        (self.step)("JOURNAL");
        Ok(Batch {
            vault: self.clone(),
            case,
            path,
            journal,
            entries,
            left: Vec::new(),
            kept: Vec::new(),
            last: None,
        })
    }

    /// Os bytes que ainda cabem no disco dos casos.
    ///
    /// # Errors
    /// Se o sistema não o disser.
    pub fn free_space(&self, case_id: Id) -> Result<u64, VaultError> {
        let case = self.case(case_id);
        create_dir_all(&case)?;
        Ok(platform_durability::free_space(&case)?)
    }

    fn journals(&self) -> MutexGuard<'_, Journals> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Objetos de um caso com o journal aberto. O segundo valor conta os registos ilegíveis. Um
    /// cortado antes de acabar de se escrever, e sem objeto nenhum, apaga-se: não chegou a começar.
    ///
    /// # Errors
    /// Se a pasta não puder ser lida.
    pub fn open_entries(&self, case_id: Id) -> Result<(Vec<(Entry, State)>, usize), VaultError> {
        self.scan(&mut self.journals(), case_id)
    }

    fn scan(
        &self,
        open: &mut Journals,
        case_id: Id,
    ) -> Result<(Vec<(Entry, State)>, usize), VaultError> {
        self.sweep(case_id);
        let folder = self.case(case_id).join("journal");
        open.retain(|(path, _)| !path.starts_with(&folder));
        let files = match fs::read_dir(folder) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok((Vec::new(), 0)),
            files => files?,
        };
        let (mut entries, mut unreadable) = (Vec::new(), 0_usize);
        for file in files {
            let file = file?;
            let path = file.path();
            let text = match fs::read(&path) {
                // Um lote que acabou entretanto sem deixar nada.
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                text => text?,
            };
            // O nome e o conteúdo têm de concordar, ou os caminhos seriam de outro objeto.
            let found = read_journal(&text).filter(|found| {
                let mut found = found.iter().map(|(entry, _)| entry);
                let named = |entry: &Entry| file.file_name() == *String::from(entry.object_id);
                found.clone().next().is_some_and(named)
                    && found.all(|entry| entry.case_id == case_id)
            });
            let Some(mut found) = found else {
                if self.never_started(case_id, &file.file_name(), &text)? {
                    close(&path)?;
                } else {
                    unreadable = unreadable.saturating_add(1);
                }
                continue;
            };
            found.retain(|(_, state)| *state != State::Closed);
            if found.is_empty() {
                close(&path)?;
                continue;
            }
            let objects = found.iter().map(|(entry, _)| entry.object_id).collect();
            open.push((path, objects));
            entries.append(&mut found);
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
        let record = |state| record(&self.journal(&entry), entry.object_id, state);
        match state {
            State::Staging | State::Closed => return Ok(Pending::Interrupted),
            State::Quarantined => return Ok(Pending::Quarantined),
            State::Hashed | State::Moved => {
                // O journal e a mudança podem não ter chegado os dois ao disco.
                if !paths.object.try_exists()? && paths.staging.try_exists()? {
                    paths.move_to_objects()?;
                } else if paths.object.try_exists()? {
                    // Quem o mudou pode ter morrido antes de esperar pela mudança.
                    sync_parent(&paths.object)?;
                    sync_parent(&paths.staging)?;
                }
                if state == State::Hashed {
                    (self.step)("PLACED");
                    record(State::Moved)?;
                    (self.step)("MOVED");
                }
            }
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
                record(State::Quarantined)?;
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

    /// Fecha estes objetos no journal: o resultado deles já está na `case.db`. Pode repetir-se.
    /// Não toca nos bytes, mesmo que estejam incompletos.
    ///
    /// # Errors
    /// Se o disco falhar.
    pub fn commit(&self, case_id: Id, objects: &[Id]) -> Result<(), VaultError> {
        (self.step)("COMMITTING");
        let mut open = self.journals();
        let is_known =
            |open: &Journals, object: &Id| open.iter().any(|(_, objects)| objects.contains(object));
        if !objects.iter().all(|object| is_known(&open, object)) {
            // De outro processo, ou já fechados.
            self.scan(&mut open, case_id)?;
        }
        let mut done = Ok(());
        open.retain_mut(|(path, left)| {
            let (closed, still): (Vec<_>, Vec<_>) =
                left.iter().partition(|object| objects.contains(object));
            if closed.is_empty() {
                return true;
            }
            let closing = if still.is_empty() {
                close(path)
            } else {
                // Não espera pelo disco: se isto se perder, a aplicação volta a dizê-lo.
                append(path, &lines(&closed, State::Closed)).map(|_| ())
            };
            *left = still;
            if closing.is_err() {
                // Esquece-o: da próxima vez, lê-se outra vez do disco.
                done = closing;
                return false;
            }
            !left.is_empty()
        });
        done?;
        drop(open);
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

    /// Se este journal, que não se percebe, foi cortado antes de se acabar de escrever, e não há bytes de nenhum objeto
    /// que ele nomeie: só depois de ele estar durável se escreve o primeiro.
    fn never_started(&self, case_id: Id, name: &OsStr, text: &[u8]) -> Result<bool, VaultError> {
        let id = name.to_str().map(|name| Id::try_from(name.to_owned()));
        let Some(Ok(first)) = id else {
            return Ok(false);
        };
        let text = String::from_utf8_lossy(text);
        if text.lines().any(|line| State::parse(line).is_some()) {
            return Ok(false);
        }
        let named = text.lines().filter_map(|line| {
            let entry: Entry = serde_json::from_str(line).ok()?;
            Some(entry.object_id)
        });
        let case = self.case(case_id);
        for object_id in named.chain([first]) {
            if staging_path(&case, object_id).try_exists()?
                || object_path(&case, object_id).try_exists()?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// O journal onde este objeto está. Se não se souber, o que teria o nome dele.
    fn journal(&self, entry: &Entry) -> PathBuf {
        let open = self.journals();
        let mut open = open.iter();
        let found = open.find(|(_, objects)| objects.contains(&entry.object_id));
        found.map_or_else(
            || journal_path(&self.case(entry.case_id), entry.object_id),
            |(path, _)| path.clone(),
        )
    }

    pub(crate) fn case(&self, case_id: Id) -> PathBuf {
        self.cases.join(String::from(case_id))
    }

    fn paths(&self, entry: &Entry) -> Paths {
        let case = self.case(entry.case_id);
        Paths {
            staging: staging_path(&case, entry.object_id),
            object: object_path(&case, entry.object_id),
        }
    }
}

struct Paths {
    staging: PathBuf,
    object: PathBuf,
}

impl Paths {
    fn move_to_objects(&self) -> Result<(), VaultError> {
        create_dir_all(self.object.parent().ok_or(VaultError::Internal)?)?;
        Ok(move_new(&self.staging, &self.object)?)
    }
}

fn staging_path(case: &Path, object_id: Id) -> PathBuf {
    case.join("staging").join(String::from(object_id))
}

fn journal_path(case: &Path, object_id: Id) -> PathBuf {
    case.join("journal").join(String::from(object_id))
}

fn object_path(case: &Path, object_id: Id) -> PathBuf {
    let name = String::from(object_id);
    let prefix: String = name.chars().take(2).collect();
    case.join("objects").join(prefix).join(name)
}

/// Um objeto a ser escrito. Largá-lo sem o guardar equivale a uma interrupção.
pub struct Staged {
    writer: ObjectWriter<File>,
    entry: Entry,
}

impl Staged {
    /// # Errors
    /// Se o disco falhar ou estiver cheio.
    pub fn write(&mut self, data: &[u8]) -> Result<(), VaultError> {
        self.writer.write(data)
    }
}

/// O que aconteceu a cada objeto de um lote.
pub type Sealed = Vec<(Entry, Result<Digest, VaultError>)>;

/// Objetos que se selam ao mesmo tempo. Largá-lo sem o selar equivale a uma interrupção.
pub struct Batch {
    vault: Vault,
    case: PathBuf,
    path: PathBuf,
    journal: File,
    entries: Vec<Entry>,
    /// Aqueles de que ficaram bytes por apagar: o journal continua a dizer que estão incompletos.
    left: Vec<Id>,
    kept: Vec<(Entry, Digest)>,
    /// O último que se escreveu. Esperar por ele é esperar por todos.
    last: Option<File>,
}

impl Batch {
    /// Começa a escrever um objeto do lote.
    ///
    /// # Errors
    /// Se não for do lote, se já existir ou se o disco falhar.
    pub fn stage(&mut self, entry: Entry, vault_key: &[u8; 32]) -> Result<Staged, VaultError> {
        if !self.entries.contains(&entry) {
            return Err(VaultError::Internal);
        }
        let staging = File::create_new(staging_path(&self.case, entry.object_id))?;
        match ObjectWriter::new(staging, vault_key, entry.object_id) {
            Ok(writer) => {
                (self.vault.step)("STAGING");
                Ok(Staged { writer, entry })
            }
            Err(error) => {
                self.remove(entry.object_id)?;
                Err(error)
            }
        }
    }

    /// Junta ao lote um objeto já escrito por inteiro.
    ///
    /// # Errors
    /// Se o disco falhar. Do objeto não fica nada.
    pub fn keep(&mut self, staged: Staged) -> Result<(), VaultError> {
        let Staged { writer, entry } = staged;
        let finished = writer.finish().and_then(|(written, file)| {
            hand_over(&file)?;
            Ok((written, file))
        });
        match finished {
            Ok((written, file)) => {
                self.kept.push((entry, written));
                self.last = Some(file);
                Ok(())
            }
            Err(error) => {
                self.remove(entry.object_id)?;
                Err(error)
            }
        }
    }

    /// Desiste de um objeto incompleto, porque a leitura falhou ou foi cancelada, e liberta o
    /// espaço.
    ///
    /// # Errors
    /// Se o disco falhar.
    pub fn discard(&mut self, staged: Staged) -> Result<(), VaultError> {
        let object_id = staged.entry.object_id;
        // Fecha o ficheiro antes de o apagar.
        drop(staged);
        self.remove(object_id)
    }

    /// Desiste do lote inteiro, também dos objetos que já se guardaram. O que não sair fica no journal como
    /// incompleto.
    ///
    /// # Errors
    /// Se o journal não se puder escrever.
    pub fn give_up(mut self) -> Result<(), VaultError> {
        // No Windows, um ficheiro aberto não se apaga.
        drop(self.last.take());
        for (entry, _) in std::mem::take(&mut self.kept) {
            let _ = self.remove(entry.object_id);
        }
        self.settle()
    }

    fn remove(&mut self, object_id: Id) -> Result<(), VaultError> {
        let removed = remove(&staging_path(&self.case, object_id));
        if removed.is_err() {
            self.left.push(object_id);
        }
        Ok(removed?)
    }

    /// Torna duráveis os objetos que se guardaram, muda-os de pasta, relê cada um do disco e confirma o hash.
    /// `read` recebe os bytes já relidos.
    ///
    /// O resultado de um objeto é [`VaultError::Integrity`] se o que está no disco não for o que foi escrito: fica em
    /// quarentena. Com outro erro, o journal continua aberto e [`Vault::resume`] prossegue.
    ///
    /// # Errors
    /// Se o disco falhar para todos os que se guardaram. Antes de estarem dados como completos, não fica nada deles;
    /// depois, [`Vault::resume`] prossegue.
    pub fn seal(
        mut self,
        vault_key: &[u8; 32],
        read: &mut dyn FnMut(u64),
    ) -> Result<Sealed, VaultError> {
        let step = self.vault.step;
        if let Err(error) = self.make_durable() {
            self.give_up()?;
            return Err(error);
        }
        if self.kept.is_empty() {
            self.settle()?;
            return Ok(Vec::new());
        }
        step("WRITTEN");
        let objects: Vec<_> = self.kept.iter().map(|(entry, _)| entry.object_id).collect();
        let abandoned = self.abandoned();
        let text = lines(&abandoned, State::Closed) + &lines(&objects, State::Hashed);
        if let Err(error) = self.record(&text) {
            // As linhas podem ter chegado ao disco. Primeiro o journal: ao contrário, ele daria por
            // completo um objeto já apagado. Se não sair, fica tudo, e os objetos aproveitam-se.
            close(&self.path)?;
            sync_parent(&self.path)?;
            self.forget_all();
            for object in objects {
                // Tenta-se cada um: já não há journal que diga o que ficou.
                let _ = remove(&staging_path(&self.case, object));
            }
            return Err(error);
        }
        self.forget(&abandoned);
        step("HASHED");

        let mut sealed = Vec::with_capacity(self.kept.len());
        let mut moved = Vec::with_capacity(self.kept.len());
        let mut folders = vec![self.case.join("staging")];
        for (entry, written) in std::mem::take(&mut self.kept) {
            let object = object_path(&self.case, entry.object_id);
            let folder = object.parent().ok_or(VaultError::Internal)?.to_owned();
            let staging = staging_path(&self.case, entry.object_id);
            match create_dir_all(&folder).and_then(|()| rename_new(&staging, &object)) {
                Ok(()) => {
                    step("PLACED");
                    moved.push((entry, written, object));
                    if !folders.contains(&folder) {
                        folders.push(folder);
                    }
                }
                Err(error) => sealed.push((entry, Err(error.into()))),
            }
        }
        for folder in &folders {
            hand_over_folder(folder)?;
        }
        // Espera por elas antes de o dizer: as duas coisas juntas podiam chegar ao disco pela ordem errada.
        self.journal.sync_all()?;
        // A aplicação só pode dar por selado o que já não volta para trás.
        let objects: Vec<_> = moved.iter().map(|(entry, ..)| entry.object_id).collect();
        self.record(&lines(&objects, State::Moved))?;
        step("MOVED");
        for (entry, written, object) in moved {
            let found = verify(&object, entry.object_id, vault_key, &mut |bytes| {
                read(bytes);
                Ok(())
            });
            let found = match found {
                Ok(digest) if digest == written => {
                    step("VERIFIED");
                    Ok(digest)
                }
                Err(error) if !is_loss(&error) => Err(error),
                _ => {
                    let line = lines(&[entry.object_id], State::Quarantined);
                    self.record(&line).and(Err(VaultError::Integrity))
                }
            };
            sealed.push((entry, found));
        }
        Ok(sealed)
    }

    /// Espera que o conteúdo e o nome de todos cheguem ao disco.
    fn make_durable(&mut self) -> Result<(), VaultError> {
        // Fecha-se a seguir: no Windows, um ficheiro aberto não muda de pasta.
        if let Some(last) = self.last.take() {
            hand_over_folder(&self.case.join("staging"))?;
            last.sync_all()?;
        }
        Ok(())
    }

    /// Os que não deram objeto e de que não ficou nada.
    fn abandoned(&self) -> Vec<Id> {
        let entries = self.entries.iter().map(|entry| entry.object_id);
        let is_kept = |id: &Id| self.kept.iter().any(|(entry, _)| entry.object_id == *id);
        let gone = entries.filter(|id| !self.left.contains(id) && !is_kept(id));
        gone.collect()
    }

    /// Um lote de que não ficou nenhum objeto completo.
    fn settle(&mut self) -> Result<(), VaultError> {
        sync_parent(&staging_path(&self.case, Id::random()))?;
        if self.left.is_empty() {
            close(&self.path)?;
            self.forget_all();
            return Ok(());
        }
        let abandoned = self.abandoned();
        self.record(&lines(&abandoned, State::Closed))?;
        self.forget(&abandoned);
        Ok(())
    }

    /// Escreve no journal e espera.
    fn record(&mut self, text: &str) -> Result<(), VaultError> {
        self.journal.write_all(text.as_bytes())?;
        Ok(self.journal.sync_all()?)
    }

    /// Tira estes objetos dos que faltam fechar.
    fn forget(&self, objects: &[Id]) {
        for (path, left) in self.vault.journals().iter_mut() {
            if *path == self.path {
                left.retain(|object| !objects.contains(object));
            }
        }
    }

    /// O journal deste lote já não existe.
    fn forget_all(&self) {
        self.vault.journals().retain(|(path, _)| *path != self.path);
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

/// As linhas que dizem que estes objetos acabaram este passo.
fn lines(objects: &[Id], state: State) -> String {
    let line = |object: &Id| format!("{} {}\n", state.line(), String::from(*object));
    objects.iter().map(line).collect()
}

/// Acrescenta linhas a um journal, sem esperar pelo disco.
fn append(journal: &Path, text: &str) -> Result<File, VaultError> {
    // Sem uma linha cortada antes: juntar-se-ia a esta e as duas ficariam ilegíveis.
    let before = fs::read(journal)?;
    let mut file = OpenOptions::new().append(true).open(journal)?;
    if before.last().is_some_and(|last| *last != b'\n') {
        file.write_all(b"\n")?;
    }
    file.write_all(text.as_bytes())?;
    Ok(file)
}

/// Acrescenta um passo de um objeto. Já durável quando devolve.
fn record(journal: &Path, object_id: Id, state: State) -> Result<(), VaultError> {
    Ok(append(journal, &lines(&[object_id], state))?.sync_all()?)
}

/// As entradas e o último passo de cada uma. `None` se não se ler, ou se não se acabou de escrever.
fn read_journal(text: &[u8]) -> Option<Vec<(Entry, State)>> {
    // Depois de uma falha de energia, o fim pode ser lixo: uma linha que não se lê não conta, e vale o passo anterior.
    let text = String::from_utf8_lossy(text);
    // O fim de um ficheiro cortado a meio de um passo também não é uma linha.
    let mut lines = text.split_inclusive('\n').peekable();
    let mut found = Vec::new();
    while let Some(line) = lines.next_if(|line| line.starts_with('{')) {
        found.push((serde_json::from_str::<Entry>(line).ok()?, State::Staging));
    }
    if found.is_empty() || lines.next()?.trim_end() != State::Staging.line() {
        return None;
    }
    let is_alone = found.len() == 1;
    for line in lines {
        let line = line.trim_end();
        // Os journals de antes dos lotes não diziam o objeto, porque só tinham um. Com mais do que um, é uma linha
        // cortada: não se sabe de qual era, e não conta para nenhum.
        let (state, object) = line.split_once(' ').unzip();
        let Some(state) = State::parse(state.unwrap_or(line)) else {
            continue;
        };
        for (entry, last) in &mut found {
            if object.map_or(is_alone, |object| *object == String::from(entry.object_id)) {
                *last = state;
            }
        }
    }
    Some(found)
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
        journal: PathBuf,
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
        let journal = journal_path(&vault.case(entry.case_id), entry.object_id);
        Fixture {
            folder,
            vault,
            entry,
            paths,
            journal,
        }
    }

    fn write(batch: &mut Batch, entry: Entry) -> Staged {
        let mut staged = batch.stage(entry, &KEY).unwrap();
        staged.write(CONTENT).unwrap();
        staged
    }

    fn sealed_batch(case: &Fixture, entries: &[Entry]) -> Sealed {
        let mut batch = case.vault.begin(entries.to_vec()).unwrap();
        for entry in entries {
            let staged = write(&mut batch, *entry);
            batch.keep(staged).unwrap();
        }
        batch.seal(&KEY, &mut |_| {}).unwrap()
    }

    /// O resultado do único objeto que se guardou.
    fn only(sealed: Result<Sealed, VaultError>) -> Result<Digest, VaultError> {
        let mut sealed = sealed?;
        assert_eq!(sealed.len(), 1);
        sealed.remove(0).1
    }

    impl Fixture {
        fn staged(&self) -> (Batch, Staged) {
            let mut batch = self.vault.begin(vec![self.entry]).unwrap();
            let staged = write(&mut batch, self.entry);
            (batch, staged)
        }

        fn kept(&self) -> Batch {
            let (mut batch, staged) = self.staged();
            batch.keep(staged).unwrap();
            batch
        }

        fn sealed(&self) -> Digest {
            only(self.kept().seal(&KEY, &mut |_| {})).unwrap()
        }

        /// Este objeto e mais dois, do mesmo caso.
        fn three(&self) -> [Entry; 3] {
            let other = || Entry {
                plan_item_id: Id::random(),
                object_id: Id::random(),
                ..self.entry
            };
            [self.entry, other(), other()]
        }

        fn commit(&self, entries: &[Entry]) {
            let ids: Vec<_> = entries.iter().map(|entry| entry.object_id).collect();
            self.vault.commit(self.entry.case_id, &ids).unwrap();
        }

        /// Os que estão abertos, lidos do disco por um cofre que acabou de arrancar.
        fn open(&self) -> Vec<(Entry, State)> {
            let vault = Vault::new(self.folder.path().join("cases"));
            let (entries, unreadable) = vault.open_entries(self.entry.case_id).unwrap();
            assert_eq!(unreadable, 0);
            entries
        }

        fn state_of(&self, entry: Entry) -> Option<State> {
            let open = self.open();
            let found = open.iter().find(|(open, _)| *open == entry);
            found.map(|(_, state)| *state)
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
            let text = fs::read_to_string(&self.journal).unwrap();
            let first = text.lines().next().unwrap();
            let lines = [&[first], states].concat().join("\n");
            fs::write(&self.journal, lines + "\n").unwrap();
        }
    }

    #[test]
    fn an_object_is_sealed_verified_and_leaves_the_journal_when_committed() {
        let case = fixture();
        let batch = case.kept();
        assert_eq!(case.state(), Some(State::Staging));
        assert!(!case.paths.object.exists());
        let mut read = 0;
        let digest = only(batch.seal(&KEY, &mut |bytes| read += bytes)).unwrap();
        assert_eq!((digest.size, read), (20, 20));
        assert_eq!(case.state(), Some(State::Moved));
        assert!(!case.paths.staging.exists());

        for _ in 0..2 {
            case.commit(&[case.entry]);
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
        fs::write(&case.journal, {
            let text = fs::read_to_string(&case.journal).unwrap();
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
        let batch = case.kept();
        let mut other = ObjectWriter::new(Vec::new(), &KEY, case.entry.object_id).unwrap();
        other.write(b"outro conteudo").unwrap();
        fs::remove_file(&case.paths.staging).unwrap();
        fs::write(&case.paths.staging, other.finish().unwrap().1).unwrap();
        let sealed = only(batch.seal(&KEY, &mut |_| {}));
        assert!(matches!(sealed, Err(VaultError::Integrity)));
        assert_eq!(case.state(), Some(State::Quarantined));
    }

    #[test]
    fn an_object_is_never_written_twice() {
        let case = fixture();
        let digest = case.sealed();
        let before = fs::read(&case.paths.object).unwrap();
        let again = case.vault.begin(vec![case.entry]);
        assert!(matches!(again.err(), Some(VaultError::Io(error))
            if error.kind() == ErrorKind::AlreadyExists));
        // Nem com o journal já fechado.
        let id = case.entry;
        case.commit(&[id]);
        let sealed = only(case.kept().seal(&KEY, &mut |_| {}));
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
        let (mut batch, staged) = case.staged();
        batch.discard(staged).unwrap();
        assert!(batch.seal(&KEY, &mut |_| {}).unwrap().is_empty());
        assert_eq!(case.state(), None);
        assert!(!case.paths.staging.exists());
    }

    #[test]
    fn an_unreadable_journal_is_reported_and_kept() {
        let case = fixture();
        case.sealed();
        fs::write(&case.journal, "{\n").unwrap();
        let (entries, unreadable) = case.vault.open_entries(case.entry.case_id).unwrap();
        assert_eq!((entries.len(), unreadable), (0, 1));
        assert!(case.journal.exists());
        // De outro caso ou com outro nome também não serve.
        let other = Entry {
            object_id: Id::random(),
            ..case.entry
        };
        let text = serde_json::to_string(&other).unwrap() + "\nSTAGING\n";
        fs::write(&case.journal, text).unwrap();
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
        // Um journal onde já não se consegue escrever.
        let broken = |case: &Fixture| {
            let mut batch = case.kept();
            batch.journal = File::open(&case.journal).unwrap();
            batch
        };
        let case = fixture();
        assert!(broken(&case).seal(&KEY, &mut |_| {}).is_err());
        assert!(!case.journal.exists() && !case.paths.staging.exists());

        // Nem o journal se consegue apagar.
        let case = fixture();
        let batch = broken(&case);
        let folder = case.journal.parent().unwrap();
        allow(folder, 0o500);
        let sealed = batch.seal(&KEY, &mut |_| {});
        allow(folder, 0o700);
        assert!(sealed.is_err());
        assert!(case.journal.exists() && case.paths.staging.exists());
    }

    #[test]
    fn a_journal_cut_by_a_power_loss_still_says_where_it_was() {
        let case = fixture();
        let digest = case.sealed();
        let first = fs::read(&case.journal).unwrap();
        let end = first.iter().position(|byte| *byte == b'\n').unwrap();
        for tail in [
            &b"\nSTAGING\nHASHED\n\0\0\0"[..],
            b"\nSTAGING\nHASHED\nMO\xff\xfe",
        ] {
            fs::write(&case.journal, [&first[..end], tail].concat()).unwrap();
            assert_eq!(case.state(), Some(State::Hashed));
            assert_eq!(case.resume(), Pending::Ready(digest));
        }
        // Sem a primeira linha, e com o objeto lá: diz-se, e não se apaga.
        for broken in [&first[..9], &[0; 50]] {
            fs::write(&case.journal, broken).unwrap();
            let (entries, unreadable) = case.vault.open_entries(case.entry.case_id).unwrap();
            assert_eq!((entries.len(), unreadable), (0, 1));
        }
        // Sem objeto nenhum, não chegou a começar.
        fs::remove_file(&case.paths.object).unwrap();
        assert_eq!(case.state(), None);
        assert!(!case.journal.exists());
    }

    #[test]
    fn a_batch_is_sealed_together_and_closed_as_the_app_records_it() {
        let case = fixture();
        let entries = case.three();
        let sealed = sealed_batch(&case, &entries);
        let order: Vec<_> = sealed.iter().map(|(entry, _)| *entry).collect();
        assert_eq!(order, entries);
        assert!(sealed.iter().all(|(_, digest)| digest.is_ok()));
        assert_eq!(
            fs::read_dir(case.journal.parent().unwrap())
                .unwrap()
                .count(),
            1
        );
        for entry in entries {
            assert_eq!(case.state_of(entry), Some(State::Moved));
        }

        case.commit(&entries[..1]);
        assert_eq!(case.state_of(entries[0]), None);
        assert_eq!(case.open().len(), 2);
        // Fechado por um cofre que não o abriu.
        let vault = Vault::new(case.folder.path().join("cases"));
        let left = [entries[1].object_id, entries[2].object_id];
        vault.commit(case.entry.case_id, &left).unwrap();
        assert!(!case.journal.exists());
        // O que o abriu ainda pensa que falta: repetir não faz mal.
        case.commit(&entries);
    }

    #[test]
    fn one_given_up_in_the_middle_does_not_touch_the_others() {
        let case = fixture();
        let entries = case.three();
        let mut batch = case.vault.begin(entries.to_vec()).unwrap();
        let staged = write(&mut batch, entries[0]);
        batch.keep(staged).unwrap();
        let staged = write(&mut batch, entries[1]);
        batch.discard(staged).unwrap();
        // O terceiro nem chegou a começar.
        let sealed = batch.seal(&KEY, &mut |_| {}).unwrap();
        assert_eq!(sealed.len(), 1);
        assert_eq!(case.open(), [(entries[0], State::Moved)]);
        assert!(!case.vault.paths(&entries[1]).staging.exists());
        case.commit(&entries[..1]);
        assert!(!case.journal.exists());
    }

    #[test]
    fn an_altered_one_is_quarantined_and_the_others_are_sealed() {
        let case = fixture();
        let entries = case.three();
        let mut batch = case.vault.begin(entries.to_vec()).unwrap();
        for entry in entries {
            let staged = write(&mut batch, entry);
            batch.keep(staged).unwrap();
        }
        let staging = case.vault.paths(&entries[1]).staging;
        let mut bytes = fs::read(&staging).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(&staging, bytes).unwrap();
        let sealed = batch.seal(&KEY, &mut |_| {}).unwrap();
        let altered: Vec<_> = sealed.iter().map(|(_, digest)| digest.is_err()).collect();
        assert_eq!(altered, [false, true, false]);
        assert_eq!(case.state_of(entries[0]), Some(State::Moved));
        assert_eq!(case.state_of(entries[1]), Some(State::Quarantined));
        assert_eq!(case.state_of(entries[2]), Some(State::Moved));
    }

    /// Cada objeto do lote pode ter ficado num sítio diferente.
    #[test]
    fn an_interrupted_batch_is_reconciled_object_by_object() {
        let case = fixture();
        let entries = case.three();
        sealed_batch(&case, &entries);
        let text = fs::read_to_string(&case.journal).unwrap();
        // A energia faltou com um mudado e os outros não, e o fim do journal a meio.
        let end = text.find("MOVED").unwrap();
        fs::write(&case.journal, format!("{}MOV", &text[..end])).unwrap();
        for entry in &entries[1..] {
            let paths = case.vault.paths(entry);
            fs::rename(&paths.object, &paths.staging).unwrap();
        }
        let vault = Vault::new(case.folder.path().join("cases"));
        let (open, _) = vault.open_entries(case.entry.case_id).unwrap();
        assert_eq!(open.len(), 3);
        for (entry, state) in open {
            assert_eq!(state, State::Hashed);
            let pending = vault.resume((entry, state), &KEY, &mut |_| {}).unwrap();
            assert!(matches!(pending, Pending::Ready(_)));
            assert_eq!(case.state_of(entry), Some(State::Moved));
        }
        // Cortado antes de estarem completos: nenhum conta.
        let end = text.find("HASHED").unwrap();
        fs::write(&case.journal, &text[..end + 3]).unwrap();
        assert!(
            case.open()
                .iter()
                .all(|(_, state)| *state == State::Staging)
        );
        assert_eq!(case.open().len(), 3);
    }

    /// Um journal cortado enquanto se criava não tem objetos, mas o de um dos seus pode existir.
    #[test]
    fn a_batch_that_never_started_leaves_nothing_and_one_with_bytes_is_kept() {
        let case = fixture();
        let entries = case.three();
        drop(case.vault.begin(entries.to_vec()).unwrap());
        let text = fs::read_to_string(&case.journal).unwrap();
        let second = text.match_indices('\n').nth(1).unwrap().0;
        for cut in [0, 9, second, second + 9, text.len() - 1 - "STAGING".len()] {
            fs::write(&case.journal, &text[..cut]).unwrap();
            assert!(case.open().is_empty());
            assert!(!case.journal.exists(), "{cut}");
        }
        let staging = case.vault.paths(&entries[1]).staging;
        fs::write(&staging, b"x").unwrap();
        fs::write(&case.journal, &text[..=second]).unwrap();
        let (open, unreadable) = case.vault.open_entries(case.entry.case_id).unwrap();
        assert_eq!((open.len(), unreadable), (0, 1));
        assert!(case.journal.exists() && staging.exists());
    }

    /// Uma linha cortada logo a seguir à palavra não diz de quem era, e não pode valer para o lote.
    #[test]
    fn a_line_cut_after_its_state_counts_for_no_object_of_a_batch() {
        let case = fixture();
        let entries = case.three();
        sealed_batch(&case, &entries);
        let text = fs::read_to_string(&case.journal).unwrap();
        for cut in [
            "CLOSED",
            "QUARANTINED",
            "HASHED",
            "CLOSED ",
            "CLOSED\nCLOSED",
        ] {
            fs::write(&case.journal, format!("{text}{cut}")).unwrap();
            for entry in entries {
                assert_eq!(case.state_of(entry), Some(State::Moved), "{cut}");
            }
        }
    }

    /// O journal pode ter chegado ao disco sem a mudança de pasta.
    #[test]
    fn an_object_said_to_be_moved_but_still_in_staging_is_moved_and_not_quarantined() {
        let case = fixture();
        let digest = case.sealed();
        fs::rename(&case.paths.object, &case.paths.staging).unwrap();
        assert_eq!(case.state(), Some(State::Moved));
        assert_eq!(case.resume(), Pending::Ready(digest));
        assert!(case.paths.object.exists() && !case.paths.staging.exists());
    }

    /// Sem isto, cada lote obrigaria a reler todos os journals do caso.
    #[test]
    fn the_open_journals_are_known_without_reading_the_disk() {
        let case = fixture();
        let entries = case.three();
        let open = || case.vault.journals().clone();
        sealed_batch(&case, &entries);
        let ids = |entries: &[Entry]| entries.iter().map(|entry| entry.object_id).collect();
        assert_eq!(open(), [(case.journal.clone(), ids(&entries))]);
        case.commit(&entries[..1]);
        assert_eq!(open(), [(case.journal.clone(), ids(&entries[1..]))]);
        case.commit(&entries[1..]);
        assert_eq!(open(), []);
        // Um lote sem nenhum objeto também não fica.
        let case = fixture();
        let (mut batch, staged) = case.staged();
        batch.discard(staged).unwrap();
        batch.seal(&KEY, &mut |_| {}).unwrap();
        assert!(case.vault.journals().is_empty());
    }

    /// As linhas de antes dos lotes não diziam o objeto.
    #[test]
    fn a_journal_from_before_batches_is_still_read() {
        let case = fixture();
        let digest = case.sealed();
        case.rewind(&["STAGING", "HASHED"]);
        assert_eq!(case.state(), Some(State::Hashed));
        assert_eq!(case.resume(), Pending::Ready(digest));
        case.rewind(&["STAGING", "HASHED", "MOVED"]);
        assert_eq!(case.state(), Some(State::Moved));
        case.commit(&[case.entry]);
        assert!(!case.journal.exists());
    }

    #[test]
    fn a_batch_has_objects_of_one_case_and_only_its_own() {
        let case = fixture();
        assert!(case.vault.begin(Vec::new()).is_err());
        let mut entries = case.three();
        let foreign = entries[2];
        entries[2].case_id = Id::random();
        assert!(case.vault.begin(entries.to_vec()).is_err());
        assert!(!case.journal.exists());
        let mut batch = case.vault.begin(entries[..2].to_vec()).unwrap();
        assert!(batch.stage(foreign, &KEY).is_err());
    }
}
