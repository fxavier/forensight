//! Um telefone Android falso, do outro lado do cabo. **Só para testes, nunca distribuído.**
//!
//! Responde como o `adbd`: confirma cada bloco, fecha canais e lê de uma árvore em memória. Um pedido que
//! não seja de leitura faz o teste falhar.

#![forbid(unsafe_code)]

use std::{
    collections::{BTreeMap, VecDeque},
    fs, io,
    path::Path,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, UNIX_EPOCH},
};

use provider_android::Pipe;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    File {
        content: Vec<u8>,
        modified: u32,
    },
    Folder,
    /// Uma pasta vazia que vem sem `.` nem `..`, como no armazenamento de um Android 11 ou mais recente.
    Bare,
    /// Uma pasta que o utilizador da depuração não pode abrir.
    Closed,
    Link,
}

/// Como o telefone recebe um computador.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Welcome {
    /// Já o conhece.
    Known,
    /// Pergunta no ecrã, e alguém aceita depois de tantas leituras sem nada.
    Asks(u32),
    /// Pergunta, e ninguém responde.
    Ignored,
}

pub struct FakePhone {
    pub nodes: BTreeMap<Vec<u8>, Node>,
    /// O que cada comando escreve, pelo princípio dele.
    pub answers: Vec<(String, Vec<u8>)>,
    pub welcome: Welcome,
    pub features: String,
    /// Bytes que ainda saem até alguém tirar o cabo.
    pub unplug_after: Option<usize>,
    /// O que sobrou de outra conversa.
    pub stale: Vec<u8>,
    /// Os serviços e pedidos que recebeu.
    pub asked: Arc<Mutex<Vec<String>>>,
    received: Vec<u8>,
    outgoing: VecDeque<u8>,
    state: State,
    /// O canal do computador, e o que falta enviar por ele.
    channel: Option<u32>,
    queue: VecDeque<u8>,
    waiting: bool,
    ends: bool,
    /// Bytes de um pedido ao serviço de ficheiros.
    sync: Option<Vec<u8>>,
    /// O princípio de um comando que o telefone recusa, e o de um que aceita e a que nunca responde.
    pub refuses: Option<String>,
    pub ignores: Option<String>,
    /// Como os telefones mais novos, que não somam os bytes de cada bloco.
    pub without_sums: bool,
}

#[derive(PartialEq, Eq)]
enum State {
    New,
    Challenged,
    Asking(u32),
    Online,
}

const PAYLOAD: usize = 64 * 1024;
const OURS: u32 = 77;

impl Default for FakePhone {
    fn default() -> Self {
        let properties = "[ro.build.version.release]: [13]\n\
            [ro.build.version.security_patch]: [2023-08-01]\n\
            [ro.product.manufacturer]: [Fabrica]\n\
            [ro.product.model]: [Modelo 1]\n\
            [ro.serialno]: [SERIE123]\n";
        let folder = |path: &str| (path.as_bytes().to_vec(), Node::Folder);
        Self {
            nodes: [
                "/storage",
                "/storage/emulated",
                "/storage/emulated/0",
                "/storage/self",
            ]
            .map(folder)
            .into(),
            answers: vec![
                ("getprop".to_owned(), properties.into()),
                ("date +%s".to_owned(), b"1700000000\n".to_vec()),
                (
                    "pm list users;".to_owned(),
                    b"Users:\n\tUserInfo{0:Dono:c13} running\n".to_vec(),
                ),
                (
                    "pm list packages -f -i --user 0;".to_owned(),
                    b"package:mz.exemplo\n".to_vec(),
                ),
            ],
            welcome: Welcome::Known,
            features: "shell_v2,stat_v2,ls_v2".to_owned(),
            unplug_after: None,
            stale: Vec::new(),
            asked: Arc::default(),
            received: Vec::new(),
            outgoing: VecDeque::new(),
            state: State::New,
            channel: None,
            queue: VecDeque::new(),
            waiting: false,
            ends: false,
            sync: None,
            refuses: None,
            ignores: None,
            without_sums: false,
        }
    }
}

impl FakePhone {
    /// Junta um ficheiro ao armazenamento partilhado, com as pastas que faltarem.
    pub fn add(&mut self, path: &str, content: &[u8]) {
        let path = format!("/storage/emulated/0/{path}");
        for (at, _) in path.match_indices('/').skip(1) {
            let folder = path.as_bytes()[..at].to_vec();
            self.nodes.entry(folder).or_insert(Node::Folder);
        }
        let node = Node::File {
            content: content.to_vec(),
            modified: 1_600_000_000,
        };
        self.nodes.insert(path.into_bytes(), node);
    }

