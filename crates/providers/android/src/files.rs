//! O serviço de ficheiros do telefone (`sync:`): listar uma pasta, ver atributos e receber.

use protocol::ReasonCode;

use crate::{
    adb::{Adb, Fault, Pipe},
    phone::ReadStop,
};

/// O telefone não aceita caminhos maiores.
pub(crate) const MAX_PATH: usize = 1024;
/// Maior pedaço de um ficheiro, pelo protocolo.
const MAX_CHUNK: usize = 64 * 1024;
/// Maior nome ou mensagem de erro que se aceita.
const MAX_TEXT: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    File,
    Folder,
    /// Um link, um pipe ou um dispositivo.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Attributes {
    pub kind: Kind,
    pub size: u64,
    /// Segundos desde 1970.
    pub modified: i64,
}

/// Um nome de uma pasta, e os seus atributos ou porque não se viram.
pub(crate) struct Entry {
    pub name: Vec<u8>,
    pub found: Result<Attributes, ReasonCode>,
}

/// Os campos de uma resposta, por ordem.
struct Fields(std::vec::IntoIter<u8>);

impl Fields {
    fn number<const N: usize>(&mut self) -> Result<[u8; N], Fault> {
        let mut bytes = [0; N];
        for byte in &mut bytes {
            *byte = self.0.next().ok_or(Fault::Lost)?;
        }
        Ok(bytes)
    }

    fn u32(&mut self) -> Result<u32, Fault> {
        self.number().map(u32::from_le_bytes)
    }

    fn length(&mut self) -> Result<usize, Fault> {
        usize::try_from(self.u32()?).map_err(|_| Fault::Lost)
    }

    /// `error`, `dev`, `ino`, `mode`, `nlink`, `uid`, `gid`, `size` e as três datas.
    fn attributes_v2(&mut self) -> Result<Result<Attributes, ReasonCode>, Fault> {
        let error = self.u32()?;
        self.number::<16>()?;
        let mode = self.u32()?;
        self.number::<12>()?;
        let size = u64::from_le_bytes(self.number()?);
        self.number::<8>()?;
        let modified = i64::from_le_bytes(self.number()?);
        self.number::<8>()?;
        Ok(match error {
            0 => Ok(attributes(mode, size, modified)),
            2 => Err(ReasonCode::SourceNotFound),
            1 | 13 => Err(ReasonCode::PermissionDenied),
            _ => Err(ReasonCode::SourceUnreadable),
        })
    }

    /// `mode`, `size` e data. Nos telefones antigos o tamanho só tem 32 bits.
    // ponytail: num telefone destes, um ficheiro de mais de 4 GiB é recusado ao ler, como alterado.
    fn attributes_v1(&mut self) -> Result<Result<Attributes, ReasonCode>, Fault> {
        let (mode, size, modified) = (self.u32()?, self.u32()?, self.u32()?);
        Ok(if (mode, size, modified) == (0, 0, 0) {
            Err(ReasonCode::SourceNotFound)
        } else {
            Ok(attributes(mode, size.into(), modified.into()))
        })
    }
}

fn attributes(mode: u32, size: u64, modified: i64) -> Attributes {
    let kind = match mode & 0o170_000 {
        0o100_000 => Kind::File,
        0o040_000 => Kind::Folder,
        _ => Kind::Other,
    };
    Attributes {
        kind,
        size,
        modified,
    }
}

impl<P: Pipe> Adb<P> {
    /// Pede uma coisa ao serviço, que se abre se for preciso.
    fn ask(&mut self, what: &[u8; 4], path: &str, serving: &mut bool) -> Result<(), Fault> {
        // O telefone fecha o canal quando não gosta de um pedido.
        if !*serving || !self.is_open() {
            if !self.open("sync:")? {
                return Err(Fault::Lost);
            }
            *serving = true;
        }
        let length = u32::try_from(path.len()).map_err(|_| Fault::Lost)?;
        let mut request = what.to_vec();
        request.extend(length.to_le_bytes());
        request.extend(path.as_bytes());
        self.write(&request)
    }

