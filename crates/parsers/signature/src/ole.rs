//! Os ficheiros compostos da Microsoft (MS-CFB): os Office antigos, e os novos quando estão cifrados.

use crate::{
    Found, HEAD, Proof, TAIL,
    file::{File, Miss, array, has, le16, le32},
};

/// O tamanho de uma entrada do diretório, e o número que diz «nenhuma».
const ENTRY: u64 = 128;
const NONE: u32 = 0xffff_ffff;
/// O fim de uma cadeia de setores.
const END: u32 = 0xffff_fffe;
/// Os setores de 512 bytes que cabem no que se lê: um diretório maior não se vê todo.
const SECTORS: usize = ((HEAD + TAIL) >> 9) as usize;

/// MS-CFB, 2.2.
pub(crate) fn read(file: &File) -> Result<Option<Found>, Miss> {
    let Some(header) = file.head().get(..512) else {
        return Ok(None);
    };
    let version = le16(header, 26).zip(le16(header, 30));
    let shift = match version {
        Some((3, 9)) => 9,
        Some((4, 12)) => 12,
        _ => return Ok(None),
    };
    // A ordem dos bytes, e os setores pequenos, que são sempre de 64.
    let valid = has(header, 28, b"\xfe\xff") && has(header, 32, &[6, 0]);
    if !header.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") || !valid {
        return Ok(None);
    }
    let mut found = Found::of("OLE");
    found.prove(package(file, shift))?;
    Ok(Some(found))
}

/// MS-OFFCRYPTO, 2.3.4: um documento cifrado tem na raiz o `EncryptionInfo` e o `EncryptedPackage`. Só
/// contam os da raiz: um documento às claras pode ter outro, cifrado, lá dentro.
fn package(file: &File, shift: u32) -> Result<Option<Proof>, Miss> {
    let (sectors, mut missing) = directory(file, shift)?;
    let per_sector = (1_u64 << shift) / ENTRY;
    let entry = |index: u32| {
        let sector = usize::try_from(u64::from(index) / per_sector).ok();
        let start = sector.and_then(|sector| sectors.get(sector));
        let start = start.ok_or(Miss::Unseen)?;
        file.array::<128>(start + u64::from(index) % per_sector * ENTRY)
    };
    let root = entry(0)?;
    let mut seen = vec![false; sectors.len().saturating_mul(per_sector as usize)];
    let mut next = vec![le32(&root, 76).unwrap_or(NONE)];
    let (mut info, mut content) = (false, false);
    // Cada entrada visita-se uma só vez, por muitas que apontem para ela.
    while let Some(index) = next.pop() {
        if index == NONE {
            continue;
        }
        match seen.get_mut(index as usize) {
            Some(seen) if !*seen => *seen = true,
            Some(_) => continue,
            None => {
                missing = true;
                continue;
            }
        }
        let entry = match entry(index) {
            Ok(entry) => entry,
            Err(Miss::Unseen) => {
                missing = true;
                continue;
            }
            Err(miss) => return Err(miss),
        };
        // Os irmãos; o que está dentro de cada um não é da raiz.
        next.extend([68, 72].iter().filter_map(|at| le32(&entry, *at)));
        info |= named(&entry, b"EncryptionInfo");
        content |= named(&entry, b"EncryptedPackage");
    }
    if info && content {
        Ok(Some(Proof::OfficePackage))
    } else if missing {
        Err(Miss::Unseen)
    } else {
        Ok(None)
    }
}

/// Se é um ficheiro (e não uma pasta) com este nome. As maiúsculas não contam (MS-CFB, 2.6.4).
fn named(entry: &[u8; 128], name: &[u8]) -> bool {
    let length = le16(entry, 64) == u16::try_from(2 * (name.len() + 1)).ok();
    let same = |(index, letter): (usize, &u8)| {
        array(entry, 2 * index)
            .is_some_and(|[low, high]: [u8; 2]| high == 0 && low.eq_ignore_ascii_case(letter))
    };
    entry.get(66) == Some(&2) && length && name.iter().enumerate().all(same)
}

/// Onde está cada setor do diretório, seguindo a FAT (MS-CFB, 2.3 a 2.6), e se falta saber de algum.
fn directory(file: &File, shift: u32) -> Result<(Vec<u64>, bool), Miss> {
    let place = |sector: u32| (u64::from(sector) + 1) << shift;
    let per_sector = 1_u32 << (shift - 2);
    let follow = |sector: u32| {
        // As primeiras 109 partes da FAT estão no cabeçalho; as outras só existem em ficheiros enormes.
        let index = sector / per_sector;
        if index >= 109 {
            return Err(Miss::Unseen);
        }
        let part = le32(file.head(), 76 + 4 * index as usize).ok_or(Miss::Unseen)?;
        let at = place(part) + 4 * u64::from(sector % per_sector);
        file.array(at).map(u32::from_le_bytes)
    };
    let mut sectors = Vec::new();
    let mut sector = le32(file.head(), 48).ok_or(Miss::Unseen)?;
    while sector != END {
        // Mais do que cabe no que se lê, ou uma cadeia que volta atrás.
        if sectors.len() >= SECTORS {
            return Ok((sectors, true));
        }
        sectors.push(place(sector));
        sector = match follow(sector) {
            Ok(next) => next,
            Err(Miss::Unseen) => return Ok((sectors, true)),
            Err(miss) => return Err(miss),
        };
    }
    Ok((sectors, false))
}
