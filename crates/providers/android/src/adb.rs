//! O protocolo ADB, do lado do computador: apresentar-se, abrir um canal de cada vez, ouvi-lo.
//!
//! O telefone é hostil: cada comprimento é verificado, nada cresce sem limite e um silêncio longo
//! acaba a conversa.

use std::{
    io,
    time::{Duration, Instant},
};

use crate::key::AdbKey;

/// Os dois sentidos do cabo. Nos testes, um telefone falso.
pub trait Pipe {
    /// Até `want` bytes, ou um pouco mais. Vazio se não chegou nada em `wait`, sem perder nada.
    ///
    /// # Errors
    /// Se o telefone se desligou.
    fn read(&mut self, want: usize, wait: Duration) -> io::Result<Vec<u8>>;

    /// Envia um bloco inteiro.
    ///
    /// # Errors
    /// Se o telefone se desligou.
    fn write(&mut self, bytes: &[u8]) -> io::Result<()>;
}

impl Pipe for platform_usb::Link {
    fn read(&mut self, want: usize, wait: Duration) -> io::Result<Vec<u8>> {
        Self::read(self, want, wait)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        Self::write(self, bytes)
    }
}

/// Porque a conversa acabou. Depois disto só serve uma ligação nova.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Desligou-se, calou-se ou não cumpriu o protocolo.
    Lost,
    /// Ninguém aceitou no ecrã do telefone.
    NotAuthorised,
    /// Quem pediu já não ouve.
    Stopped,
}

impl From<io::Error> for Fault {
    fn from(_: io::Error) -> Self {
        Self::Lost
    }
}

const CNXN: u32 = u32::from_le_bytes(*b"CNXN");
const AUTH: u32 = u32::from_le_bytes(*b"AUTH");
const OPEN: u32 = u32::from_le_bytes(*b"OPEN");
const OKAY: u32 = u32::from_le_bytes(*b"OKAY");
const CLSE: u32 = u32::from_le_bytes(*b"CLSE");
const WRTE: u32 = u32::from_le_bytes(*b"WRTE");

const HEADER: usize = 24;
const VERSION: u32 = 0x0100_0000;
/// Maior bloco que se aceita do telefone, e o que se lhe anuncia.
const MAX_PAYLOAD: usize = 256 * 1024;
/// O que ainda pode vir de uma conversa que ficou a meio.
const MAX_STALE: usize = 8 * 1024 * 1024;
/// Mensagens que não são para ninguém, antes de se desistir.
const MAX_IGNORED: usize = 1000;

/// De quanto em quanto se pergunta se ainda vale a pena esperar.
const TICK: Duration = Duration::from_secs(1);

/// Quanto se espera por cada coisa.
#[derive(Clone, Copy)]
pub struct Patience {
    /// Pela próxima mensagem.
    pub answer: Duration,
    /// Por alguém que aceite no ecrã.
    pub person: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            answer: Duration::from_secs(60),
            person: Duration::from_secs(120),
        }
    }
}

struct Message {
    command: u32,
    /// Quem fala: no telefone, o número do canal dele.
    from: u32,
    /// O nosso canal.
    to: u32,
    data: Vec<u8>,
}

/// Um canal aberto com um serviço do telefone.
struct Channel {
    ours: u32,
    theirs: u32,
    /// O telefone já o fechou.
    closed: bool,
}

/// Um telefone que já nos aceitou.
pub struct Adb<P> {
    pipe: P,
    /// Bytes recebidos que ainda não formam uma mensagem.
    pending: Vec<u8>,
    patience: Patience,
    /// Devolve `false` se quem pediu já não ouve.
    alive: Box<dyn FnMut() -> bool>,
    last_tick: Instant,
    max_payload: usize,
    features: Vec<String>,
    last_channel: u32,
    /// Só há um de cada vez.
    channel: Option<Channel>,
    /// O que chegou pelo canal e ainda ninguém leu.
    inbox: Vec<u8>,
    /// Deixou-se de esperar entre duas mensagens: nada ficou a meio, e a conversa ainda serve.
    silent: bool,
}

impl<P: Pipe> Adb<P> {
    /// Apresenta-se e espera que o telefone aceite. `alive` é chamada enquanto se espera, uma vez por
    /// segundo.
    ///
    /// # Errors
    /// Ver [`Fault`].
    pub fn connect(
        pipe: P,
        key: &AdbKey,
        patience: Patience,
        alive: Box<dyn FnMut() -> bool>,
    ) -> Result<Self, Fault> {
        let mut adb = Self {
            pipe,
            pending: Vec::new(),
            patience,
            alive,
            last_tick: Instant::now(),
            max_payload: 4096,
            features: Vec::new(),
            last_channel: 0,
            channel: None,
            inbox: Vec::new(),
            silent: false,
        };
        // Outra conversa pode ter ficado a meio.
        let mut stale = 0;
        let started = Instant::now();
        loop {
            let read = adb.pipe.read(MAX_PAYLOAD, TICK / 10)?.len();
            stale += read;
            if read == 0 {
                break;
            }
            // Um telefone que nunca se cale não prende o programa.
            if stale > MAX_STALE || started.elapsed() > patience.answer.min(TICK * 10) {
                return Err(Fault::Lost);
            }
        }
        let most = u32::try_from(MAX_PAYLOAD).map_err(|_| Fault::Lost)?;
        adb.send(CNXN, VERSION, most, b"host::features=stat_v2,ls_v2\0")?;
        adb.introduce(key, most)?;
        Ok(adb)
    }

