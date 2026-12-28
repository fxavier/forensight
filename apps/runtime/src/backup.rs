//! Backups de iPhone: abrir um cifrado, e ler os seus ficheiros já decifrados.
//!
//! O cofre guarda os ficheiros como vieram. Decifram-se só enquanto se leem: uma cópia em claro
//! dobraria o disco que um telefone ocupa. Quem interpreta o `Manifest.plist` é o parser, no seu
//! processo; o broker só recebe dele os três valores de que precisa.

use std::{collections::HashMap, fs::File, sync::atomic::AtomicBool};

use keys::{BACKUP_BLOCK, BackupError, BackupFileKey, BackupKeys};
use parser_sqlite::wire::{Decoder, Event, Owned};
use protocol::{Id, OpenBackupRequest, OpenedBackup, ParseSource, ParseStop, Parser, SEGMENT};
use vault::{ObjectReader, Vault, VaultError};
use zeroize::Zeroizing;

use crate::parse::{self, analyse};

/// O maior dos três valores que se guardam do `Manifest.plist`.
const MAX_VALUE: usize = 64 * 1024;
const BLOCK: u64 = BACKUP_BLOCK as u64;

/// Um objeto do cofre, decifrado se for de um backup cifrado.
pub(crate) struct Input {
    reader: ObjectReader<File>,
    key: Option<BackupFileKey>,
    size: u64,
    /// O último bloco cifrado de cada segmento já lido: é dele que o seguinte precisa.
    tails: HashMap<u32, [u8; BACKUP_BLOCK]>,
}

impl Input {
    pub(crate) fn new(
        reader: ObjectReader<File>,
        key: Option<BackupFileKey>,
    ) -> Result<Self, VaultError> {
        let size = reader.size();
        let mut input = Self::sized(reader, key, size);
        if input.key.is_some() {
            // O que sobra de um bloco não se decifra.
            input.size -= input.size % BLOCK;
            input.size -= input.padding()?;
        }
        Ok(input)
    }

    /// De um que já se abriu com [`Input::new`], e que deu este tamanho: não se volta a ler o fim.
    fn sized(reader: ObjectReader<File>, key: Option<BackupFileKey>, size: u64) -> Self {
        Self {
            reader,
            key,
            size,
            tails: HashMap::new(),
        }
    }

    /// Bytes a mais no fim. Zero se não estiver como a Apple o deixa: então não se corta nada.
    fn padding(&mut self) -> Result<u64, VaultError> {
        let Some(last) = self.size.checked_sub(1) else {
            return Ok(0);
        };
        let index = u32::try_from(last / SEGMENT).map_err(|_| VaultError::Integrity)?;
        let end = self.end(index)?;
        let count = end.last().copied().unwrap_or_default();
        let padded = (1..=BACKUP_BLOCK).contains(&usize::from(count))
            && end
                .iter()
                .rev()
                .take(count.into())
                .all(|byte| *byte == count);
        Ok(if padded { count.into() } else { 0 })
    }

    /// O fim decifrado, de que só conta o último bloco. Ele só precisa do anterior, que quase sempre está no
    /// mesmo segmento: então não se lê outro.
    fn end(&mut self, index: u32) -> Result<Zeroizing<Vec<u8>>, VaultError> {
        let segment = self.reader.segment(index)?;
        let left = self.size.saturating_sub(u64::from(index) * SEGMENT);
        let whole = usize::try_from(left)
            .ok()
            .and_then(|left| segment.get(..left));
        let blocks = whole.and_then(<[u8]>::last_chunk::<{ 2 * BACKUP_BLOCK }>);
        let (Some(blocks), Some(key)) = (blocks, &self.key) else {
            return self.segment(index);
        };
        let mut end = Zeroizing::new(blocks.to_vec());
        key.decrypt(&[0; BACKUP_BLOCK], &mut end);
        Ok(end)
    }

    pub(crate) const fn size(&self) -> u64 {
        self.size
    }

    pub(crate) fn segment(&mut self, index: u32) -> Result<Zeroizing<Vec<u8>>, VaultError> {
        let mut segment = self.reader.segment(index)?;
        let Some(key) = &self.key else {
            return Ok(segment);
        };
        let before = match index.checked_sub(1) {
            None => [0; BACKUP_BLOCK],
            Some(previous) => match self.tails.get(&previous) {
                Some(tail) => *tail,
                None => tail(&self.reader.segment(previous)?).ok_or(VaultError::Integrity)?,
            },
        };
        if let Some(tail) = tail(&segment) {
            self.tails.insert(index, tail);
        }
        key.decrypt(&before, &mut segment);
        let left = self.size.saturating_sub(u64::from(index) * SEGMENT);
        segment.truncate(usize::try_from(left).unwrap_or(usize::MAX));
        Ok(segment)
    }
}

fn tail(segment: &[u8]) -> Option<[u8; BACKUP_BLOCK]> {
    segment.last_chunk().copied()
}

/// Um caso com o cofre aberto.
pub(crate) struct CaseVault<'a> {
    pub vault: &'a Vault,
    pub case_id: Id,
    pub key: &'a [u8; 32],
}

