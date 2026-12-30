//! O que sai de um ficheiro, e quanto ele pode gastar.

use std::borrow::Cow;

use parser_sqlite::{Meta, Origin, Sink, Summary, Value, Warn};

/// Por ficheiro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Bytes que saem: os do texto, dos nomes e dos metadados, e os de cada linha.
    pub text: usize,
    /// Bytes lidos ou descomprimidos. Contam-se ao saírem, seja qual for o tamanho que o ficheiro declara.
    pub work: usize,
    /// Entradas de um ZIP que se listam.
    pub entries: usize,
}

impl Default for Limits {
    /// Quatro milhões de bytes são umas 1 500 páginas cheias. O XML de uma folha de cálculo ocupa umas dez vezes o
    /// texto dela.
    fn default() -> Self {
        Self {
            text: 4 << 20,
            work: 64 << 20,
            entries: 20_000,
        }
    }
}

/// Porque se deixou de ler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stop {
    /// Não se percebe, ou contradiz-se.
    Broken,
    /// O cofre não o deu.
    Unreadable,
    /// Chegou-se a um limite.
    Full,
    /// Está cifrado.
    Encrypted,
}

/// O que se leu de todos os ficheiros. Os testes comparam-no com o que saiu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    pub summary: Summary,
    /// O máximo de trabalho que um só ficheiro gastou.
    pub work: usize,
}

/// O sítio de onde vem um pedaço de texto.
#[derive(Debug, Clone, Default)]
pub(crate) struct Place {
    pub kind: &'static str,
    pub part: Option<u32>,
    pub name: Option<String>,
}

pub(crate) struct Out<'a> {
    sink: &'a mut dyn Sink,
    totals: &'a mut Totals,
    file: u32,
    limits: Limits,
    text_left: usize,
    work_left: usize,
    pub damaged: bool,
    pub cut: bool,
    pub overlaps: bool,
    pub parts: Option<u32>,
    letters: i64,
    entries: u32,
}

/// As posições das tabelas, pela ordem em que se declaram.
const DOCUMENTS: u32 = 0;
const TEXT: u32 = 1;
const METADATA: u32 = 2;
const ENTRIES: u32 = 3;

/// Um valor de metadados maior do que isto não é um título nem um nome.
const VALUE: usize = 4096;

/// Quantos bytes há depois do fim do ficheiro. Nenhum programa os mostra.
pub(crate) const TRAILING: &str = "TRAILING_BYTES";

/// O nome de uma folha ou de um autor sai em cada pedaço de texto. O Office não aceita um tão grande.
const NAME: usize = 1024;

/// O texto que sai de uma vez, no máximo.
const PIECE: usize = 256 << 10;

/// O que uma linha custa, por pouco que leve: milhões delas também não cabem num processo.
const ROW: usize = 64;

/// O que pode estar a servir ao mesmo tempo, dos 64 MiB: o que falta é para o que se faz entre duas perguntas. Seja o
/// que for que um ficheiro obrigue a guardar, para-se aqui e diz-se; se fosse o Wasmtime a parar, perdia-se o que já se
/// leu.
const MAX_MEMORY: usize = 32 << 20;

impl<'a> Out<'a> {
    pub fn new(sink: &'a mut dyn Sink, totals: &'a mut Totals, file: u32, limits: Limits) -> Self {
        Self {
            sink,
            totals,
            file,
            limits,
            text_left: limits.text,
            work_left: limits.work,
            damaged: false,
            cut: false,
            overlaps: false,
            parts: None,
            letters: 0,
            entries: 0,
        }
    }

    /// Conta trabalho feito. O que passar do limite já não se usa.
    pub fn work(&mut self, bytes: usize) -> Result<(), Stop> {
        if parser_api::memory() > MAX_MEMORY {
            return Err(Stop::Full);
        }
        let left = self.work_left.checked_sub(bytes);
        self.work_left = left.unwrap_or(0);
        left.map(|_| ()).ok_or(Stop::Full)
    }

    /// Conta uma linha, com o que ela leva além do texto. Se já não couber, não sai.
    fn charge(&mut self, extra: usize) -> Result<(), Stop> {
        let left = self.text_left.checked_sub(ROW + extra);
        self.text_left = left.ok_or(Stop::Full)?;
        Ok(())
    }

    /// Um nome que vai sair em muitas linhas.
    pub fn name(&mut self, mut name: String) -> String {
        self.cut |= name.len() > NAME;
        name.truncate(name.floor_char_boundary(NAME));
        name
    }

    fn row(&mut self, table: u32, values: &mut dyn Iterator<Item = Value<'_>>) {
        self.totals.summary.rows += 1;
        let meta = Meta {
            origin: Origin::Live,
            table: Some(table),
            rowid: None,
            page: self.file,
            offset: 0,
            truncated: false,
            version: None,
        };
        let file = Value::Int(self.file.into());
        self.sink
            .row(&meta, &mut std::iter::once(file).chain(values));
    }

