//! O que se tira de um telefone: o que ele diz de si, a lista do que se pode ler, e cada coisa.

use std::{collections::BTreeSet, time::Duration};

use protocol::{DeviceInfo, FoundItem, MAX_ANSWER, PlanItem, ReasonCode, is_query};

use crate::{
    adb::{Adb, Fault, Patience, Pipe},
    files::{Attributes, Entry, Kind, MAX_PATH},
    key::AdbKey,
};

/// Máximo de coisas a ler. O mesmo de uma importação.
const MAX_ITEMS: usize = 500_000;
/// Maior resposta com que o telefone se descreve.
const MAX_DESCRIPTION: usize = 4 * 1024 * 1024;

/// Quanto se espera por quantos utilizadores há.
const USERS_WAIT: Duration = Duration::from_secs(10);

/// O armazenamento partilhado do dono do telefone.
const SHARED: &str = "/storage/emulated/0";
/// Onde aparecem também os cartões de memória.
const VOLUMES: &str = "/storage";

/// As perguntas que se fazem ao sistema, e com que colunas. **É tudo o que se corre no telefone**, além de
/// `date`, `getprop` e `pm list users`. A coluna de texto livre é sempre a última: só ela pode ter `, nome=` lá dentro.
const CONTENT: [(&str, &str); 5] = [
    (
        "content://sms",
        "_id:thread_id:address:date:date_sent:type:read:body",
    ),
    (
        "content://call_log/calls",
        "_id:number:date:duration:type:name",
    ),
    (
        "content://com.android.contacts/data",
        "_id:contact_id:mimetype:display_name:data1",
    ),
    (
        "content://mms",
        "_id:thread_id:date:msg_box:read:m_type:sub",
    ),
    ("content://mms/part", "_id:mid:ct:name:text"),
];
/// As aplicações são as do dono: se houver outro utilizador, o telefone pode recusar a lista de todos.
const SHELL: [(&str, &str); 2] = [
    ("shell://getprop", "getprop; echo forensight-end $?"),
    (
        "shell://packages",
        "pm list packages -f -i --user 0; echo forensight-end $?",
    ),
];
/// A última linha de uma resposta do segundo tipo, se o comando correu bem.
const END: &[u8] = b"\nforensight-end 0\n";

/// Porque a leitura de uma coisa parou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadStop {
    /// Só esta: o telefone continua a responder.
    Item(ReasonCode),
    Phone(Fault),
}

impl From<Fault> for ReadStop {
    fn from(fault: Fault) -> Self {
        Self::Phone(fault)
    }
}

/// Se é um armazenamento inteiro, e não uma pasta dentro dele.
fn is_volume(folder: &str) -> bool {
    folder == SHARED
        || folder
            .rsplit_once('/')
            .is_some_and(|(parent, _)| parent == VOLUMES)
}

/// Um armazenamento que não se viu. Sem nada, pode estar por montar: não passa por vazio.
fn unseen_volume(folder: &str, reason: ReasonCode) -> FoundItem {
    let reason = match reason {
        ReasonCode::SourceNotAFile => ReasonCode::SourceUnreadable,
        reason => reason,
    };
    refused(format!("{folder}/"), reason)
}

/// Porque a lista parou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListStop {
    TooMany,
    Phone(Fault),
}

impl From<Fault> for ListStop {
    fn from(fault: Fault) -> Self {
        Self::Phone(fault)
    }
}

/// Um telefone ligado, que já aceitou este computador.
pub struct Phone<P> {
    adb: Adb<P>,
    info: DeviceInfo,
    /// O canal aberto é o do serviço de ficheiros.
    serving: bool,
}

impl<P: Pipe> Phone<P> {
    /// Liga-se e pergunta-lhe quem é. `alive` é chamada enquanto se espera.
    ///
    /// # Errors
    /// Ver [`Fault`].
    pub fn connect(
        pipe: P,
        key: &AdbKey,
        patience: Patience,
        alive: Box<dyn FnMut() -> bool>,
    ) -> Result<Self, Fault> {
        let mut adb = Adb::connect(pipe, key, patience, alive)?;
        let properties = short(&mut adb, "getprop")?;
        let clock_ms = clock(&mut adb)?;
        // O serviço que responde a isto pode estar parado num telefone que ainda dá os ficheiros.
        let users = adb.hurried(USERS_WAIT, |adb| {
            answer(adb, "pm list users; echo forensight-end $?")
        })?;
        let property = |names: &[&str]| {
            let found = names.iter().find_map(|name| {
                properties.lines().find_map(|line| {
                    let value = line.strip_prefix(&format!("[{name}]: ["))?;
                    value.trim_end().strip_suffix(']')
                })
            });
            visible(found.unwrap_or_default())
        };
        let info = DeviceInfo {
            manufacturer: property(&["ro.product.manufacturer"]),
            model: property(&["ro.product.model"]),
            android_version: property(&["ro.build.version.release"]),
            security_patch: property(&["ro.build.version.security_patch"]),
            serial: property(&["ro.serialno", "ro.boot.serialno"]),
            clock_ms,
            other_users: users.flatten().as_deref().and_then(other_users),
            bare_folders: None,
            iphone: None,
        };
        Ok(Self {
            adb,
            info,
            serving: false,
        })
    }

