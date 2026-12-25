//! Cópias cifradas do WhatsApp (`crypt14` e `crypt15`): a base que têm dentro, pronta a ler.
//!
//! Uma cópia está comprimida, e só se lê do princípio ao fim; o parser precisa de ler a base por qualquer
//! ordem. Ela fica por isso num ficheiro temporário, cifrada com uma chave que só existe enquanto dura a
//! análise, e que desaparece com ele.

use std::{
    fs::File,
    io::Seek as _,
    sync::atomic::{AtomicBool, Ordering},
};

use keys::{CopyCipher, CopyHeader, CopyKey};
use miniz_oxide::{
    DataFormat, MZError, MZFlush, MZStatus,
    inflate::stream::{InflateState, inflate},
};
use protocol::{Id, OpenCopyRequest, OpenedCopy, ParseSource, ParseStop, SEGMENT, Sha256Hex};
use vault::{ObjectReader, ObjectWriter, VaultError};
use zeroize::Zeroizing;

use crate::{
    backup::{CaseVault, Input},
    ingest::report,
    parse::lost,
};

const TAG: u64 = 16;
/// Um ficheiro de chave tem 158 bytes, ou 59.
const MAX_KEY: u64 = 1024;
/// Bytes que uma base pode ter: uma cópia feita para encher o disco não passa daqui.
const MAX_SIZE: u64 = 64 << 30;

impl CaseVault<'_> {
    /// Decifra e descomprime uma cópia. Só dá a base se a etiqueta a confirmar inteira.
    pub(crate) fn open_copy(
        &self,
        copy: &ParseSource,
        request: &OpenCopyRequest,
        cancelled: &AtomicBool,
    ) -> Result<(Input, OpenedCopy), ParseStop> {
        let key = self.copy_key(request)?;
        let mut reader = self.reader(copy)?;
        let start = reader.segment(0).map_err(lost)?;
        let header = CopyHeader::read(&start).ok_or(ParseStop::NotACopy)?;
        // No fim há a etiqueta e o MD5 de tudo o que está antes; nas cópias em vários ficheiros, só a etiqueta.
        let length = header.length as u64;
        let end = reader.size().checked_sub(2 * TAG);
        let end = end.filter(|end| *end > length);
        let end = end.ok_or(ParseStop::NotACopy)?;
        let mut cipher = CopyCipher::new(&header, &key).ok_or(ParseStop::CopyKeyWrong)?;

        let secret = Zeroizing::new(random()?);
        let object = Id::random();
        let file = self.vault.scratch(self.case_id).map_err(not_stored)?;
        let writer = ObjectWriter::new(file, &secret, object).map_err(not_stored)?;
        let mut database = Inflated::new(writer);
        let mut last = Vec::new();
        for index in 0..reader.size().div_ceil(SEGMENT) {
            if cancelled.load(Ordering::Acquire) {
                return Err(ParseStop::Cancelled);
            }
            let number = u32::try_from(index).map_err(|_| ParseStop::NotACopy)?;
            let mut segment = reader.segment(number).map_err(lost)?;
            let within = |place: u64| {
                let place = place.saturating_sub(index.saturating_mul(SEGMENT));
                usize::try_from(place).map_or(segment.len(), |place| place.min(segment.len()))
            };
            let (from, to) = (within(length), within(end));
            let part = segment.get_mut(from..to).unwrap_or_default();
            cipher.decrypt(part);
            database.push(part, cancelled)?;
            last.extend_from_slice(segment.get(to..).unwrap_or_default());
        }
        let (Some(first), Some(second)) = (last.first_chunk::<16>(), last.last_chunk::<16>())
        else {
            return Err(ParseStop::NotACopy);
        };
        if !cipher.confirms(first) {
            let mut more = *first;
            cipher.decrypt(&mut more);
            if !cipher.confirms(second) {
                return Err(ParseStop::CopyKeyWrong);
            }
            database.push(&more, cancelled)?;
        }
        let writer = database.finish().ok_or(ParseStop::NotACopy)?;
        let (digest, mut file) = writer.finish().map_err(not_stored)?;
        file.rewind().map_err(|error| not_stored(error.into()))?;
        let opened = OpenedCopy {
            sha256: Sha256Hex::from_digest(&digest.sha256),
            size_bytes: digest.size,
        };
        let reader = ObjectReader::new(file, &secret, object).map_err(lost)?;
        Ok((Input::new(reader, None).map_err(lost)?, opened))
    }

    /// A do ficheiro, se se deu um; senão, a que se escreveu.
    fn copy_key(&self, request: &OpenCopyRequest) -> Result<CopyKey, ParseStop> {
        let key = match (&request.key_file, &request.key) {
            (Some(source), _) if source.size_bytes > MAX_KEY => None,
            (Some(source), _) => {
                let mut input = self.open(source)?;
                CopyKey::from_file(&input.segment(0).map_err(lost)?)
            }
            (None, Some(text)) => CopyKey::from_text(text.expose()),
            (None, None) => return Err(ParseStop::CopyKeyNeeded),
        };
        key.ok_or(ParseStop::CopyKeyWrong)
    }
}

/// O que sai da compressão, a caminho do ficheiro temporário.
struct Inflated {
    state: Box<InflateState>,
    writer: ObjectWriter<File>,
    buffer: Zeroizing<Vec<u8>>,
    size: u64,
    /// `None` enquanto não acabou; depois, se acabou bem.
    ended: Option<bool>,
}

impl Inflated {
    fn new(writer: ObjectWriter<File>) -> Self {
        Self {
            state: InflateState::new_boxed(DataFormat::Zlib),
            writer,
            buffer: Zeroizing::new(vec![0; 256 * 1024]),
            size: 0,
            ended: None,
        }
    }

    /// Com a chave errada, o que chega não é nada: só se sabe no fim, com a etiqueta.
    fn push(&mut self, mut data: &[u8], cancelled: &AtomicBool) -> Result<(), ParseStop> {
        while self.ended.is_none() {
            // Uns poucos bytes podem dar muitos.
            if cancelled.load(Ordering::Acquire) {
                return Err(ParseStop::Cancelled);
            }
            let step = inflate(&mut self.state, data, &mut self.buffer, MZFlush::None);
            data = data.get(step.bytes_consumed..).unwrap_or_default();
            self.size = self.size.saturating_add(step.bytes_written as u64);
            if self.size > MAX_SIZE {
                return Err(ParseStop::Output);
            }
            let written = self.buffer.get(..step.bytes_written).unwrap_or_default();
            self.writer.write(written).map_err(not_stored)?;
            match step.status {
                Ok(MZStatus::StreamEnd) => self.ended = Some(true),
                // Sem espaço para mais, volta-se a pedir; sem mais nada para dar, espera-se pelo resto.
                Ok(_) if step.bytes_written == self.buffer.len() || !data.is_empty() => {
                    if step.bytes_written == 0 && step.bytes_consumed == 0 {
                        self.ended = Some(false);
                    }
                }
                Ok(_) | Err(MZError::Buf) => return Ok(()),
                Err(_) => self.ended = Some(false),
            }
        }
        Ok(())
    }

    fn finish(self) -> Option<ObjectWriter<File>> {
        (self.ended == Some(true)).then_some(self.writer)
    }
}

fn random() -> Result<[u8; 32], ParseStop> {
    let mut key = [0; 32];
    getrandom::fill(&mut key).map_err(|_| ParseStop::WorkerFailed)?;
    Ok(key)
}

fn not_stored(error: VaultError) -> ParseStop {
    report(&error);
    ParseStop::NotStored
}