    fn introduce(&mut self, key: &AdbKey, most: u32) -> Result<(), Fault> {
        const TOKEN: u32 = 1;
        const SIGNATURE: u32 = 2;
        const PUBLIC_KEY: u32 = 3;
        let (mut signed, mut offered) = (false, false);
        for _ in 0..MAX_IGNORED {
            let wait = if offered {
                self.patience.person
            } else {
                self.patience.answer
            };
            let message = match self.receive(wait) {
                Err(Fault::Lost) if offered => return Err(Fault::NotAuthorised),
                received => received?,
            };
            match message.command {
                CNXN => {
                    // Um telefone em recuperação também responde, mas não tem o que se procura.
                    let banner = String::from_utf8_lossy(&message.data);
                    let Some(banner) = banner.strip_prefix("device::") else {
                        return Err(Fault::Lost);
                    };
                    let features = banner.split(';').find_map(|property| {
                        property.trim_end_matches('\0').strip_prefix("features=")
                    });
                    self.features = features
                        .into_iter()
                        .flat_map(|features| features.split(','))
                        .map(str::to_owned)
                        .collect();
                    self.max_payload = usize::try_from(message.to.min(most))
                        .map_err(|_| Fault::Lost)?
                        .max(1);
                    return Ok(());
                }
                AUTH if message.from == TOKEN => {
                    // Primeiro a assinatura; se não a conhece, a chave, para que alguém a aceite.
                    // Um terceiro desafio é outra conversa.
                    if offered || message.data.len() != 20 {
                        return Err(Fault::NotAuthorised);
                    }
                    if !signed {
                        signed = true;
                        let signature = key.sign(&message.data).ok_or(Fault::Lost)?;
                        self.send(AUTH, SIGNATURE, 0, &signature)?;
                    } else {
                        offered = true;
                        let public = key.public().ok_or(Fault::Lost)?;
                        self.send(AUTH, PUBLIC_KEY, 0, &public)?;
                    }
                }
                _ => {}
            }
        }
        Err(Fault::Lost)
    }

    /// Faz uma pergunta sem a qual se pode continuar, sem esperar tanto pela resposta. `None` se o telefone se
    /// calou: o que ainda vier dela é de um canal que já não é este, e ignora-se.
    pub(crate) fn hurried<T>(
        &mut self,
        wait: Duration,
        ask: impl FnOnce(&mut Self) -> Result<T, Fault>,
    ) -> Result<Option<T>, Fault> {
        let usual = self.patience.answer;
        self.patience.answer = usual.min(wait);
        self.silent = false;
        let answer = ask(self);
        self.patience.answer = usual;
        match answer {
            Err(Fault::Lost) if self.silent => Ok(None),
            answer => answer.map(Some),
        }
    }

    /// Se o telefone diz que sabe fazer isto.
    pub(crate) fn has(&self, feature: &str) -> bool {
        self.features.iter().any(|of| of == feature)
    }

    /// Abre um canal com um serviço, depois de fechar o anterior. `false` se o telefone recusou.
    pub(crate) fn open(&mut self, service: &str) -> Result<bool, Fault> {
        self.close()?;
        self.last_channel = self.last_channel.checked_add(1).ok_or(Fault::Lost)?;
        let ours = self.last_channel;
        self.send(OPEN, ours, 0, format!("{service}\0").as_bytes())?;
        for _ in 0..MAX_IGNORED {
            let message = self.receive(self.patience.answer)?;
            match message.command {
                _ if message.to != ours => {}
                OKAY => {
                    self.channel = Some(Channel {
                        ours,
                        theirs: message.from,
                        closed: false,
                    });
                    return Ok(true);
                }
                CLSE => return Ok(false),
                _ => return Err(Fault::Lost),
            }
        }
        Err(Fault::Lost)
    }

    pub(crate) fn is_open(&self) -> bool {
        self.channel.as_ref().is_some_and(|channel| !channel.closed)
    }

    pub(crate) fn close(&mut self) -> Result<(), Fault> {
        self.inbox.clear();
        if let Some(channel) = self.channel.take()
            && !channel.closed
        {
            self.send(CLSE, channel.ours, channel.theirs, &[])?;
        }
        Ok(())
    }