    /// O que `content query` responde sobre este endereço, com os bytes de erro e as linhas no fim.
    pub fn answer(&mut self, uri: &str, rows: &str, errors: usize) {
        let count = rows.lines().filter(|line| line.starts_with("Row: "));
        let count = count.count().max(1);
        self.answers.push((
            format!("{{ content query --uri {uri} --projection "),
            format!("{rows}{errors}\n{count}\n").into_bytes(),
        ));
    }

    /// Um telefone descrito por uma pasta: `files/` é o armazenamento partilhado e cada ficheiro de
    /// `answers/` a resposta sobre `content://<nome>`, com `+` em vez de `/`. Com um ficheiro `ask`, pergunta primeiro; com `silent`,
    /// ninguém aceita; uma pasta vazia vem sem `.` nem `..`; `serial` tem outro número de série; `unplug` diz ao fim de quantos bytes se tira o cabo. `None` se a pasta não existir.
    ///
    /// # Errors
    /// Se não se conseguir ler.
    pub fn from_folder(folder: &Path) -> io::Result<Option<Self>> {
        if !folder.is_dir() {
            return Ok(None);
        }
        let mut phone = Self::default();
        let root = folder.join("files");
        let mut pending = vec![root.clone()];
        while let Some(folder) = pending.pop() {
            for entry in fs::read_dir(folder)? {
                let path = entry?.path();
                let inside = path.strip_prefix(&root).map_err(io::Error::other)?;
                let inside = inside.to_string_lossy().replace('\\', "/");
                if path.is_dir() {
                    if fs::read_dir(&path)?.next().is_none() {
                        let bare = format!("/storage/emulated/0/{inside}");
                        phone.nodes.insert(bare.into_bytes(), Node::Bare);
                    }
                    pending.push(path);
                    continue;
                }
                phone.add(&inside, &fs::read(&path)?);
                let modified = fs::metadata(&path)?.modified()?;
                let seconds = modified.duration_since(UNIX_EPOCH).unwrap_or_default();
                if let Some(Node::File { modified, .. }) = phone
                    .nodes
                    .get_mut(format!("/storage/emulated/0/{inside}").as_bytes())
                {
                    *modified = u32::try_from(seconds.as_secs()).unwrap_or_default();
                }
            }
        }
        if folder.join("answers").is_dir() {
            for entry in fs::read_dir(folder.join("answers"))? {
                let path = entry?.path();
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let uri = format!("content://{}", name.replace('+', "/"));
                phone.answer(&uri, &fs::read_to_string(&path)?, 0);
            }
        }
        if folder.join("ask").exists() {
            phone.welcome = Welcome::Asks(3);
        }
        if folder.join("silent").exists() {
            phone.welcome = Welcome::Ignored;
        }
        if let Ok(serial) = fs::read_to_string(folder.join("serial")) {
            let properties = format!("[ro.serialno]: [{serial}]\n");
            phone
                .answers
                .push(("getprop".to_owned(), properties.into()));
        }
        if let Ok(users) = fs::read(folder.join("users")) {
            phone.answers.push(("pm list users;".to_owned(), users));
        }
        if let Ok(text) = fs::read_to_string(folder.join("unplug")) {
            phone.unplug_after = text.trim().parse().ok();
        }
        Ok(Some(phone))
    }

    fn send(&mut self, command: &[u8; 4], from: u32, to: u32, data: &[u8]) {
        let word = u32::from_le_bytes(*command);
        let sum = match self.without_sums {
            true => 0,
            false => data.iter().map(|byte| u32::from(*byte)).sum(),
        };
        let length = u32::try_from(data.len()).unwrap();
        for field in [word, from, to, length, sum, !word] {
            self.outgoing.extend(field.to_le_bytes());
        }
        self.outgoing.extend(data);
    }

    fn online(&mut self) {
        self.state = State::Online;
        let banner = format!(
            "device::ro.product.name=x;ro.product.model=y;features={}",
            self.features
        );
        self.send(b"CNXN", 0x0100_0001, 1024 * 1024, banner.as_bytes());
    }