impl CaseVault<'_> {
    pub(crate) fn reader(&self, source: &ParseSource) -> Result<ObjectReader<File>, ParseStop> {
        let reader = self.vault.open(self.case_id, source.object_id, self.key);
        let reader = reader.map_err(parse::lost)?;
        // Outro tamanho é outro objeto.
        if reader.size() == source.size_bytes {
            Ok(reader)
        } else {
            Err(ParseStop::Altered)
        }
    }

    /// Abre um objeto, e o que o decifra se for de um backup cifrado.
    pub(crate) fn open(&self, source: &ParseSource) -> Result<Input, ParseStop> {
        let (reader, key) = self.parts(source)?;
        Input::new(reader, key).map_err(parse::lost)
    }

    /// Volta a abrir um que já se abriu, e que deu este tamanho.
    pub(crate) fn reopen(&self, source: &ParseSource, size: u64) -> Result<Input, ParseStop> {
        let (reader, key) = self.parts(source)?;
        Ok(Input::sized(reader, key, size))
    }

    /// O tamanho decifrado de um ficheiro. `None` se não se consegue abrir, ou se está selado com alguma coisa
    /// e não há nada para decifrar: esse não está vazio. Um vazio cifrado é só um bloco de enchimento.
    pub(crate) fn plain_size(&self, source: &ParseSource) -> Option<u64> {
        let size = self.open(source).ok()?.size();
        (size > 0 || matches!(source.size_bytes, 0 | BLOCK)).then_some(size)
    }

    fn parts(
        &self,
        source: &ParseSource,
    ) -> Result<(ObjectReader<File>, Option<BackupFileKey>), ParseStop> {
        let reader = self.reader(source)?;
        let key = match &source.cipher {
            None => None,
            Some(cipher) => {
                let sealed = cipher.keys.as_deref().ok_or(ParseStop::KeyMissing)?;
                let sealed = hex::decode(sealed).map_err(|_| ParseStop::KeyMissing)?;
                let keys = BackupKeys::open(self.key, &sealed);
                let keys = keys.map_err(|_| ParseStop::KeyMissing)?;
                let file_key = hex::decode(&cipher.file_key).map_err(|_| ParseStop::KeyMissing)?;
                Some(keys.file_key(&file_key).ok_or(ParseStop::KeyMissing)?)
            }
        };
        Ok((reader, key))
    }

    /// Lê o `Manifest.plist`, abre as chaves se o backup estiver cifrado, e abre o `Manifest.db`. Se o
    /// `Manifest.plist` não se percebe, a base lê-se como qualquer outra, e nenhum backup se deu por aberto.
    pub(crate) fn open_backup(
        &self,
        database: &ParseSource,
        backup: &OpenBackupRequest,
        cancelled: &AtomicBool,
    ) -> Result<(Input, Option<OpenedBackup>), ParseStop> {
        let manifest = Manifest::read(self.open(&backup.manifest)?, cancelled);
        let plain = |key| Input::new(self.reader(database)?, key).map_err(parse::lost);
        let manifest = match manifest {
            Ok(manifest) => manifest,
            Err(ParseStop::Cancelled) => return Err(ParseStop::Cancelled),
            Err(_) => Manifest::default(),
        };
        let keybag = match (manifest.encrypted, manifest.keybag) {
            (Some(true), Some(keybag)) => keybag,
            (Some(false), _) => return Ok((plain(None)?, Some(OpenedBackup { keys: None }))),
            _ => return Ok((plain(None)?, None)),
        };
        let password = backup.password.as_ref().ok_or(ParseStop::PasswordNeeded)?;
        let keys = BackupKeys::unlock(&keybag, password.expose().as_bytes());
        let keys = keys.map_err(|error| match error {
            BackupError::Malformed => ParseStop::NotABackup,
            BackupError::WrongPassword => ParseStop::PasswordWrong,
        })?;
        // Antes do iOS 10.2, o `Manifest.db` de um backup cifrado não o está.
        let key = match manifest.key {
            Some(key) => Some(keys.file_key(&key).ok_or(ParseStop::KeyMissing)?),
            None => None,
        };
        let sealed = keys.seal(self.key);
        let sealed = sealed.map_err(|_| ParseStop::WorkerFailed)?;
        let opened = OpenedBackup {
            keys: Some(hex::encode(sealed)),
        };
        Ok((plain(key)?, Some(opened)))
    }
}

/// O que se usa do `Manifest.plist`.
#[derive(Default)]
struct Manifest {
    encrypted: Option<bool>,
    keybag: Option<Vec<u8>>,
    key: Option<Vec<u8>>,
}

