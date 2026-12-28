//! RAR e 7z: o que é, e se se prova que está cifrado.

use crate::{
    Found, Proof,
    file::{File, Miss, le16},
};

type Prove = fn(&File) -> Result<Option<Proof>, Miss>;

pub(crate) fn read(file: &File) -> Result<Option<Found>, Miss> {
    let head = file.head();
    let (format, proof): (_, Prove) = if head.starts_with(b"Rar!\x1a\x07\0")
        && head.get(9) == Some(&0x73)
    {
        ("RAR", rar4)
    } else if head.starts_with(b"Rar!\x1a\x07\x01\0")
        && block(head.get(8..).unwrap_or_default()).is_some_and(|first| matches!(first.kind, 1 | 4))
    {
        ("RAR", rar5)
    } else if head.starts_with(b"7z\xbc\xaf\x27\x1c\0") && file.size() >= 32 {
        ("7Z", seven_zip)
    } else {
        return Ok(None);
    };
    let mut found = Found::of(format);
    found.prove(proof(file))?;
    Ok(Some(found))
}

/// Nota técnica do RAR 3.93 (RARLAB), «Archive header» e «File header».
fn rar4(file: &File) -> Result<Option<Proof>, Miss> {
    let mut at = 7;
    // Cada bloco começa depois do anterior, e só se seguem os que se veem.
    while at < file.size() {
        let block = file.get(at, 7)?;
        let (kind, flags, size) = (block.get(2), le16(block, 3), le16(block, 5));
        let (Some(kind), Some(flags), Some(size @ 7..)) = (kind, flags, size) else {
            return Err(Miss::Unseen);
        };
        let mut next = at + u64::from(size);
        match kind {
            0x73 if flags & 0x80 != 0 => return Ok(Some(Proof::RarHeaders)),
            0x74 if flags & 0x04 != 0 => return Ok(Some(Proof::RarFile)),
            // O fim do arquivo.
            0x7b => return Ok(None),
            _ => {}
        }
        if flags & 0x8000 != 0 || *kind == 0x74 {
            next += u64::from(u32::from_le_bytes(file.array(at + 7)?));
        }
        if *kind == 0x74 && flags & 0x100 != 0 {
            let high = u32::from_le_bytes(file.array(at + 32)?);
            next = next.saturating_add(u64::from(high) << 32);
        }
        at = next;
    }
    ended(file, at)
}

/// O último bloco pode acabar com o ficheiro, mas não depois dele.
fn ended(file: &File, at: u64) -> Result<Option<Proof>, Miss> {
    if at == file.size() {
        Ok(None)
    } else {
        Err(Miss::Unseen)
    }
}

/// Um bloco do RAR 5 (nota técnica da RARLAB, «General archive block format»).
struct Block<'a> {
    kind: u64,
    extra: &'a [u8],
    /// Do princípio do bloco até ao que vem depois dos seus dados.
    length: u64,
}

fn block(data: &[u8]) -> Option<Block<'_>> {
    // Antes, a soma de verificação.
    let (size, after) = vint(data.get(4..)?)?;
    let header = after.get(..usize::try_from(size).ok()?)?;
    let start = (data.len() - after.len()) as u64;
    let (kind, rest) = vint(header)?;
    let (flags, rest) = vint(rest)?;
    let (extra, rest) = if flags & 1 != 0 {
        vint(rest)?
    } else {
        (0, rest)
    };
    let (content, rest) = if flags & 2 != 0 {
        vint(rest)?
    } else {
        (0, rest)
    };
    // A área extra são os últimos bytes do cabeçalho.
    let extra = rest.len().checked_sub(usize::try_from(extra).ok()?)?;
    Some(Block {
        kind,
        extra: rest.get(extra..)?,
        length: start.checked_add(size)?.checked_add(content)?,
    })
}

fn rar5(file: &File) -> Result<Option<Proof>, Miss> {
    let mut at = 8;
    while at < file.size() {
        // Um cabeçalho pode ter até 2 MiB; se não couber no que se vê, não se sabe o que diz.
        let head = file.head();
        let data = match usize::try_from(at).ok().and_then(|at| head.get(at..)) {
            Some(data) if block(data).is_some() => data,
            _ => {
                file.get(at, 1)?;
                file.from(at)?
            }
        };
        let block = block(data).ok_or(Miss::Unseen)?;
        match block.kind {
            4 => return Ok(Some(Proof::RarHeaders)),
            5 => return Ok(None),
            2 if encrypted(block.extra).ok_or(Miss::Unseen)? => return Ok(Some(Proof::RarFile)),
            _ => {}
        }
        at = at.checked_add(block.length).ok_or(Miss::Unseen)?;
    }
    ended(file, at)
}

/// Se a área extra de um ficheiro tem o registo da cifra («File encryption record»).
fn encrypted(mut extra: &[u8]) -> Option<bool> {
    while !extra.is_empty() {
        let (size, rest) = vint(extra)?;
        let (record, rest) = rest.split_at_checked(usize::try_from(size).ok()?)?;
        if vint(record)?.0 == 1 {
            return Some(true);
        }
        extra = rest;
    }
    Some(false)
}

/// Um inteiro do RAR 5: sete bits por byte, os mais baixos primeiro.
fn vint(data: &[u8]) -> Option<(u64, &[u8])> {
    let mut value = 0;
    for (index, byte) in data.iter().take(10).enumerate() {
        value |= u64::from(byte & 0x7f).checked_shl(7 * index as u32)?;
        if byte & 0x80 == 0 {
            return Some((value, data.get(index + 1..)?));
        }
    }
    None
}