    fn receive(&mut self, command: &[u8; 4], from: u32, to: u32, data: &[u8]) {
        match command {
            b"CNXN" => {
                assert_eq!(from, 0x0100_0000);
                assert!(data.starts_with(b"host::"));
                self.channel = None;
                self.state = State::Challenged;
                self.send(b"AUTH", 1, 0, &[9; 20]);
            }
            b"AUTH" if from == 2 => {
                assert_eq!(data.len(), 256);
                if self.welcome == Welcome::Known {
                    self.online();
                } else {
                    self.send(b"AUTH", 1, 0, &[8; 20]);
                }
            }
            b"AUTH" if from == 3 => {
                assert!(data.ends_with(b"\0"));
                if let Welcome::Asks(times) = self.welcome {
                    self.state = State::Asking(times);
                }
            }
            b"OPEN" => {
                assert!(self.state == State::Online, "opened before the welcome");
                let service = String::from_utf8(data[..data.len() - 1].to_vec()).unwrap();
                self.open(from, &service);
            }
            b"OKAY" => {
                self.waiting = false;
                self.pump();
            }
            // Para outro canal: um telefone ignora-o, e quem escreveu fica sem resposta.
            b"WRTE" if (Some(from), to) != (self.channel, OURS) => {}
            b"WRTE" => {
                self.send(b"OKAY", OURS, from, &[]);
                let mut request = self.sync.take().expect("only the file service listens");
                request.extend(data);
                while let Some(rest) = self.serve(&request) {
                    request = rest;
                }
                self.sync = Some(request);
                self.pump();
            }
            b"CLSE" => {
                if self.channel == Some(from) {
                    self.channel = None;
                }
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    fn open(&mut self, channel: u32, service: &str) {
        let mut asked = self.asked.lock().unwrap();
        let before = asked.iter().filter(|asked| *asked == service).count();
        asked.push(service.to_owned());
        drop(asked);
        self.queue.clear();
        (self.waiting, self.ends, self.sync) = (false, false, None);
        let is = |command: &Option<String>| {
            let command = command.as_ref();
            command.is_some_and(|command| service.starts_with(&format!("exec:{command}")))
        };
        if is(&self.refuses) {
            self.channel = None;
            self.send(b"CLSE", 0, channel, &[]);
            return;
        }
        if service == "sync:" {
            self.sync = Some(Vec::new());
        } else {
            let command = service.strip_prefix("exec:").expect("only fixed commands");
            let answer = self
                .answers
                .iter()
                .rev()
                .find(|(start, _)| command.starts_with(start.as_str()));
            // Sem resposta combinada, é um pedido que o telefone recusa: só há erros.
            let mut answer = answer.map_or(b"57\n0\n".to_vec(), |(_, answer)| answer.clone());
            if command.ends_with("; echo forensight-end $?")
                && !answer.ends_with(b"forensight-end 20\n")
            {
                answer.extend(b"forensight-end 0\n");
            }
            if command == "date +%s" {
                // Um relógio anda: cada vez que se pergunta passaram dez segundos.
                let seconds: usize = str::from_utf8(&answer).unwrap().trim().parse().unwrap();
                answer = format!("{}\n", seconds + 10 * before).into_bytes();
            }
            self.queue.extend(answer);
            self.ends = true;
        }
        if is(&self.ignores) {
            self.queue.clear();
            self.ends = false;
        }
        self.channel = Some(channel);
        self.send(b"OKAY", OURS, channel, &[]);
        self.pump();
    }

    /// Envia o próximo bloco, se o anterior já foi confirmado.
    fn pump(&mut self) {
        let Some(channel) = self.channel else { return };
        if self.waiting {
            return;
        }
        if self.queue.is_empty() {
            if self.ends {
                self.send(b"CLSE", OURS, channel, &[]);
                self.channel = None;
            }
            return;
        }
        let length = self.queue.len().min(PAYLOAD);
        let block: Vec<u8> = self.queue.drain(..length).collect();
        self.send(b"WRTE", OURS, channel, &block);
        self.waiting = true;
    }

    /// Atende um pedido ao serviço de ficheiros, se já chegou inteiro. Devolve o que sobra.
    fn serve(&mut self, request: &[u8]) -> Option<Vec<u8>> {
        let (head, rest) = request.split_at_checked(8)?;
        let length = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
        let (path, rest) = rest.split_at_checked(length)?;
        assert!(length <= 1024, "path too long");
        let name = String::from_utf8_lossy(&head[..4]).into_owned();
        let shown = String::from_utf8_lossy(path);
        self.asked.lock().unwrap().push(format!("{name} {shown}"));
        match name.as_str() {
            "LST2" | "STAT" => {
                let node = self.nodes.get(path).cloned();
                self.queue.extend(name.as_bytes());
                self.attributes(node.as_ref(), name == "LST2");
            }
            "LIS2" | "LIST" => self.list(path, name == "LIS2"),
            "RECV" => self.receive_file(path),
            // `SEND` escreveria no telefone.
            other => panic!("a request that does not read: {other}"),
        }
        Some(rest.to_vec())
    }

    fn attributes(&mut self, node: Option<&Node>, v2: bool) {
        let (mode, size, modified): (u32, u64, u32) = match node {
            None => (0, 0, 0),
            Some(Node::File { content, modified }) => (0o100_660, content.len() as u64, *modified),
            Some(Node::Folder | Node::Bare | Node::Closed) => (0o040_771, 4096, 1_600_000_000),
            Some(Node::Link) => (0o120_777, 10, 1_600_000_000),
        };
        if v2 {
            let error: u32 = if node.is_some() { 0 } else { 2 };
            self.queue.extend(error.to_le_bytes());
            self.queue.extend([1; 16]);
            self.queue.extend(mode.to_le_bytes());
            self.queue.extend([2; 12]);
            self.queue.extend(size.to_le_bytes());
            self.queue.extend([3; 8]);
            self.queue.extend(i64::from(modified).to_le_bytes());
            self.queue.extend([4; 8]);
        } else {
            self.queue.extend(mode.to_le_bytes());
            self.queue
                .extend(u32::try_from(size).unwrap().to_le_bytes());
            self.queue.extend(modified.to_le_bytes());
        }
    }

    fn list(&mut self, path: &[u8], v2: bool) {
        let (entry, last) = if v2 { (b"DNT2", 72) } else { (b"DENT", 16) };
        if self.nodes.get(path) == Some(&Node::Folder) {
            let mut start = path.to_vec();
            start.push(b'/');
            let inside: Vec<(Vec<u8>, Node)> = self
                .nodes
                .iter()
                .filter_map(|(path, node)| {
                    let name = path.strip_prefix(start.as_slice())?;
                    (!name.contains(&b'/')).then(|| (name.to_vec(), node.clone()))
                })
                .collect();
            let own = [b".".to_vec(), b"..".to_vec()].map(|name| (name, Node::Folder));
            for (name, node) in own.into_iter().chain(inside) {
                self.queue.extend(entry);
                self.attributes(Some(&node), v2);
                self.queue
                    .extend(u32::try_from(name.len()).unwrap().to_le_bytes());
                self.queue.extend(name);
            }
        }
        self.queue.extend(b"DONE");
        self.queue.extend(vec![0; last]);
    }

    fn receive_file(&mut self, path: &[u8]) {
        let failure = match self.nodes.get(path) {
            Some(Node::File { content, .. }) => {
                let mut reply = Vec::new();
                for part in content.chunks(PAYLOAD) {
                    reply.extend(b"DATA");
                    reply.extend(u32::try_from(part.len()).unwrap().to_le_bytes());
                    reply.extend(part);
                }
                reply.extend(b"DONE\0\0\0\0");
                self.queue.extend(reply);
                return;
            }
            Some(Node::Folder | Node::Bare | Node::Link) => "read failed: Is a directory",
            Some(Node::Closed) => "open failed: Permission denied",
            None => "open failed: No such file or directory",
        };
        // Depois de uma recusa, um telefone verdadeiro fecha o canal.
        self.ends = true;
        self.queue.extend(b"FAIL");
        self.queue
            .extend(u32::try_from(failure.len()).unwrap().to_le_bytes());
        self.queue.extend(failure.as_bytes());
    }
}

impl Pipe for FakePhone {
    fn read(&mut self, want: usize, wait: Duration) -> io::Result<Vec<u8>> {
        if !self.stale.is_empty() {
            return Ok(std::mem::take(&mut self.stale));
        }
        if self.outgoing.is_empty() {
            if let State::Asking(left) = &mut self.state {
                match left.checked_sub(1) {
                    Some(less) => *left = less,
                    None => self.online(),
                }
            }
            thread::sleep(wait.min(Duration::from_millis(20)));
            return Ok(Vec::new());
        }
        let length = want.min(self.outgoing.len());
        if let Some(left) = &mut self.unplug_after {
            *left = left
                .checked_sub(length)
                .ok_or(io::ErrorKind::NotConnected)?;
        }
        Ok(self.outgoing.drain(..length).collect())
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.received.extend(bytes);
        while self.received.len() >= 24 {
            let field = |at: usize| {
                u32::from_le_bytes(self.received[4 * at..4 * at + 4].try_into().unwrap())
            };
            let (command, from, to) = (field(0), field(1), field(2));
            let (length, sum, magic) = (field(3) as usize, field(4), field(5));
            assert_eq!(magic, !command);
            if self.received.len() < 24 + length {
                break;
            }
            let rest = self.received.split_off(24 + length);
            let data = std::mem::replace(&mut self.received, rest).split_off(24);
            assert_eq!(sum, data.iter().map(|byte| u32::from(*byte)).sum::<u32>());
            self.receive(&command.to_le_bytes(), from, to, &data);
        }
        Ok(())
    }
}