impl Manifest {
    /// Quem o interpreta é o parser. O que ele diz não é de confiança: conta só o primeiro de cada um.
    fn read(input: Input, cancelled: &AtomicBool) -> Result<Self, ParseStop> {
        let mut manifest = Self::default();
        let (mut decoder, mut block) = (Decoder::default(), Vec::new());
        let mut output = |more: bool, part: &[u8]| {
            // Só é maior se um valor o for.
            if block.len().saturating_add(part.len()) > 64 << 20 {
                return None;
            }
            block.extend_from_slice(part);
            if !more {
                let block = std::mem::take(&mut block);
                let decoded = decoder.decode(&block, |_, event| {
                    if let Event::Row { values, .. } = event {
                        manifest.take(values);
                    }
                });
                decoded.ok()?;
            }
            Some(())
        };
        let stop = analyse(
            Parser::Plist,
            &mut [Some(input)],
            cancelled,
            &mut output,
            &mut |_| {},
        );
        match stop {
            // Se ficou a meio, ou com avisos, o que faltar vê-se a seguir.
            None => Ok(manifest),
            Some(stop) => Err(stop),
        }
    }

    fn take(&mut self, values: Vec<Owned>) {
        let Ok([Owned::Text(path), _, value]) = <[Owned; 3]>::try_from(values) else {
            return;
        };
        let bytes = |slot: &mut Option<Vec<u8>>, value| {
            if let Owned::Blob(bytes) = value
                && slot.is_none()
                && bytes.len() <= MAX_VALUE
            {
                *slot = Some(bytes);
            }
        };
        match (&*path, value) {
            (b"IsEncrypted", Owned::Int(value)) if self.encrypted.is_none() => {
                self.encrypted = Some(value != 0);
            }
            (b"BackupKeyBag", value) => bytes(&mut self.keybag, value),
            (b"ManifestKey", value) => bytes(&mut self.key, value),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Seek as _, Write as _};

    use aes::{
        Aes256, Block,
        cipher::{BlockCipherEncrypt as _, KeyInit as _},
    };
    use vault::ObjectWriter;

    use super::*;

    const FILE_KEY: [u8; 32] = [3; 32];

    /// AES-256-CBC, com o enchimento da Apple se `padded`.
    fn encrypt(plain: &[u8], padded: bool) -> Vec<u8> {
        let mut data = plain.to_vec();
        if padded {
            let count = BACKUP_BLOCK - plain.len() % BACKUP_BLOCK;
            data.extend(std::iter::repeat_n(count as u8, count));
        }
        let cipher = Aes256::new(&FILE_KEY.into());
        let mut before = [0; BACKUP_BLOCK];
        for block in data.as_chunks_mut::<BACKUP_BLOCK>().0 {
            let mut mixed = Block::from(std::array::from_fn(|i| block[i] ^ before[i]));
            cipher.encrypt_block(&mut mixed);
            *block = mixed.into();
            before = *block;
        }
        data
    }

    fn input(content: &[u8], encrypted: bool) -> Input {
        let object = Id::random();
        let mut file = tempfile::tempfile().unwrap();
        let mut writer = ObjectWriter::new(Vec::new(), &[7; 32], object).unwrap();
        writer.write(content).unwrap();
        file.write_all(&writer.finish().unwrap().1).unwrap();
        file.rewind().unwrap();
        let reader = ObjectReader::new(file, &[7; 32], object).unwrap();
        Input::new(reader, encrypted.then(|| FILE_KEY.into())).unwrap()
    }

    fn read(input: &mut Input, order: impl Fn(&mut Vec<u32>)) -> Vec<u8> {
        let mut indexes: Vec<_> = (0..input.size().div_ceil(SEGMENT) as u32).collect();
        order(&mut indexes);
        let mut parts: Vec<_> = indexes
            .iter()
            .map(|index| (*index, input.segment(*index).unwrap().to_vec()))
            .collect();
        parts.sort_unstable();
        parts.into_iter().flat_map(|(_, part)| part).collect()
    }

    /// IOS-001: o ficheiro decifrado é o original, seja qual for o tamanho e a ordem por que se lê.
    #[test]
    fn a_file_of_an_encrypted_backup_comes_back_equal_from_any_place() {
        let segment = SEGMENT as usize;
        for size in [
            0,
            1,
            15,
            16,
            17,
            segment - 16,
            segment - 1,
            segment,
            segment + 1,
            3 * segment + 5,
        ] {
            let plain: Vec<_> = (0..size).map(|i| (i / 251 + i) as u8).collect();
            let sealed = encrypt(&plain, true);
            for order in [|_: &mut Vec<u32>| {}, |all: &mut Vec<u32>| all.reverse()] {
                let mut input = input(&sealed, true);
                assert_eq!(input.size(), size as u64);
                assert!(read(&mut input, order) == plain, "{size}");
                // Aberto outra vez, sem procurar o fim.
                let mut again = Input::sized(input.reader, input.key, size as u64);
                assert!(read(&mut again, order) == plain, "{size}");
            }
        }
        // Sem o enchimento da Apple não se corta nada.
        let plain = vec![0xab; 64];
        assert!(read(&mut input(&encrypt(&plain, false), true), |_| {}) == plain);
        // Um cortado a meio de um bloco dá os blocos inteiros.
        let cut = &encrypt(&plain, true)[..70];
        assert!(read(&mut input(cut, true), |_| {}) == plain);
        // Sem chave, é o que foi selado.
        assert!(read(&mut input(cut, false), |_| {}) == cut);
    }
}