    pub const fn info(&self) -> &DeviceInfo {
        &self.info
    }

    /// Se ainda responde. Volta a ver as horas: as de quando se ligou já passaram.
    pub fn answers(&mut self) -> bool {
        self.serving = false;
        let clock = clock(&mut self.adb);
        clock.map(|clock| self.info.clock_ms = clock).is_ok()
    }

    /// Tudo o que há para ler. O que não se consegue ver também sai, com o motivo, e uma
    /// pasta que se abriu e veio sem nada sai como tal.
    ///
    /// # Errors
    /// Ver [`ListStop`]; o que já saiu não serve.
    pub fn list(
        &mut self,
        sink: &mut dyn FnMut(FoundItem) -> Result<(), Fault>,
    ) -> Result<(), ListStop> {
        let mut listing = Listing { sink, found: 0 };
        let queries = CONTENT.iter().chain(&SHELL);
        for (path, _) in queries {
            listing.add(untold((*path).to_owned()))?;
        }
        let mut pending = Vec::new();
        match self.adb.list(VOLUMES, MAX_ITEMS, &mut self.serving)? {
            Ok(volumes) => {
                for volume in volumes.ok_or(ListStop::TooMany)? {
                    if matches!(volume.name.as_slice(), b"emulated" | b"self") {
                        continue;
                    }
                    let path = inside(VOLUMES, &volume.name).ok_or(ReasonCode::InvalidPath);
                    match (path, volume.found) {
                        (Ok(path), Ok(of)) if of.kind == Kind::Folder => pending.push(path),
                        (path, found) => {
                            let reason = found.err().unwrap_or(ReasonCode::SourceNotAFile);
                            let reason = path.err().unwrap_or(reason);
                            let name = String::from_utf8_lossy(&volume.name);
                            listing.add(refused(format!("{VOLUMES}/{name}/"), reason))?;
                        }
                    }
                }
            }
            Err(reason) => listing.add(unseen_volume(VOLUMES, reason))?,
        }
        pending.sort_unstable_by(|a, b| b.cmp(a));
        pending.push(SHARED.to_owned());
        let mut visited = 0;
        while let Some(folder) = pending.pop() {
            // Pastas sem ficheiros também contam: senão, uma árvore sem fim nunca acabava.
            visited += 1;
            if visited > MAX_ITEMS {
                return Err(ListStop::TooMany);
            }
            let left = MAX_ITEMS.saturating_sub(listing.found + pending.len());
            let entries = self.adb.list(&folder, left, &mut self.serving)?;
            let mut entries = match entries {
                Ok(entries) => entries.ok_or(ListStop::TooMany)?,
                Err(reason) if is_volume(&folder) => {
                    listing.add(unseen_volume(&folder, reason))?;
                    continue;
                }
                Err(ReasonCode::SourceNotAFile) => {
                    listing.add(FoundItem {
                        bare: true,
                        ..untold(format!("{folder}/"))
                    })?;
                    continue;
                }
                Err(reason) => {
                    listing.add(refused(format!("{folder}/"), reason))?;
                    continue;
                }
            };
            entries.sort_unstable_by(|a, b| a.name.cmp(&b.name));
            let mut folders = Vec::new();
            for Entry { name, found } in entries {
                let is_folder = found.is_ok_and(|found| found.kind == Kind::Folder);
                let Some(path) = inside(&folder, &name) else {
                    let name = String::from_utf8_lossy(&name);
                    let slash = if is_folder { "/" } else { "" };
                    let path = format!("{folder}/{name}{slash}");
                    listing.add(refused(path, ReasonCode::InvalidPath))?;
                    continue;
                };
                match found {
                    Ok(_) if is_folder => folders.push(path),
                    Ok(found) => listing.add(file(path, found))?,
                    Err(reason) => listing.add(refused(path, reason))?,
                }
            }
            pending.extend(folders.into_iter().rev());
        }
        Ok(())
    }

