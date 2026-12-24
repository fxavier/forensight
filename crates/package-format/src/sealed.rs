//! O pacote cifrado: cabeçalho e segmentos de 1 MiB, cada um com a sua etiqueta.
//!
//! A mesma construção dos objetos do cofre, STREAM sobre AES-256-GCM, mas com a chave derivada de um
//! código aleatório de 128 bits, que segue por outra via. Como o código não é escolhido por ninguém,
//! não há o que adivinhar e basta HKDF.

use std::io::{self, Read, Write};

use aead_stream::{NewStream, Nonce, StreamBE32, StreamPrimitive};
use aes_gcm::{Aes256Gcm, KeyInit};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

/// Conteúdo de cada segmento, exceto o último, que pode ter menos.
const SEGMENT: usize = 1024 * 1024;
const TAG: usize = 16;
const MAGIC: &[u8; 8] = b"FSPKG\x00\x00\x01";
const SALT: usize = 32;
const HEADER: usize = MAGIC.len() + SALT;
const CODE: usize = 16;
const INFO: &[u8] = b"forensight/package/v1";

type Stream = StreamBE32<Aes256Gcm>;

fn internal() -> io::Error {
    io::Error::other("package cipher failed")
}

/// O sal é de cada pacote, por isso a chave e o nonce também: nenhum par se repete.
fn stream(code: &[u8; CODE], header: &[u8; HEADER]) -> io::Result<Stream> {
    let mut derived = Zeroizing::new([0; 39]);
    Hkdf::<Sha256>::new(Some(header), code)
        .expand(INFO, derived.as_mut_slice())
        .map_err(|_| internal())?;
    let (key, nonce) = derived.split_at(32);
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| internal())?;
    let nonce = Nonce::<Aes256Gcm, Stream>::try_from(nonce).map_err(|_| internal())?;
    Ok(Stream::from_aead(cipher, &nonce))
}

/// Se um ficheiro que começa assim é um pacote cifrado.
#[must_use]
pub fn is_sealed(start: &[u8]) -> bool {
    start.starts_with(MAGIC)
}

/// Em grupos fáceis de copiar à mão, como o código de recuperação.
fn written(code: &[u8; CODE]) -> Zeroizing<String> {
    let mut text = Zeroizing::new(String::with_capacity(CODE * 5 / 2));
    for (index, byte) in code.iter().enumerate() {
        if index > 0 && index % 2 == 0 {
            text.push('-');
        }
        for digit in [byte >> 4, byte & 15] {
            text.extend(char::from_digit(u32::from(digit), 16));
        }
    }
    text
}

/// Maiúsculas, espaços e hífenes não contam. `None` se não for um código.
fn parse(text: &str) -> Option<Zeroizing<[u8; CODE]>> {
    let mut code = Zeroizing::new([0; CODE]);
    let mut digits = text
        .chars()
        .filter(|letter| *letter != '-' && !letter.is_whitespace())
        .map(|letter| {
            letter
                .to_digit(16)
                .and_then(|digit| u8::try_from(digit).ok())
        });
    for byte in code.iter_mut() {
        *byte = digits.next()?? << 4 | digits.next()??;
    }
    digits.next().is_none().then_some(code)
}

/// Cifra o que lhe escrevem. Sem [`Sealer::finish`], o que ficou não se abre.
pub(crate) struct Sealer<W> {
    output: W,
    stream: Stream,
    position: u32,
    /// Nunca cresce: crescer deixaria uma cópia do conteúdo por apagar.
    segment: Zeroizing<Vec<u8>>,
}

impl<W: Write> Sealer<W> {
    /// Devolve também o código, que não fica em mais lado nenhum.
    pub(crate) fn new(mut output: W) -> io::Result<(Self, Zeroizing<String>)> {
        let mut code = Zeroizing::new([0; CODE]);
        getrandom::fill(code.as_mut_slice()).map_err(|_| internal())?;
        let mut header = [0; HEADER];
        let (magic, salt) = header.split_at_mut(MAGIC.len());
        magic.copy_from_slice(MAGIC);
        getrandom::fill(salt).map_err(|_| internal())?;
        output.write_all(&header)?;
        let sealer = Self {
            output,
            stream: stream(&code, &header)?,
            position: 0,
            segment: Zeroizing::new(Vec::with_capacity(SEGMENT + TAG)),
        };
        Ok((sealer, written(&code)))
    }

    pub(crate) fn finish(mut self) -> io::Result<W> {
        self.emit(true)?;
        Ok(self.output)
    }

    fn emit(&mut self, last: bool) -> io::Result<()> {
        self.stream
            .encrypt_in_place(self.position, last, &[], &mut *self.segment)
            .map_err(|_| internal())?;
        self.output.write_all(&self.segment)?;
        self.segment.clear();
        Ok(())
    }
}

impl<W: Write> Write for Sealer<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        // Um segmento cheio só sai quando há mais conteúdo: o último leva outra marca.
        if self.segment.len() == SEGMENT && !data.is_empty() {
            self.emit(false)?;
            self.position = self.position.checked_add(1).ok_or_else(internal)?;
        }
        let room = SEGMENT.saturating_sub(self.segment.len()).min(data.len());
        let (now, _) = data.split_at(room);
        self.segment.extend_from_slice(now);
        Ok(room)
    }

    /// Um segmento por acabar não pode sair.
    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

