//! O que se lê de um ficheiro: o princípio, e o fim só quando faz falta.

use std::cell::OnceCell;

use parser_api::ReadAt;

use crate::{HEAD, TAIL};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Miss {
    /// O cofre não deu os bytes: é preciso voltar a pedir o ficheiro.
    Unreadable,
    /// Está fora do que se lê, ou do ficheiro.
    Unseen,
}

pub(crate) struct File<'a> {
    source: &'a dyn ReadAt,
    size: u64,
    head: Vec<u8>,
    /// Onde começa, e os bytes até ao fim do ficheiro.
    end: OnceCell<(u64, Vec<u8>)>,
}

impl<'a> File<'a> {
    pub fn open(source: &'a dyn ReadAt) -> Result<Self, Miss> {
        let size = source.size();
        Ok(Self {
            source,
            size,
            head: read(source, 0, size.min(HEAD))?,
            end: OnceCell::new(),
        })
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn head(&self) -> &[u8] {
        &self.head
    }

    /// O princípio é o ficheiro todo.
    pub fn whole(&self) -> bool {
        self.size <= HEAD
    }

    /// O fim do ficheiro, e onde começa. Se tocar no princípio, vem tudo junto, a partir de 0: nada se lê
    /// nem se conta duas vezes.
    pub fn end(&self) -> Result<(u64, &[u8]), Miss> {
        if self.whole() {
            return Ok((0, &self.head));
        }
        if self.end.get().is_none() {
            let start = self.end_start();
            let mut data = Vec::new();
            if start == 0 {
                data.extend_from_slice(&self.head);
            }
            let from = start.max(HEAD);
            data.append(&mut read(
                self.source,
                from,
                self.size.saturating_sub(from),
            )?);
            // Só aqui se escreve, e estava vazio.
            let _ = self.end.set((start, data));
        }
        let (start, data) = self.end.get().ok_or(Miss::Unseen)?;
        Ok((*start, data))
    }

    fn end_start(&self) -> u64 {
        if self.size <= HEAD + TAIL {
            0
        } else {
            self.size - TAIL
        }
    }

    /// Os bytes em `at`, se estiverem no que se lê. Só vai buscar o fim se eles lá estiverem.
    pub fn get(&self, at: u64, length: u64) -> Result<&[u8], Miss> {
        let stop = at.checked_add(length).ok_or(Miss::Unseen)?;
        if stop <= self.head.len() as u64 {
            return slice(&self.head, at, stop);
        }
        if stop > self.size || at < self.end_start() {
            return Err(Miss::Unseen);
        }
        let (start, data) = self.end()?;
        slice(data, at - start, stop - start)
    }

    pub fn array<const N: usize>(&self, at: u64) -> Result<[u8; N], Miss> {
        array(self.get(at, N as u64)?, 0).ok_or(Miss::Unseen)
    }

    /// De `at` até onde se consegue ver.
    pub fn from(&self, at: u64) -> Result<&[u8], Miss> {
        let (start, data) = self.end()?;
        match at.checked_sub(start) {
            Some(at) => slice(data, at, data.len() as u64),
            None => slice(&self.head, at, self.head.len() as u64),
        }
    }
}

fn read(source: &dyn ReadAt, at: u64, length: u64) -> Result<Vec<u8>, Miss> {
    // Nunca passa de HEAD nem de TAIL.
    let mut data = vec![0; usize::try_from(length).map_err(|_| Miss::Unseen)?];
    source
        .read_at(at, &mut data)
        .map_err(|_| Miss::Unreadable)?;
    Ok(data)
}

fn slice(data: &[u8], at: u64, stop: u64) -> Result<&[u8], Miss> {
    let range = usize::try_from(at).ok().zip(usize::try_from(stop).ok());
    range
        .and_then(|(at, stop)| data.get(at..stop))
        .ok_or(Miss::Unseen)
}

pub(crate) fn array<const N: usize>(data: &[u8], at: usize) -> Option<[u8; N]> {
    data.get(at..)?.first_chunk().copied()
}

pub(crate) fn le16(data: &[u8], at: usize) -> Option<u16> {
    array(data, at).map(u16::from_le_bytes)
}

pub(crate) fn le32(data: &[u8], at: usize) -> Option<u32> {
    array(data, at).map(u32::from_le_bytes)
}

pub(crate) fn be32(data: &[u8], at: usize) -> Option<u32> {
    array(data, at).map(u32::from_be_bytes)
}

/// Se em `at` estão estes bytes.
pub(crate) fn has(data: &[u8], at: usize, bytes: &[u8]) -> bool {
    data.get(at..).is_some_and(|data| data.starts_with(bytes))
}

/// Onde começa, a partir de `from`, a primeira vez que estes bytes aparecem.
pub(crate) fn find(data: &[u8], from: usize, bytes: &[u8]) -> Option<usize> {
    let at = data
        .get(from..)?
        .windows(bytes.len())
        .position(|window| window == bytes)?;
    Some(from + at)
}