    /// Lê uma coisa da lista. O tamanho e a data têm de ser os do plano, antes e depois.
    ///
    /// # Errors
    /// Ver [`ReadStop`]; o que já saiu não serve.
    pub fn read(
        &mut self,
        item: &PlanItem,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), Fault>,
    ) -> Result<(), ReadStop> {
        if is_query(&item.path) {
            return self.query(&item.path, sink);
        }
        if !item.path.starts_with("/storage/") || item.path.len() > MAX_PATH {
            return Err(ReadStop::Item(ReasonCode::InvalidPath));
        }
        self.confirm(item)?;
        let mut total: u64 = 0;
        let changed = ReadStop::Item(ReasonCode::SourceChanged);
        let mut grown = false;
        self.adb
            .receive_file(&item.path, &mut self.serving, &mut |bytes| {
                total = total.saturating_add(bytes.len() as u64);
                // Lê-se o resto na mesma, para o canal continuar a servir. Um que nunca acabe pára
                // noutro limite.
                grown = grown || total > item.size_bytes;
                if grown {
                    if total > item.size_bytes.saturating_add(MAX_ANSWER) {
                        return Err(Fault::Lost.into());
                    }
                    return Ok(());
                }
                Ok(sink(bytes)?)
            })?;
        if total != item.size_bytes {
            return Err(changed);
        }
        self.confirm(item)
    }

    /// Se é o ficheiro que se confirmou, como estava.
    fn confirm(&mut self, item: &PlanItem) -> Result<(), ReadStop> {
        let now = self.attributes(&item.path)?;
        let now = now.map_err(ReadStop::Item)?;
        let same = file(item.path.clone(), now);
        if let Some(reason) = same.rejected {
            return Err(ReadStop::Item(reason));
        }
        if same.size_bytes != item.size_bytes || same.modified_at_ms != item.modified_at_ms {
            return Err(ReadStop::Item(ReasonCode::SourceChanged));
        }
        Ok(())
    }

    fn attributes(&mut self, path: &str) -> Result<Result<Attributes, ReasonCode>, Fault> {
        self.adb.attributes(path, &mut self.serving)
    }

    /// Faz uma das perguntas da lista e entrega a resposta tal como veio, com uma linha antes a dizer o
    /// que se perguntou.
    fn query(
        &mut self,
        path: &str,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), Fault>,
    ) -> Result<(), ReadStop> {
        let find = |of: &[(&str, &'static str)]| {
            of.iter()
                .find_map(|(name, what)| (*name == path).then_some(*what))
        };
        self.serving = false;
        let refused = ReadStop::Item(ReasonCode::PermissionDenied);
        let (command, header) = if let Some(command) = find(&SHELL) {
            (command.to_owned(), None)
        } else {
            let columns = find(&CONTENT).ok_or(ReadStop::Item(ReasonCode::InvalidPath))?;
            // No fim, quantos bytes o telefone escreveu como erro, porque o texto deles não se separava do
            // resto, e quantas linhas há quando só se pedem números, que ninguém imita.
            let command = format!(
                "{{ content query --uri {path} --projection {columns} 2>&1 1>&3 | wc -c; \
                 content query --uri {path} --projection _id 2>/dev/null | wc -l; }} 3>&1"
            );
            (
                command,
                Some(format!("forensight-content 1 {path} {columns}\n")),
            )
        };
        if !self.adb.open(&format!("exec:{command}"))? {
            return Err(refused);
        }
        let mut total: u64 = 0;
        let mut start = Vec::new();
        let mut accepted = false;
        let mut tail = Vec::new();
        while let Some(bytes) = self.adb.read()? {
            total = total.saturating_add(bytes.len() as u64);
            if total > MAX_ANSWER {
                return Err(Fault::Lost.into());
            }
            tail.extend(bytes.iter().skip(bytes.len().saturating_sub(TAIL)));
            tail.drain(..tail.len().saturating_sub(TAIL));
            if accepted {
                sink(&bytes)?;
                continue;
            }
            start.extend(bytes);
            // Já se sabe se é uma resposta ou uma recusa.
            if start.len() >= 32 {
                accepted = begin(&start, header.as_deref(), sink)?;
                if !accepted {
                    return Err(refused);
                }
            }
        }
        if !accepted && !begin(&start, header.as_deref(), sink)? {
            return Err(refused);
        }
        // Sem o fim, veio cortada: não é uma resposta.
        let whole = if header.is_some() {
            counted(&tail)
        } else {
            tail.ends_with(END)
        };
        if whole {
            Ok(())
        } else {
            Err(ReadStop::Item(ReasonCode::SourceUnreadable))
        }
    }
}

/// Os últimos bytes de uma resposta, onde está o fim dela.
const TAIL: usize = 64;

