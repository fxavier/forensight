//! Vista de páginas: base sozinha ou base + WAL confirmado.
use crate::raw::{Enc, be16, be32};
use crate::wal::WalIndex;
use crate::{ReadAt, ReadError};

pub struct View<'a, D: ReadAt + ?Sized, W: ReadAt + ?Sized> {
    db: &'a D,
    wal: Option<(&'a W, &'a WalIndex)>,
    pub ps: usize,
    pub usable: usize,
    pub pages: u32,
    pub enc: Enc,
    pub freelist: u32,
    pub auto_vacuum: bool,
    /// Páginas anunciadas que não cabem no material disponível.
    pub missing: u32,
}

impl<'a, D: ReadAt + ?Sized, W: ReadAt + ?Sized> View<'a, D, W> {
    pub fn open(db: &'a D, wal: Option<(&'a W, &'a WalIndex)>) -> Option<Self> {
        let mut h = [0u8; 100];
        match wal.and_then(|(w, i)| i.pages.get(&1).map(|o| (w, *o))) {
            Some((w, o)) => w.read_at(o, &mut h).ok()?,
            None => db.read_at(0, &mut h).ok()?,
        }
        if h.get(..16)? != b"SQLite format 3\0" {
            return None;
        }
        let ps = match be16(&h, 16)? {
            1 => 65536usize,
            n => usize::from(n),
        };
        if !(512..=65536).contains(&ps) || !ps.is_power_of_two() {
            return None;
        }
        if wal.is_some_and(|(_, i)| i.page_size as usize != ps) {
            return None;
        }
        let usable = ps.checked_sub(usize::from(*h.get(20)?))?;
        if usable < 480 {
            return None;
        }
        let file = u32::try_from(db.size() / ps as u64).unwrap_or(u32::MAX);
        let pages = match wal {
            Some((_, i)) => i.db_pages,
            None => {
                let n = be32(&h, 28)?;
                if n != 0 && be32(&h, 24)? == be32(&h, 92)? {
                    n
                } else {
                    file
                }
            }
        };
        // Um cabeçalho hostil não pode inflacionar o trabalho nem a memória.
        // Páginas além do ficheiro têm de vir do WAL; a folga cobre páginas livres que o SQLite nunca escreve.
        let extra = wal.map_or(0, |(_, i)| {
            (i.pages.len() as u32)
                .saturating_mul(8)
                .saturating_add(1024)
        });
        let bound = file.saturating_add(extra);
        let claimed = pages;
        let pages = pages.min(bound);
        let enc = match be32(&h, 56)? {
            2 => Enc::Utf16Le,
            3 => Enc::Utf16Be,
            _ => Enc::Utf8,
        };
        Some(View {
            db,
            wal,
            ps,
            usable,
            pages,
            enc,
            freelist: be32(&h, 32)?,
            auto_vacuum: be32(&h, 52)? != 0,
            missing: claimed - pages,
        })
    }

    pub fn page(&self, n: u32, buf: &mut Vec<u8>) -> Result<(), ReadError> {
        if n == 0 || n > self.pages {
            return Err(ReadError);
        }
        buf.resize(self.ps, 0);
        match self.wal.and_then(|(w, i)| i.pages.get(&n).map(|o| (w, *o))) {
            Some((w, o)) => w.read_at(o, buf),
            None => self.db.read_at(u64::from(n - 1) * self.ps as u64, buf),
        }
    }

    pub fn is_reserved(&self, n: u32) -> bool {
        let lock = (0x4000_0000u64 / self.ps as u64) as u32 + 1;
        if n == lock {
            return true;
        }
        if !self.auto_vacuum || n < 2 {
            return false;
        }
        let per = (self.usable / 5) as u32 + 1;
        let map = (n - 2) / per * per + 2;
        n == map || (map == lock && n == lock + 1)
    }
}

pub struct Bitmap(Vec<u64>);
impl Bitmap {
    pub fn new(pages: u32) -> Self {
        Bitmap(vec![0; pages as usize / 64 + 1])
    }
    /// Devolve `true` na primeira visita.
    pub fn mark(&mut self, n: u32) -> bool {
        match self.0.get_mut(n as usize / 64) {
            Some(w) => {
                let b = 1u64 << (n % 64);
                let new = *w & b == 0;
                *w |= b;
                new
            }
            None => false,
        }
    }
    pub fn has(&self, n: u32) -> bool {
        self.0
            .get(n as usize / 64)
            .is_some_and(|w| w & (1 << (n % 64)) != 0)
    }
}
