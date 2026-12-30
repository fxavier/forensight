//! O DEFLATE (RFC 1951), que os ZIP e os PDF usam.

use miniz_oxide::inflate::{
    TINFLStatus,
    core::{
        DecompressorOxide, decompress,
        inflate_flags::{TINFL_FLAG_HAS_MORE_INPUT, TINFL_FLAG_STOP_ON_BLOCK_BOUNDARY},
    },
};

use crate::out::{Out, Stop};

/// A janela (RFC 1951, 2).
const WINDOW: usize = 32 << 10;
/// Começar um bloco (3.2.3) também é trabalho: fazer as tabelas dele leva umas 80 mil instruções, mesmo que não traga
/// nada.
const BLOCK: usize = 512;

pub(crate) struct Inflate {
    state: Box<DecompressorOxide>,
    window: Vec<u8>,
    at: usize,
}

impl Default for Inflate {
    fn default() -> Self {
        Self {
            state: Box::default(),
            window: vec![0; WINDOW],
            at: 0,
        }
    }
}

impl Inflate {
    /// Junta a `to` o que sair de `input`, e conta-o. Dá os bytes que usou, e se chegou ao fim. `more` diz que ainda
    /// há mais para ler depois destes.
    pub fn step(
        &mut self,
        input: &[u8],
        more: bool,
        to: &mut Vec<u8>,
        out: &mut Out<'_>,
    ) -> Result<(usize, bool), Stop> {
        let mut flags = TINFL_FLAG_STOP_ON_BLOCK_BOUNDARY;
        if more {
            flags |= TINFL_FLAG_HAS_MORE_INPUT;
        }
        let (status, read, written) =
            decompress(&mut self.state, input, &mut self.window, self.at, flags);
        let new = self.window.get(self.at..self.at + written);
        to.extend_from_slice(new.ok_or(Stop::Broken)?);
        self.at = (self.at + written) % WINDOW;
        out.work(written)?;
        match status {
            TINFLStatus::Done => return Ok((read, true)),
            TINFLStatus::BlockBoundary => out.work(BLOCK)?,
            TINFLStatus::HasMoreOutput => {}
            TINFLStatus::NeedsMoreInput if more => {}
            _ => return Err(Stop::Broken),
        }
        Ok((read, false))
    }
}