/// Se acaba nas duas contagens.
fn counted(tail: &[u8]) -> bool {
    let mut lines = tail.rsplit(|byte| *byte == b'\n');
    let number = |line: Option<&[u8]>| {
        let line = line.unwrap_or_default().trim_ascii();
        !line.is_empty() && line.iter().all(u8::is_ascii_digit)
    };
    lines.next() == Some(b"")
        && number(lines.next())
        && number(lines.next())
        && lines.next().is_some()
}

/// Entrega o princípio de uma resposta, se o for. Sem licença, o telefone só escreve erros.
fn begin(
    start: &[u8],
    header: Option<&str>,
    sink: &mut dyn FnMut(&[u8]) -> Result<(), Fault>,
) -> Result<bool, Fault> {
    if let Some(header) = header {
        if !start.starts_with(b"Row: 0 ") && !start.starts_with(b"No result found.") {
            return Ok(false);
        }
        sink(header.as_bytes())?;
    } else if start.is_empty() {
        return Ok(false);
    }
    sink(start)?;
    Ok(true)
}

/// As horas do telefone, se as disser.
fn clock<P: Pipe>(adb: &mut Adb<P>) -> Result<Option<i64>, Fault> {
    let seconds = short(adb, "date +%s")?.trim().parse::<i64>().ok();
    Ok(seconds.and_then(|seconds| seconds.checked_mul(1000)))
}

/// Quantos utilizadores ou perfis há além do principal. Só se contam: os nomes deles não se guardam. `None`
/// se a resposta não é a que se espera.
fn other_users(answer: &str) -> Option<u32> {
    let answer = answer.strip_suffix(str::from_utf8(END).ok()?)?;
    let mut lines = answer.lines();
    if lines.next()?.trim() != "Users:" {
        return None;
    }
    // Uma linha que não se conhece podia ser mais um.
    let mut users = lines
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            line.strip_prefix("UserInfo{")?
                .split_once(':')?
                .0
                .parse()
                .ok()
        })
        .collect::<Option<BTreeSet<u32>>>()?;
    users
        .remove(&0)
        .then(|| u32::try_from(users.len()).ok())
        .flatten()
}

/// Uma resposta curta, em texto, sem a qual não se continua.
fn short<P: Pipe>(adb: &mut Adb<P>, command: &str) -> Result<String, Fault> {
    answer(adb, command)?.ok_or(Fault::Lost)
}

/// Uma resposta curta, em texto. `None` se o telefone recusou o pedido ou a resposta não é curta.
fn answer<P: Pipe>(adb: &mut Adb<P>, command: &str) -> Result<Option<String>, Fault> {
    if !adb.open(&format!("exec:{command}"))? {
        return Ok(None);
    }
    let mut answer = Vec::new();
    while let Some(bytes) = adb.read()? {
        answer.extend(bytes);
        if answer.len() > MAX_DESCRIPTION {
            return Ok(None);
        }
    }
    Ok(Some(String::from_utf8_lossy(&answer).into_owned()))
}

/// Um texto que se pode mostrar.
fn visible(text: &str) -> String {
    let shown = text.chars().filter(|character| !character.is_control());
    shown.take(100).collect::<String>().trim().to_owned()
}

/// O caminho deste nome dentro da pasta. `None` se não se consegue pedir tal como está.
fn inside(folder: &str, name: &[u8]) -> Option<String> {
    let name = str::from_utf8(name).ok()?;
    let path = format!("{folder}/{name}");
    let usable = !name.is_empty() && !name.contains(['/', '\0']) && path.len() <= MAX_PATH;
    usable.then_some(path)
}

fn file(path: String, found: Attributes) -> FoundItem {
    let is_file = found.kind == Kind::File;
    FoundItem {
        path,
        size_bytes: if is_file { found.size } else { 0 },
        modified_at_ms: found.modified.checked_mul(1000).filter(|_| is_file),
        rejected: (!is_file).then_some(ReasonCode::SourceNotAFile),
        bare: false,
    }
}

fn refused(path: String, reason: ReasonCode) -> FoundItem {
    FoundItem {
        rejected: Some(reason),
        ..untold(path)
    }
}

/// Sem tamanho nem data, que não se sabem.
fn untold(path: String) -> FoundItem {
    FoundItem {
        path,
        size_bytes: 0,
        modified_at_ms: None,
        rejected: None,
        bare: false,
    }
}

struct Listing<'a> {
    sink: &'a mut dyn FnMut(FoundItem) -> Result<(), Fault>,
    found: usize,
}

impl Listing<'_> {
    fn add(&mut self, item: FoundItem) -> Result<(), ListStop> {
        if self.found == MAX_ITEMS {
            return Err(ListStop::TooMany);
        }
        self.found += 1;
        Ok((self.sink)(item)?)
    }
}