/// `7zFormat.txt`, «SignatureHeader», «Header» e «HeaderInfo». O cabeçalho a sério vem no fim. Se estiver
/// comprimido (0x17), a cifra do conteúdo fica lá dentro, e não se sabe dela.
fn seven_zip(file: &File) -> Result<Option<Proof>, Miss> {
    let number = |at| file.array(at).map(u64::from_le_bytes);
    let (offset, size) = (number(12)?, number(20)?);
    if size == 0 {
        // Vazio, só se não houver mais nada: senão, ficou por acabar de escrever, e não se sabe o que lá está.
        return if file.size() == 32 {
            Ok(None)
        } else {
            Err(Miss::Unseen)
        };
    }
    let header = file.get(offset.checked_add(32).ok_or(Miss::Unseen)?, size)?;
    match header {
        [0x17, streams @ ..] if has_aes(streams) == Some(true) => Ok(Some(Proof::SevenZipHeaders)),
        // Às claras: os fluxos principais, se houver algum, são os dos ficheiros.
        [1, 4, streams @ ..] => {
            let encrypted = has_aes(streams).ok_or(Miss::Unseen)?;
            Ok(encrypted.then_some(Proof::SevenZipFile))
        }
        // Só com ficheiros vazios, não há fluxos.
        [1, 0 | 5, ..] => Ok(None),
        _ => Err(Miss::Unseen),
    }
}

/// «StreamsInfo»: se os métodos de alguma das pastas têm a cifra. `None` se não se souber lê-los todos.
fn has_aes(data: &[u8]) -> Option<bool> {
    let data = match data.strip_prefix(&[6]) {
        Some(pack) => after_pack(pack)?,
        None => data,
    };
    // «Coders Info»: as pastas têm de estar aqui mesmo.
    let (folders, rest) = number(data.strip_prefix(&[7, 11])?)?;
    let mut rest = rest.strip_prefix(&[0])?;
    // Cada pasta gasta pelo menos um byte: não são mais do que os que há.
    for _ in 0..folders {
        match folder(rest)? {
            Some(after) => rest = after,
            None => return Some(true),
        }
    }
    Some(false)
}

/// O que vem depois de «PackInfo».
fn after_pack(data: &[u8]) -> Option<&[u8]> {
    let (_, rest) = number(data)?;
    let (count, mut rest) = number(rest)?;
    loop {
        let (kind, after) = rest.split_first()?;
        rest = after;
        match kind {
            0 => return Some(rest),
            // Os tamanhos.
            9 => rest = numbers(rest, count)?,
            // As somas de verificação, e quais existem.
            10 => {
                let (all, after) = rest.split_first()?;
                let mut defined = count;
                rest = after;
                if *all == 0 {
                    let length = usize::try_from(count.div_ceil(8)).ok()?;
                    let (bits, after) = rest.split_at_checked(length)?;
                    defined = bits.iter().map(|bits| u64::from(bits.count_ones())).sum();
                    rest = after;
                }
                rest = rest.get(usize::try_from(defined.checked_mul(4)?).ok()?..)?;
            }
            _ => return None,
        }
    }
}

/// «Folder»: o que vem depois dela, ou `None` se um dos seus métodos for a cifra.
fn folder(data: &[u8]) -> Option<Option<&[u8]>> {
    let (coders, mut rest) = number(data)?;
    let (mut inputs, mut outputs) = (0_u64, 0_u64);
    for _ in 0..coders {
        let (flags, after) = rest.split_first()?;
        let (id, after) = after.split_at_checked(usize::from(flags & 15))?;
        // AES-256 com SHA-256 (`Methods.txt` do 7-Zip).
        if id == [6, 0xf1, 7, 1] {
            return Some(None);
        }
        rest = after;
        let mut streams = (1, 1);
        if flags & 0x10 != 0 {
            (streams.0, rest) = number(rest)?;
            (streams.1, rest) = number(rest)?;
        }
        inputs = inputs.checked_add(streams.0)?;
        outputs = outputs.checked_add(streams.1)?;
        if flags & 0x20 != 0 {
            let (length, after) = number(rest)?;
            rest = after.get(usize::try_from(length).ok()?..)?;
        }
    }
    // Como se ligam os métodos uns aos outros, e que fluxos ficam de fora.
    let pairs = outputs.checked_sub(1)?;
    rest = numbers(rest, pairs.checked_mul(2)?)?;
    let packed = inputs.checked_sub(pairs)?;
    Some(Some(if packed > 1 {
        numbers(rest, packed)?
    } else {
        rest
    }))
}

/// Passa à frente de `count` inteiros. Acaba com os bytes, por mais que se peçam.
fn numbers(mut data: &[u8], count: u64) -> Option<&[u8]> {
    for _ in 0..count {
        data = number(data)?.1;
    }
    Some(data)
}

/// Um inteiro do 7z: os primeiros bits a 1 dizem quantos bytes vêm a seguir, os mais baixos primeiro.
fn number(data: &[u8]) -> Option<(u64, &[u8])> {
    let (first, rest) = data.split_first()?;
    let more = first.leading_ones() as usize;
    let (bytes, rest) = rest.split_at_checked(more)?;
    let low = bytes
        .iter()
        .rev()
        .fold(0, |value, byte| value << 8 | u64::from(*byte));
    let high = u64::from(*first) & (0x7f_u64 >> more);
    Some((high.checked_shl(8 * more as u32).unwrap_or(0) | low, rest))
}