    /// Envia por este canal, e espera que o telefone diga que recebeu.
    pub(crate) fn write(&mut self, bytes: &[u8]) -> Result<(), Fault> {
        for part in bytes.chunks(self.max_payload) {
            let Some(Channel {
                ours,
                theirs,
                closed: false,
            }) = self.channel
            else {
                return Err(Fault::Lost);
            };
            self.send(WRTE, ours, theirs, part)?;
            while !self.next()? {}
        }
        Ok(())
    }

    /// O que chegou pelo canal, pela ordem. `None` se o telefone já o fechou e não há mais nada.
    pub(crate) fn read(&mut self) -> Result<Option<Vec<u8>>, Fault> {
        while self.inbox.is_empty() {
            if self.channel.as_ref().is_none_or(|channel| channel.closed) {
                return Ok(None);
            }
            self.next()?;
        }
        Ok(Some(std::mem::take(&mut self.inbox)))
    }

    /// Exatamente estes bytes.
    pub(crate) fn read_exactly(&mut self, length: usize) -> Result<Vec<u8>, Fault> {
        let mut bytes = Vec::new();
        while bytes.len() < length {
            bytes.append(&mut self.read()?.ok_or(Fault::Lost)?);
        }
        self.inbox = bytes.split_off(length);
        Ok(bytes)
    }

    /// Trata da próxima mensagem deste canal. `true` se confirma o que se enviou.
    fn next(&mut self) -> Result<bool, Fault> {
        let channel = self.channel.as_ref().ok_or(Fault::Lost)?;
        let (ours, theirs) = (channel.ours, channel.theirs);
        for _ in 0..MAX_IGNORED {
            let mut message = self.receive(self.patience.answer)?;
            // O que ainda vier de um canal já fechado não é para ninguém.
            if message.to != ours || message.from != theirs {
                continue;
            }
            match message.command {
                OKAY => return Ok(true),
                WRTE => {
                    // Só há um bloco por confirmar de cada vez: não cresce mais do que se lê.
                    if self.inbox.len() > 2 * MAX_PAYLOAD {
                        return Err(Fault::Lost);
                    }
                    self.send(OKAY, ours, theirs, &[])?;
                    self.inbox.append(&mut message.data);
                    return Ok(false);
                }
                CLSE => {
                    if let Some(channel) = &mut self.channel {
                        channel.closed = true;
                    }
                    self.send(CLSE, ours, theirs, &[])?;
                    return Ok(true);
                }
                _ => return Err(Fault::Lost),
            }
        }
        Err(Fault::Lost)
    }

    fn send(&mut self, command: u32, from: u32, to: u32, data: &[u8]) -> Result<(), Fault> {
        let length = u32::try_from(data.len()).map_err(|_| Fault::Lost)?;
        let mut header = Vec::with_capacity(HEADER);
        for field in [command, from, to, length, sum(data), !command] {
            header.extend(field.to_le_bytes());
        }
        self.pipe.write(&header)?;
        if !data.is_empty() {
            self.pipe.write(data)?;
        }
        Ok(())
    }

    fn receive(&mut self, wait: Duration) -> Result<Message, Fault> {
        let header = self.take(HEADER, wait)?;
        let mut fields = header
            .as_chunks::<4>()
            .0
            .iter()
            .map(|field| u32::from_le_bytes(*field));
        let mut field = || fields.next().ok_or(Fault::Lost);
        let (command, from, to) = (field()?, field()?, field()?);
        let (length, check, magic) = (field()?, field()?, field()?);
        let length = usize::try_from(length).map_err(|_| Fault::Lost)?;
        if magic != !command || length > MAX_PAYLOAD {
            return Err(Fault::Lost);
        }
        let data = self
            .take(length, wait)
            .inspect_err(|_| self.silent = false)?;
        // Os telefones mais novos podem não a fazer: o USB já confirma cada pacote.
        if check != 0 && check != sum(&data) {
            return Err(Fault::Lost);
        }
        Ok(Message {
            command,
            from,
            to,
            data,
        })
    }

    fn take(&mut self, length: usize, wait: Duration) -> Result<Vec<u8>, Fault> {
        let mut waited = Instant::now();
        while self.pending.len() < length {
            if self.last_tick.elapsed() >= TICK {
                self.last_tick = Instant::now();
                if !(self.alive)() {
                    return Err(Fault::Stopped);
                }
            }
            let left = wait.saturating_sub(waited.elapsed());
            let mut read = self
                .pipe
                .read(length - self.pending.len(), left.min(TICK))?;
            if !read.is_empty() {
                waited = Instant::now();
            } else if left.is_zero() {
                self.silent = self.pending.is_empty();
                return Err(Fault::Lost);
            }
            self.pending.append(&mut read);
        }
        let rest = self.pending.split_off(length);
        Ok(std::mem::replace(&mut self.pending, rest))
    }
}

fn sum(data: &[u8]) -> u32 {
    data.iter()
        .fold(0, |sum, byte| u32::wrapping_add(sum, u32::from(*byte)))
}