    /// Lê uma resposta com um destes nomes e este tamanho, sem contar com o nome.
    fn reply(&mut self, length: usize) -> Result<([u8; 4], Fields), Fault> {
        let name = self.read_exactly(4)?;
        let name = name.try_into().map_err(|_| Fault::Lost)?;
        Ok((name, Fields(self.read_exactly(length)?.into_iter())))
    }

    /// Os atributos do próprio caminho: um link não se segue.
    pub(crate) fn attributes(
        &mut self,
        path: &str,
        serving: &mut bool,
    ) -> Result<Result<Attributes, ReasonCode>, Fault> {
        if self.has("stat_v2") {
            self.ask(b"LST2", path, serving)?;
            let (name, mut fields) = self.reply(68)?;
            if &name != b"LST2" {
                return Err(Fault::Lost);
            }
            fields.attributes_v2()
        } else {
            self.ask(b"STAT", path, serving)?;
            let (name, mut fields) = self.reply(12)?;
            if &name != b"STAT" {
                return Err(Fault::Lost);
            }
            fields.attributes_v1()
        }
    }

    /// O que há numa pasta, sem `.` nem `..`. `None` se tem mais de `most`. O erro é o motivo de não se ter
    /// podido ver; `SourceNotAFile` é a pasta que se abriu e veio sem nada, nem `.` nem `..`.
    pub(crate) fn list(
        &mut self,
        path: &str,
        most: usize,
        serving: &mut bool,
    ) -> Result<Result<Option<Vec<Entry>>, ReasonCode>, Fault> {
        let v2 = self.has("ls_v2");
        let (what, length) = if v2 { (b"LIS2", 72) } else { (b"LIST", 16) };
        self.ask(what, path, serving)?;
        let mut entries = Vec::new();
        let mut readable = false;
        loop {
            let (name, mut fields) = self.reply(length)?;
            if &name == b"DONE" {
                break;
            }
            if &name != if v2 { b"DNT2" } else { b"DENT" } {
                return Err(Fault::Lost);
            }
            let found = if v2 {
                fields.attributes_v2()?
            } else {
                fields.attributes_v1()?
            };
            let length = fields.length()?;
            if length > MAX_TEXT {
                return Err(Fault::Lost);
            }
            let name = self.read_exactly(length)?;
            readable = true;
            if name == b"." || name == b".." {
                continue;
            }
            if entries.len() == most {
                return Ok(Ok(None));
            }
            entries.push(Entry { name, found });
        }
        // Uma pasta que não se abre vem sem nada, sem dizer porquê; pedi-la como se fosse um ficheiro
        // di-lo. No armazenamento partilhado, desde o Android 11, uma vazia também vem assim; e uma que se
        // abre mas falha a meio da leitura não se distingue dela, porque o telefone cala esse erro.
        if !readable {
            return match self.receive_file(path, serving, &mut |_| Ok(())) {
                Err(ReadStop::Phone(fault)) => Err(fault),
                Err(ReadStop::Item(reason)) => Ok(Err(reason)),
                Ok(()) => Ok(Err(ReasonCode::SourceUnreadable)),
            };
        }
        Ok(Ok(Some(entries)))
    }

    /// O conteúdo de um ficheiro, aos pedaços.
    pub(crate) fn receive_file(
        &mut self,
        path: &str,
        serving: &mut bool,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), ReadStop>,
    ) -> Result<(), ReadStop> {
        self.ask(b"RECV", path, serving)?;
        loop {
            let (name, mut fields) = self.reply(4)?;
            let length = fields.length()?;
            match &name {
                b"DATA" if length <= MAX_CHUNK => sink(&self.read_exactly(length)?)?,
                b"DONE" => return Ok(()),
                b"FAIL" if length <= MAX_TEXT => {
                    let text = self.read_exactly(length)?;
                    // Depois disto o telefone fecha o canal, mesmo que ainda não o tenha dito.
                    *serving = false;
                    let text = String::from_utf8_lossy(&text);
                    return Err(ReadStop::Item(if text.contains("ermission denied") {
                        ReasonCode::PermissionDenied
                    } else if text.contains("o such file") {
                        ReasonCode::SourceNotFound
                    } else if text.contains("s a directory") {
                        ReasonCode::SourceNotAFile
                    } else {
                        ReasonCode::SourceUnreadable
                    }));
                }
                _ => return Err(Fault::Lost.into()),
            }
        }
    }
}
