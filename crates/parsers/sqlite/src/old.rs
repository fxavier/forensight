//! Versões antigas de páginas: as que o WAL e o `-journal` ainda guardam, e as da base que o WAL substituiu.
//!
//! Quase tudo o que têm ainda está vivo. Por isso passa-se por elas duas vezes: antes de ler a base, para
//! saber o que procurar, e no fim, para dizer só o que não se viu em mais lado nenhum.
use crate::raw::be32;
use crate::{Ctx, Place, ReadAt, Sink, Version, Warn};
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hasher};

/// Registos que se comparam. Com mais, as versões que sobram não se procuram, e isso diz-se.
const MAX_KEYS: usize = 1_000_000;

/// Versões que se guardam, de todos os ficheiros. O módulo tem 64 MiB para tudo.
const MAX_IMAGES: usize = 500_000;

/// Uma página como já foi.
#[derive(Debug, Clone, Copy)]
pub struct Image {
    pub page: u32,
    pub version: Version,
}

/// As versões antigas onde se vai procurar, e quantas não couberam: da base, e dos outros ficheiros.
#[derive(Default)]
pub struct Images {
    all: Vec<Image>,
    base_left_out: u64,
    left_out: u64,
}

impl Images {
    pub fn push(&mut self, image: Image) {
        if self.all.len() < MAX_IMAGES {
            self.all.push(image);
        } else {
            self.leave_out(&image);
        }
    }