/// Decifra um pacote. Só entrega segmentos já autenticados; um erro
/// [`io::ErrorKind::InvalidData`] diz que o código não é o deste pacote ou que ele foi alterado.
pub struct Opener<R> {
    input: R,
    stream: Stream,
    position: u32,
    segment: Zeroizing<Vec<u8>>,
    given: usize,
    /// O primeiro byte do segmento seguinte, que diz se o atual é o último.
    carried: Option<u8>,
    done: bool,
}

fn rejected() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

impl<R: Read> Opener<R> {
    /// # Errors
    /// `InvalidData` se não for um pacote cifrado ou se `code` não tiver a forma de um código; e os
    /// de leitura.
    pub fn new(mut input: R, code: &str) -> io::Result<Self> {
        let mut header = [0; HEADER];
        input.read_exact(&mut header)?;
        let code = parse(code).filter(|_| is_sealed(&header));
        Ok(Self {
            stream: stream(&*code.ok_or_else(rejected)?, &header)?,
            input,
            position: 0,
            segment: Zeroizing::new(Vec::with_capacity(SEGMENT + TAG + 1)),
            given: 0,
            carried: None,
            done: false,
        })
    }

    fn advance(&mut self) -> io::Result<()> {
        self.segment.clear();
        self.segment.extend(self.carried.take());
        self.given = 0;
        let room = (SEGMENT + TAG + 1).saturating_sub(self.segment.len()) as u64;
        self.input
            .by_ref()
            .take(room)
            .read_to_end(&mut self.segment)?;
        if self.segment.len() > SEGMENT + TAG {
            self.carried = self.segment.pop();
        }
        self.done = self.carried.is_none();
        self.stream
            .decrypt_in_place(self.position, self.done, &[], &mut *self.segment)
            .map_err(|_| rejected())?;
        if !self.done {
            self.position = self.position.checked_add(1).ok_or_else(rejected)?;
        }
        Ok(())
    }
}

impl<R: Read> Read for Opener<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.given == self.segment.len() {
            if self.done {
                return Ok(0);
            }
            self.advance().inspect_err(|_| {
                // Quem insistir em ler não recebe o que não se confirmou.
                self.done = true;
            })?;
        }
        let ready = self.segment.get(self.given..).unwrap_or_default();
        let count = ready.len().min(buffer.len());
        let (now, _) = ready.split_at(count);
        let (target, _) = buffer.split_at_mut(count);
        target.copy_from_slice(now);
        self.given = self.given.saturating_add(count);
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seal(content: &[u8]) -> (Vec<u8>, String) {
        let (mut sealer, code) = Sealer::new(Vec::new()).unwrap();
        sealer.write_all(content).unwrap();
        (sealer.finish().unwrap(), code.to_string())
    }

    fn open(sealed: &[u8], code: &str) -> io::Result<Vec<u8>> {
        let mut content = Vec::new();
        Opener::new(sealed, code)?.read_to_end(&mut content)?;
        Ok(content)
    }

    #[test]
    fn every_size_comes_back_equal() {
        for size in [0, 1, SEGMENT - 1, SEGMENT, SEGMENT + 1, 2 * SEGMENT + 5] {
            let content: Vec<u8> = (0..size).map(|i| (i / 251 + i) as u8).collect();
            let (sealed, code) = seal(&content);
            assert_eq!(
                sealed.len(),
                HEADER + size + size.div_ceil(SEGMENT).max(1) * TAG
            );
            assert_eq!(open(&sealed, &code).unwrap(), content, "{size}");
        }
    }

    #[test]
    fn a_sealed_package_that_changed_does_not_open() {
        let content: Vec<u8> = (0..2 * SEGMENT + 5).map(|i| (i / 7) as u8).collect();
        let (sealed, code) = seal(&content);
        let refused = |changed: &[u8]| {
            let error = open(changed, &code).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        };
        for at in [0, 8, 39, 40, HEADER + SEGMENT, sealed.len() - 1] {
            let mut changed = sealed.clone();
            changed[at] ^= 1;
            refused(&changed);
        }
        // Cortado num limite de segmento, com um a mais, repetido e trocado.
        let whole = SEGMENT + TAG;
        refused(&sealed[..HEADER + whole]);
        refused(&sealed[..HEADER + 2 * whole]);
        refused(&[&*sealed, b"x"].concat());
        let (header, body) = sealed.split_at(HEADER);
        let (one, rest) = body.split_at(whole);
        let (two, three) = rest.split_at(whole);
        refused(&[header, two, one, three].concat());
        refused(&[header, one, one, two, three].concat());
        refused(&[header, one, three].concat());
    }

    #[test]
    fn only_its_own_code_opens_a_package() {
        let (sealed, code) = seal(b"abc");
        assert_eq!(code.len(), 39);
        let (_, other) = seal(b"abc");
        for wrong in ["", "x", &other, &code[..38], &format!("{code}0"), "ç"] {
            let error = open(&sealed, wrong).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{wrong}");
        }
        for same in [code.to_uppercase(), code.replace('-', " "), code.clone()] {
            assert_eq!(open(&sealed, &same).unwrap(), b"abc");
        }
    }

    /// Um pacote entregue hoje tem de se abrir em qualquer versão futura. Calculado também à parte.
    #[test]
    fn the_derivation_never_changes() {
        let mut header = [7; HEADER];
        header[..8].copy_from_slice(MAGIC);
        let mut sealed = Vec::new();
        stream(&[7; CODE], &header)
            .unwrap()
            .encrypt_in_place(0, true, &[], &mut sealed)
            .unwrap();
        let tag: String = sealed.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(tag, "c3c2108d37059af228b536d19b7eb3d2");
    }
}
