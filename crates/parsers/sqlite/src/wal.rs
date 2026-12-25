//! Índice do WAL: só frames com salt e checksum válidos e anteriores ao último commit.
use crate::old::{Image, Images};
use crate::raw::be32;
use crate::{Ctx, Place, ReadAt, Sink, Version, Warn};
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct WalIndex {
    /// página -> offset dos dados da página no ficheiro WAL
    pub pages: BTreeMap<u32, u64>,
    pub page_size: u32,
    pub db_pages: u32,
}

fn sum(be: bool, data: &[u8], mut s: (u32, u32)) -> (u32, u32) {
    let word = |x: [u8; 4]| {
        if be {
            u32::from_be_bytes(x)
        } else {
            u32::from_le_bytes(x)
        }
    };
    for [a, b, c, d, e, f, g, h] in data.as_chunks::<8>().0 {
        s.0 = s.0.wrapping_add(word([*a, *b, *c, *d])).wrapping_add(s.1);
        s.1 = s.1.wrapping_add(word([*e, *f, *g, *h])).wrapping_add(s.0);
    }
    s
}

/// O que conta, e em `old` as páginas que já não contam.
pub fn index<W: ReadAt + ?Sized, S: Sink>(
    w: &W,
    old: &mut Images,
    cx: &mut Ctx<'_, S>,
) -> Option<WalIndex> {
    let mut keep = |place, (page, offset): (u32, u64)| {
        old.push(Image {
            page,
            version: Version { place, offset },
        });
    };
    let size = w.size();
    if size == 0 {
        return None;
    }
    let mut h = [0u8; 32];
    let hdr = (|| {
        w.read_at(0, &mut h).ok()?;
        let magic = be32(&h, 0)?;
        let be = match magic {
            0x377f_0682 => false,
            0x377f_0683 => true,
            _ => return None,
        };
        let ps = be32(&h, 8)?;
        if be32(&h, 4)? != 3_007_000 || !(512..=65536).contains(&ps) || !ps.is_power_of_two() {
            return None;
        }
        let s = sum(be, h.get(..24)?, (0, 0));
        (s == (be32(&h, 24)?, be32(&h, 28)?)).then_some((be, ps, (be32(&h, 16)?, be32(&h, 20)?), s))
    })();
    let Some((be, ps, salt, mut s)) = hdr else {
        cx.warn(Warn::WalHeaderInvalid, 0, size);
        return None;
    };
    let fsz = u64::from(ps) + 24;
    let total = (size - 32) / fsz;
    let mut out = WalIndex {
        page_size: ps,
        ..Default::default()
    };
    let mut pending: Vec<(u32, u64)> = Vec::new();
    let mut buf = vec![0u8; ps as usize + 24];
    let (mut valid, mut applied, mut off) = (0u64, 0u64, 32u64);
    // Parou por um limite nosso, que já tem o seu aviso, e não pelo que o WAL tem.
    let mut limited = false;
    while valid < total {
        if valid >= u64::from(cx.limits.max_wal_frames) {
            cx.warn(Warn::WalTooManyFrames, 0, total);
            limited = true;
            break;
        }
        if !cx.step(u64::from(ps) / 64) {
            limited = true;
            break;
        }
        if w.read_at(off, &mut buf).is_err() {
            break;
        }
        let (Some(pg), Some(commit), Some(s1), Some(s2), Some(c1), Some(c2)) = (
            be32(&buf, 0),
            be32(&buf, 4),
            be32(&buf, 8),
            be32(&buf, 12),
            be32(&buf, 16),
            be32(&buf, 20),
        ) else {
            break;
        };
        if (s1, s2) != salt || pg == 0 {
            break;
        }
        let n = sum(be, buf.get(..8).unwrap_or(&[]), s);
        let n = sum(be, buf.get(24..).unwrap_or(&[]), n);
        if n != (c1, c2) {
            break;
        }
        s = n;
        pending.push((pg, off + 24));
        valid += 1;
        off += fsz;
        if commit != 0 {
            for (page, offset) in pending.drain(..) {
                if let Some(before) = out.pages.insert(page, offset) {
                    keep(Place::WalOld, (page, before));
                }
            }
            out.db_pages = commit;
            applied = valid;
        }
    }
    if valid > applied {
        cx.warn(Warn::WalUncommittedFrames, 0, valid - applied);
    }
    for frame in pending {
        keep(Place::WalUncommitted, frame);
    }
    // O que sobra nunca é aplicado, mas é declarado. O SQLite soma 1 ao
    // primeiro salt quando o WAL recomeça: uma cauda antiga só tem frames de salts anteriores. O resto,
    // como um frame deste salt ou só zeros, é uma alteração que se perdeu.
    let rest = size.saturating_sub(off).div_ceil(fsz);
    if rest > 0 && !limited {
        let mut old = true;
        for n in 0..rest {
            let at = off + n * fsz;
            let mut head = [0u8; 16];
            if !cx.step(1) {
                old = false;
                break;
            }
            let read = w.read_at(at, &mut head).is_ok();
            let page = be32(&head, 0).filter(|page| read && *page != 0);
            let before = be32(&head, 8)
                .is_some_and(|found| (1..1 << 31).contains(&salt.0.wrapping_sub(found)));
            match page {
                // O último pode estar cortado.
                Some(page) if before => {
                    if at + fsz <= size && n < u64::from(cx.limits.max_wal_frames) {
                        keep(Place::WalOld, (page, at + 24));
                    }
                }
                _ => old = false,
            }
        }
        let kind = if old {
            Warn::WalInvalidTail
        } else {
            Warn::WalBroken
        };
        cx.warn(kind, 0, rest);
    }
    cx.sum.wal_frames_applied = applied as u32;
    cx.sum.wal_frames_ignored = u32::try_from(total - applied).unwrap_or(u32::MAX);
    (applied > 0).then_some(out)
}