    fn leave_out(&mut self, image: &Image) {
        if image.version.place == Place::BaseReplaced {
            self.base_left_out += 1;
        } else {
            self.left_out += 1;
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Mode {
    /// Não há versões antigas: nada se compara.
    #[default]
    Off,
    /// A ver o que há nas antigas, sem dizer nada.
    Collect,
    /// A ler tudo o resto.
    Read,
    /// A dizer o que só há nas antigas.
    Tell(Version),
}

/// O que há nas versões antigas, e o que disso já se viu.
#[derive(Default)]
pub struct Known {
    mode: Mode,
    seen: BTreeMap<u64, bool>,
    /// A tabela a que hoje pertence cada página que tem versões antigas.
    owners: BTreeMap<u32, Option<u32>>,
}

/// O que identifica um registo: o número da linha, o tamanho e os bytes que estão na própria página.
fn key(rowid: Option<i64>, declared: usize, local: &[u8]) -> u64 {
    let mut hash = DefaultHasher::new();
    hash.write_u8(u8::from(rowid.is_some()));
    hash.write_i64(rowid.unwrap_or(0));
    hash.write_usize(declared);
    hash.write(local);
    hash.finish()
}

impl Known {
    /// A página `number` está hoje na tabela `table`.
    pub fn owned(&mut self, number: u32, table: u32) {
        if let (Mode::Read, Some(owner)) = (self.mode, self.owners.get_mut(&number)) {
            *owner = Some(table);
        }
    }

    pub fn owner(&self, number: u32) -> Option<u32> {
        self.owners.get(&number).copied().flatten()
    }

    /// De onde vem o que se está a dizer agora.
    pub fn version(&self) -> Option<Version> {
        match self.mode {
            Mode::Tell(version) => Some(version),
            _ => None,
        }
    }

    /// Se se está dentro de uma versão antiga: o que lá está estragado não é de agora.
    pub fn is_old(&self) -> bool {
        matches!(self.mode, Mode::Collect | Mode::Tell(_))
    }

    /// Se este registo se diz. `local` é o que está na própria página.
    pub fn tells(&mut self, rowid: Option<i64>, declared: usize, local: &[u8]) -> bool {
        if self.mode == Mode::Off {
            return true;
        }
        let own = key(rowid, declared, local);
        if self.mode == Mode::Collect {
            self.seen.entry(own).or_insert(false);
            return false;
        }
        let repeated = self.seen.get(&own) == Some(&true);
        // Agora sabe-se a que tabela a página pertence, e pode ler-se nela mais do que da primeira vez.
        if matches!(self.mode, Mode::Tell(_)) {
            self.seen.insert(own, true);
        }
        // Sem o número, também é uma cópia desta.
        let bare = rowid.map(|_| key(None, declared, local));
        for key in [Some(own), bare].into_iter().flatten() {
            if let Some(seen) = self.seen.get_mut(&key) {
                *seen = true;
            }
        }
        self.mode == Mode::Read || !repeated
    }
}

/// Vê o que há nestas versões antigas, e fica com as que coube ver. `search` procura numa delas, e diz
/// `false` se não a conseguiu ler.
pub fn collect<S: Sink>(
    images: &mut Images,
    cx: &mut Ctx<'_, S>,
    mut search: impl FnMut(&Image, &mut Ctx<'_, S>) -> bool,
) {
    if images.all.is_empty() {
        return;
    }
    cx.known.mode = Mode::Collect;
    // Só uma parte do trabalho de recuperar: o resto é para o que a base tem agora.
    let floor = cx.recovery_left() / 4 * 3;
    let fits = images.all.iter().take_while(|image| {
        cx.known.owners.insert(image.page, None);
        search(image, cx) && cx.recovery_left() > floor && cx.known.seen.len() < MAX_KEYS
    });
    let searched = fits.count();
    for image in images.all.split_off(searched) {
        images.leave_out(&image);
    }
    for (kind, count) in [
        (Warn::WalOldFrames, images.left_out),
        (Warn::BasePagesReplaced, images.base_left_out),
    ] {
        if count > 0 {
            cx.warn(kind, 0, count);
        }
    }
    cx.known.mode = Mode::Read;
}

/// Diz o que só há nas versões antigas.
pub fn tell<S: Sink>(
    images: &Images,
    cx: &mut Ctx<'_, S>,
    mut search: impl FnMut(&Image, &mut Ctx<'_, S>) -> bool,
) {
    for image in &images.all {
        cx.known.mode = Mode::Tell(image.version);
        search(image, cx);
    }
    cx.known.mode = Mode::Off;
}

const MAGIC: [u8; 8] = [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7];

/// O número da página de um registo do `-journal`, e o que se somou à soma de controlo dela: é igual em todos
/// os registos entre dois cabeçalhos.
fn sealed(record: &[u8], ps: usize) -> Option<(u32, u32)> {
    let page = be32(record, 0).filter(|page| *page > 0)?;
    let data = record.get(4..4 + ps)?;
    let bytes = (1..).map_while(|n| ps.checked_sub(200 * n).filter(|at| *at > 0));
    let sum = bytes.fold(0u32, |sum, at| {
        sum.wrapping_add(data.get(at).copied().map_or(0, u32::from))
    });
    Some((page, be32(record, 4 + ps)?.wrapping_sub(sum)))
}

/// Junta a `images` as páginas que um `-journal` guarda, como eram antes da alteração. `ps` é o tamanho de
/// página da base.
///
/// Depois de confirmar, o SQLite apaga o ficheiro, corta-o ou põe o cabeçalho a zeros: nesse caso o resto
/// continua lá, e com ele restos de alterações anteriores.
pub fn journal<S: Sink>(
    j: &dyn ReadAt,
    ps: usize,
    pages: u32,
    images: &mut Images,
    cx: &mut Ctx<'_, S>,
) {
    let size = j.size();
    let mut first = [0u8; 28];
    if j.read_at(0, &mut first).is_err() {
        return cx.warn(Warn::JournalUnreadable, 0, size);
    }
    let field = |h: &[u8], at| be32(h, at).unwrap_or(0);
    let size_of = ps as u64 + 8;
    let mut buf = vec![0u8; ps + 8];
    let mut record = |at: u64, cx: &mut Ctx<'_, S>| {
        if at.checked_add(size_of)? > size || !cx.recovery_step(ps as u64 / 64) {
            return None;
        }
        j.read_at(at, &mut buf).ok()?;
        sealed(&buf, ps)
    };
    let (mut nonce, sector);
    if first.starts_with(&MAGIC) {
        (nonce, sector) = (Some(field(&first, 12)), u64::from(field(&first, 20)));
        if field(&first, 24) as usize != ps || !(32..=65536).contains(&sector) {
            return cx.warn(Warn::JournalUnreadable, 0, size);
        }
        // Sem registos confirmados no disco, não há nada a desfazer.
        if field(&first, 8) != 0 {
            cx.warn(Warn::JournalHot, 0, u64::from(field(&first, 8)));
        }
    } else {
        nonce = None;
        let sectors = [512u64, 4096, 1024, 2048, 8192, 16384, 32768, 65536];
        // Duas seguidas da mesma alteração não acontecem por acaso. Com uma só, basta que seja possível.
        let mut agrees = |sector: &u64| {
            let first = record(*sector, cx);
            first.is_some() && first.map(|r| r.1) == record(sector + size_of, cx).map(|r| r.1)
        };
        let certain = sectors.iter().copied().find(&mut agrees);
        let one = |sector: &u64| {
            let found = record(*sector, cx).filter(|r| r.0 <= pages);
            nonce = nonce.or(found.map(|r| r.1));
            found.is_some()
        };
        let Some(found) = certain.or_else(|| sectors.iter().copied().find(one)) else {
            return cx.warn(Warn::JournalUnreadable, 0, size);
        };
        sector = found;
    }
    let mut window = Vec::new();
    let (mut at, mut unread) = (sector, 0);
    while at.saturating_add(size_of) <= size && cx.recovery_left() > 0 {
        let here = record(at, cx);
        // O último não tem outro a seguir com que se compare: basta que a página exista.
        let last = at.saturating_add(2 * size_of) > size;
        let good = |(page, own)| Some(own) == nonce || last && page <= pages;
        if let Some((page, _)) = here.filter(|found| good(*found)) {
            images.push(Image {
                page,
                version: Version {
                    place: Place::Journal,
                    offset: at + 4,
                },
            });
            at += size_of;
        } else if let Some((next, own)) = realign(j, at, (ps, sector, pages), &mut window, cx) {
            (at, nonce) = (next, Some(own));
        } else {
            let seen = window.iter().take(ps + 8);
            if seen.into_iter().any(|byte| *byte != 0) {
                unread += size_of;
            }
            at += size_of;
        }
    }
    if unread > 0 {
        cx.warn(Warn::JournalUnreadable, 0, unread);
    }
}

/// Onde continua um `-journal` que deixou de fazer sentido em `at`, e o número da parte que ali começa.
///
/// Uma alteração grande tem vários cabeçalhos, cada um no princípio de um setor; e a mais recente acaba no
/// meio do que outra deixou, que segue noutro passo. Os registos estão sempre a um múltiplo de 8 do princípio.
fn realign<S: Sink>(
    j: &dyn ReadAt,
    at: u64,
    (ps, sector, pages): (usize, u64, u32),
    window: &mut Vec<u8>,
    cx: &mut Ctx<'_, S>,
) -> Option<(u64, u32)> {
    let size_of = ps + 8;
    let reach = size_of.max(sector as usize);
    let len = (reach + 2 * size_of).min(usize::try_from(j.size() - at).unwrap_or(usize::MAX));
    window.clear();
    window.resize(len, 0);
    if !cx.recovery_step(len as u64 / 64) || j.read_at(at, window).is_err() {
        return None;
    }
    let own = |o: usize| sealed(window.get(o..o + size_of)?, ps);
    let mut boundaries = (at.next_multiple_of(sector)..=at + reach as u64).step_by(sector as usize);
    let header = boundaries.find_map(|next| {
        let h = window.get((next - at) as usize..)?;
        // O SQLite põe a zero o primeiro byte de um cabeçalho que deixou de contar.
        let known = h.get(1..8) == MAGIC.get(1..8);
        known.then_some((next, be32(h, 12)?))
    });
    let before = header.map_or(size_of, |(next, _)| size_of.min((next - at) as usize));
    // Uma página que não existe pode ter sido cortada da base, mas um número enorme é outra coisa.
    let possible = pages.saturating_mul(4).max(1024);
    let mut work = 0;
    let pair = (0..before).step_by(8).find_map(|o| {
        let page = |o: usize| be32(window, o).filter(|page| (1..=possible).contains(page));
        // Uma alteração nunca guarda a mesma página duas vezes.
        if page(o)? == page(o + size_of)? {
            return None;
        }
        work += ps as u64 / 800;
        let (first, second) = (own(o)?, own(o + size_of)?);
        (first.1 == second.1).then_some((at + o as u64, first.1))
    });
    cx.recovery_step(work + before as u64 / 64);
    pair.or(header.map(|(next, own)| (next + sector, own)))
}
