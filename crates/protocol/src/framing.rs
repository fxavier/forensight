//! Os dois formatos do canal: NDJSON (aplicação ↔ broker) e frames binários (broker ↔ workers).

use std::{
    fmt,
    io::{self, BufRead, Read, Write},
};

use serde::Serialize;

/// Tamanho máximo de uma linha, com o fim de linha, ou do conteúdo de um frame.
pub const MAX_MESSAGE: usize = 1024 * 1024;

/// Porque a leitura ou escrita falhou. Depois de um erro o canal não é recuperável.
#[derive(Debug)]
pub enum FramingError {
    Io(io::Error),
    TooLarge,
    Truncated,
    UnknownKind,
    Unencodable,
}

impl fmt::Display for FramingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "channel error: {error}"),
            Self::TooLarge => f.write_str("message too large"),
            Self::Truncated => f.write_str("message truncated"),
            Self::UnknownKind => f.write_str("unknown frame type"),
            Self::Unencodable => f.write_str("message cannot be encoded"),
        }
    }
}

impl std::error::Error for FramingError {}

impl From<io::Error> for FramingError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            Self::Truncated
        } else {
            Self::Io(error)
        }
    }
}

/// Lê uma linha, sem o fim de linha. `None` se o canal fechou entre mensagens.
///
/// # Errors
/// Se a linha exceder [`MAX_MESSAGE`], se o canal fechar a meio ou se a leitura falhar.
pub fn read_line(input: &mut impl BufRead) -> Result<Option<Vec<u8>>, FramingError> {
    let mut line = Vec::new();
    input
        .by_ref()
        .take(MAX_MESSAGE as u64)
        .read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    if line.pop_if(|last| *last == b'\n').is_some() {
        Ok(Some(line))
    } else if line.len() == MAX_MESSAGE {
        Err(FramingError::TooLarge)
    } else {
        Err(FramingError::Truncated)
    }
}

/// Escreve uma mensagem numa linha e envia-a já.
///
/// # Errors
/// Se a mensagem exceder [`MAX_MESSAGE`] ou se a escrita falhar. Uma mensagem recusada por ser
/// grande não chega a ser escrita, por isso o canal continua utilizável.
pub fn write_message(
    output: &mut impl Write,
    message: &impl Serialize,
) -> Result<(), FramingError> {
    // O JSON compacto escapa os fins de linha dentro dos textos: há só um, no fim.
    let mut line = serde_json::to_vec(message).map_err(|_| FramingError::Unencodable)?;
    line.push(b'\n');
    if line.len() > MAX_MESSAGE {
        return Err(FramingError::TooLarge);
    }
    output.write_all(&line)?;
    output.flush()?;
    Ok(())
}

/// O que um frame transporta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    /// Um envelope JSON.
    Control,
    /// Bytes do objeto aberto.
    Data,
}

/// Frame binário: 1 byte de tipo, 4 bytes de comprimento em little-endian e o conteúdo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub kind: FrameKind,
    pub payload: Vec<u8>,
}

/// Lê um frame. `None` se o canal fechou entre frames.
///
/// # Errors
/// Se o tipo for desconhecido, o conteúdo exceder [`MAX_MESSAGE`] ou o canal fechar a meio.
pub fn read_frame(input: &mut impl BufRead) -> Result<Option<Frame>, FramingError> {
    if input.fill_buf()?.is_empty() {
        return Ok(None);
    }
    let mut kind = [0; 1];
    let mut length = [0; 4];
    input.read_exact(&mut kind)?;
    let kind = match kind {
        [1] => FrameKind::Control,
        [2] => FrameKind::Data,
        _ => return Err(FramingError::UnknownKind),
    };
    input.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length);
    // Verificado antes de reservar memória: o comprimento vem do outro processo.
    let size = usize::try_from(length).map_err(|_| FramingError::TooLarge)?;
    if size > MAX_MESSAGE {
        return Err(FramingError::TooLarge);
    }
    let mut payload = vec![0; size];
    input.read_exact(&mut payload)?;
    Ok(Some(Frame { kind, payload }))
}

/// Escreve um frame e envia-o já.
///
/// # Errors
/// Se o conteúdo exceder [`MAX_MESSAGE`] ou se a escrita falhar.
pub fn write_frame(
    output: &mut impl Write,
    kind: FrameKind,
    payload: &[u8],
) -> Result<(), FramingError> {
    if payload.len() > MAX_MESSAGE {
        return Err(FramingError::TooLarge);
    }
    let length = u32::try_from(payload.len()).map_err(|_| FramingError::TooLarge)?;
    let kind = match kind {
        FrameKind::Control => 1,
        FrameKind::Data => 2,
    };
    output.write_all(&[kind])?;
    output.write_all(&length.to_le_bytes())?;
    output.write_all(payload)?;
    output.flush()?;
    Ok(())
}