    /// O que cabe de um texto, sem partir uma letra. O que nele não é UTF-8 troca-se e fica dito.
    fn fit<'t>(&mut self, bytes: &'t [u8]) -> (Cow<'t, str>, Result<(), Stop>) {
        let text = String::from_utf8_lossy(bytes);
        self.damaged |= matches!(text, Cow::Owned(_));
        let end = text.floor_char_boundary(self.text_left);
        self.text_left -= end;
        if end == text.len() {
            return (text, Ok(()));
        }
        let text = text.get(..end).unwrap_or_default().to_owned();
        (Cow::Owned(text), Err(Stop::Full))
    }

    /// Texto. Um enorme sai em vários pedaços: trocar o que não é UTF-8 faz crescer três vezes, e depois ainda se copia.
    pub fn text(&mut self, place: &Place, mut bytes: &[u8]) -> Result<(), Stop> {
        while bytes.len() > PIECE {
            // RFC 3629, 3: os bytes a meio de uma letra começam por 10.
            let last = bytes.get(PIECE - 3..=PIECE).unwrap_or_default();
            let back = last.iter().rev().position(|byte| *byte & 0xc0 != 0x80);
            let (piece, rest) = bytes.split_at(PIECE - back.unwrap_or(0));
            self.piece(place, piece)?;
            bytes = rest;
        }
        self.piece(place, bytes)
    }

    /// Um pedaço. Só com espaços não se diz: não é texto.
    fn piece(&mut self, place: &Place, bytes: &[u8]) -> Result<(), Stop> {
        let name = place.name.as_ref().map_or(0, String::len);
        if bytes.is_empty() {
            return Ok(());
        }
        if bytes.trim_ascii().is_empty() {
            // Não gasta do que pode sair, mas percorreu-se. O que sai não conta aqui: no fim do trabalho, perdia-se.
            return self.work(bytes.len() + name);
        }
        self.charge(name)?;
        let (text, result) = self.fit(bytes);
        if !text.trim().is_empty() {
            self.letters += i64::try_from(text.chars().count()).unwrap_or(0);
            let known = |text: &'static str| Value::Text(Cow::Borrowed(text.as_bytes()));
            let name = place.name.as_deref().map(string);
            let values = [
                known(place.kind),
                place
                    .part
                    .map_or(Value::Null, |part| Value::Int(part.into())),
                name.unwrap_or(Value::Null),
                string(&text),
            ];
            self.row(TEXT, &mut values.into_iter());
        }
        result
    }

    pub fn metadata(&mut self, name: &'static str, value: &[u8]) -> Result<(), Stop> {
        let size = value.len();
        let value = value.trim_ascii();
        if value.is_empty() {
            return self.work(size);
        }
        let mut short = value.get(..VALUE).unwrap_or(value);
        self.cut |= value.len() > VALUE;
        // Um corte a meio de uma letra não é estrago do ficheiro.
        if let Err(error) = std::str::from_utf8(short)
            && error.error_len().is_none()
            && value.len() > VALUE
        {
            short = short.get(..error.valid_up_to()).unwrap_or(short);
        }
        self.charge(name.len())?;
        let (text, result) = self.fit(short);
        self.row(METADATA, &mut [string(name), string(&text)].into_iter());
        result
    }

    /// Uma entrada de um ZIP.
    pub fn entry(&mut self, entry: &crate::zip::Entry) -> Result<(), Stop> {
        if self.entries as usize >= self.limits.entries {
            return Err(Stop::Full);
        }
        self.charge(0)?;
        self.work(entry.raw_name.len())?;
        let (name, guessed) = entry.name();
        let (name, result) = self.fit(name.as_bytes());
        result?;
        self.entries += 1;
        let size = |size: u64| Value::Int(i64::try_from(size).unwrap_or(i64::MAX));
        let modified = entry.modified();
        let values = [
            string(&name),
            Value::Int(guessed.into()),
            size(entry.size),
            size(entry.packed),
            string(&modified),
            Value::Int(entry.encrypted().into()),
        ];
        self.row(ENTRIES, &mut values.into_iter());
        Ok(())
    }

    /// A linha do ficheiro, que diz como ficou.
    pub fn finish(mut self, format: Option<&'static str>, result: Result<(), Stop>) {
        let state = match result {
            Err(Stop::Unreadable) => "UNREADABLE",
            // Se já saiu texto, não estava cifrado, ou não todo.
            Err(Stop::Encrypted) if self.letters == 0 => "ENCRYPTED",
            Err(Stop::Full) => {
                self.cut = true;
                "READ"
            }
            Err(Stop::Broken | Stop::Encrypted) => {
                self.damaged = true;
                "READ"
            }
            Ok(()) => "READ",
        };
        let warnings = [
            (state == "UNREADABLE", Warn::FileUnreadable),
            (self.cut, Warn::DocumentCut),
            (self.damaged || self.overlaps, Warn::DocumentDamaged),
        ];
        for (_, warning) in warnings.into_iter().filter(|(found, _)| *found) {
            self.totals.summary.warnings += 1;
            self.sink.warn(warning, Some(DOCUMENTS), self.file, 0);
        }
        let values = [
            format
                .filter(|_| state != "UNREADABLE")
                .map_or(Value::Null, string),
            string(state),
            Value::Int(self.cut.into()),
            Value::Int(self.damaged.into()),
            Value::Int(self.overlaps.into()),
            Value::Int(self.letters),
            self.parts
                .map_or(Value::Null, |parts| Value::Int(parts.into())),
            Value::Int(self.entries.into()),
        ];
        self.row(DOCUMENTS, &mut values.into_iter());
        let spent = self.limits.work - self.work_left;
        self.totals.work = self.totals.work.max(spent);
    }
}

fn string(text: &str) -> Value<'_> {
    Value::Text(Cow::Borrowed(text.as_bytes()))
}
