//! Onde está cada objeto de um PDF, e os bytes dele (7.5). Só se lê o que se pede.

use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use parser_api::ReadAt;

use super::{
    filter::{self, MAX_STREAM},
    object::{Dict, Lexer, Object, is_space},
};
use crate::out::{Out, Stop};

/// O que se lê de cada vez.
const CHUNK: usize = 16 << 10;
/// Um objeto sem o fluxo. As listas de páginas e de larguras são os maiores.
const MAX_OBJECT: usize = 2 << 20;
/// Os objetos de que se toma nota.
const MAX_OBJECTS: usize = 400_000;
/// Guardar um valor custa mais do que ler os bytes dele, e a maior parte tem poucos.
const KEEPING: usize = 16;
/// Pedir um objeto também é trabalho.
const ASKING: usize = 128;
/// O que se guarda dos fluxos de objetos já descomprimidos, e quantos.
const MAX_KEPT: usize = 8 << 20;
const MAX_PACKED: usize = 32;
/// Os brancos que se saltam depois do fim. Os que forem mais contam-se como o resto.
const MAX_BLANK: u64 = 4 << 20;
/// O que se guarda do fim do ficheiro. Pode haver muitos, e com tudo o que se lá quiser pôr.
const ENDING: [&str; 3] = ["Root", "Info", "Encrypt"];

#[derive(Debug, Clone, Copy)]
enum At {
    Free,
    File(u64),
    /// Dentro de um fluxo de objetos (7.5.7), que é o objeto com este número.
    Inside(u32),
}

struct Packed {
    data: Vec<u8>,
    places: BTreeMap<u32, usize>,
}

impl Packed {
    /// Mais ou menos o que ocupa na memória.
    fn size(&self) -> usize {
        self.data.len() + 32 * self.places.len()
    }
}

pub struct Pdf<'f> {
    file: &'f dyn ReadAt,
    /// Onde está o `%PDF`: os sítios contam-se daqui.
    start: u64,
    window: (u64, Vec<u8>),
    objects: BTreeMap<u32, At>,
    trailer: [Object; ENDING.len()],
    rebuilt: bool,
    kept: Vec<(u32, Rc<Packed>)>,
    /// Está a abrir-se um fluxo de objetos.
    opening: bool,
    /// Quantos bytes há a mais, depois do fim.
    pub after: u64,
}

/// Um objeto, e onde começa o fluxo dele, se o tem.
type Found = (Object, Option<u64>);

impl<'f> Pdf<'f> {
    pub fn open(file: &'f dyn ReadAt, start: u64, out: &mut Out<'_>) -> Result<Self, Stop> {
        let mut pdf = Self {
            file,
            start,
            window: (0, Vec::new()),
            objects: BTreeMap::new(),
            trailer: [const { Object::Null }; ENDING.len()],
            rebuilt: false,
            kept: Vec::new(),
            opening: false,
            after: 0,
        };
        match pdf.sections(out) {
            Err(Stop::Broken) => pdf.rebuild(out)?,
            result => result?,
        }
        Ok(pdf)
    }

    /// Um valor do fim do ficheiro (7.5.5).
    pub fn ending(&self, key: &str) -> Object {
        let found = ENDING.iter().zip(&self.trailer);
        let mut found = found.filter(|(name, _)| **name == key);
        found
            .next()
            .map_or(Object::Null, |(_, value)| value.clone())
    }

    /// Toma nota do que ainda não se sabe: o primeiro que se vê é o mais novo.
    fn end_with(&mut self, trailer: &Dict) {
        for (key, value) in ENDING.iter().zip(&mut self.trailer) {
            if *value == Object::Null {
                value.clone_from(trailer.get(key));
            }
        }
    }

    /// Está cifrado, e nada do que lá está se percebe sem uma palavra-passe, mesmo que ela seja vazia (7.6.1).
    pub fn encrypted(&mut self, out: &mut Out<'_>) -> Result<bool, Stop> {
        let how = self.ending("Encrypt");
        if how == Object::Null {
            return Ok(false);
        }
        if self.follow(&how, out)? != Object::Null {
            return Ok(true);
        }
        // Diz como, e isso não está onde diz. Procura-se; se não o há, nada está cifrado, e não se esconde o texto.
        out.damaged = true;
        if self.rebuilt {
            return Ok(false);
        }
        self.rebuild(out)?;
        self.encrypted(out)
    }

    /// Os bytes a partir daqui: `size`, ou os que houver.
    fn bytes(&mut self, at: u64, size: usize, out: &mut Out<'_>) -> Result<&[u8], Stop> {
        let left = self.file.size().checked_sub(at).ok_or(Stop::Broken)?;
        let size = usize::try_from(left).unwrap_or(size).min(size);
        let (start, window) = &self.window;
        let inside = at
            .checked_sub(*start)
            .and_then(|from| usize::try_from(from).ok());
        let mut from = inside.unwrap_or(usize::MAX);
        if from.checked_add(size).is_none_or(|end| end > window.len()) {
            let length = usize::try_from(left).unwrap_or(CHUNK).min(CHUNK).max(size);
            out.work(length)?;
            let mut data = std::mem::take(&mut self.window.1);
            data.clear();
            data.resize(length, 0);
            self.file
                .read_at(at, &mut data)
                .map_err(|_| Stop::Unreadable)?;
            (self.window, from) = ((at, data), 0);
        }
        self.window.1.get(from..from + size).ok_or(Stop::Broken)
    }

    /// O objeto que está aqui: `12 0 obj`, o valor, e o fluxo.
    fn indirect(&mut self, at: u64, out: &mut Out<'_>) -> Result<(u32, Found), Stop> {
        let mut size = 1 << 10;
        loop {
            let data = self.bytes(at, size, out)?;
            let short = data.len() < size;
            let mut lexer = Lexer::new(data, 0, true);
            let found = Self::parse(&mut lexer);
            let (used, ended) = (lexer.at + lexer.kept * KEEPING, lexer.ended);
            out.cut |= lexer.long;
            out.work(used)?;
            // Se se chegou ao fim do que se leu, o que se percebeu pode não estar inteiro.
            if !ended || short || size >= MAX_OBJECT {
                let (number, value, stream) = found?;
                return Ok((number, (value, stream.map(|from| at + from as u64))));
            }
            size *= 8;
        }
    }

    fn parse(lexer: &mut Lexer<'_>) -> Result<(u32, Object, Option<usize>), Stop> {
        let mut next = || lexer.next()?.ok_or(Stop::Broken);
        let number = next()?.whole().ok_or(Stop::Broken)?;
        next()?;
        if !next()?.is("obj") {
            return Err(Stop::Broken);
        }
        let value = next()?;
        if value.is("endobj") {
            return Ok((number, Object::Null, None));
        }
        if value.dict().is_none() || !matches!(lexer.next(), Ok(Some(word)) if word.is("stream")) {
            return Ok((number, value, None));
        }
        // 7.3.8.1: a seguir vem o fim de uma linha, e só um.
        let from = lexer.at + lexer.end_of_line();
        Ok((number, value, Some(from)))
    }

    /// As tabelas, da mais nova para a mais velha: o que um objeto diz primeiro é o que vale (7.5.6).
    fn sections(&mut self, out: &mut Out<'_>) -> Result<(), Stop> {
        let size = self.file.size();
        let from = size.saturating_sub(2048);
        let tail = self.bytes(from, 2048, out)?;
        let last = tail.windows(9).rposition(|part| part == b"startxref");
        let last = last.ok_or(Stop::Broken)?;
        let first = Lexer::new(tail, last + 9, false).next()?;
        let first = first.and_then(|at| at.whole::<u64>());
        let at = from + last as u64;
        self.measure_rest(at, out)?;
        let (mut waiting, mut seen) = (vec![first.ok_or(Stop::Broken)?], BTreeSet::new());
        while let Some(at) = waiting.pop() {
            // Uma tabela que aponta para trás dela própria não acabava.
            if !seen.insert(at) {
                out.damaged = true;
                continue;
            }
            let at = self.start.checked_add(at).ok_or(Stop::Broken)?;
            let head = self.bytes(at, 32, out)?;
            let mut lexer = Lexer::new(head, 0, false);
            let table = lexer.next()?.is_some_and(|word| word.is("xref"));
            let after = at + lexer.at as u64;
            let trailer = if table {
                self.table(after, out)?
            } else {
                self.stream_table(at, out)?
            };
            self.end_with(&trailer);
            // 7.5.8.4: um ficheiro para programas velhos e novos. A parte dos novos vem antes da tabela anterior.
            waiting.extend(
                ["Prev", "XRefStm"]
                    .iter()
                    .filter_map(|key| trailer.get(key).whole::<u64>()),
            );
        }
        Ok(())
    }

    /// Quantos bytes há depois do fim (7.5.5): o primeiro `%%EOF` a seguir ao último `startxref`, que está aqui. Pode
    /// haver outros mais adiante, no que se acrescentou.
    fn measure_rest(&mut self, at: u64, out: &mut Out<'_>) -> Result<(), Stop> {
        let near = self.bytes(at, 128, out)?;
        let mut lexer = Lexer::new(near, 9, false);
        lexer.next()?;
        let end = near.windows(5).position(|part| part == b"%%EOF");
        let from = at + end.map_or(lexer.at, |end| end + 5) as u64;
        self.after = self.file.size() - from;
        // Linhas em branco e zeros, no princípio e no fim, não são nada que se tenha escondido.
        let mut at = from;
        while self.after > 0 && at - from < MAX_BLANK {
            let part = self.bytes(at, CHUNK, out)?;
            let (size, found) = (part.len(), part.iter().position(|byte| !is_space(*byte)));
            let blank = found.unwrap_or(size) as u64;
            (self.after, at) = (self.after - blank, at + blank);
            if found.is_some() {
                break;
            }
        }
        let mut end = self.file.size();
        while end > at && self.file.size() - end < MAX_BLANK {
            let start = end.saturating_sub(CHUNK as u64).max(at);
            let part = self.bytes(start, (end - start) as usize, out)?;
            let found = part.iter().rposition(|byte| !is_space(*byte));
            let blank = (part.len() - found.map_or(0, |found| found + 1)) as u64;
            (self.after, end) = (self.after - blank, end - blank);
            if found.is_some() {
                break;
            }
        }
        Ok(())
    }

    fn add(&mut self, number: u32, at: At) -> Result<(), Stop> {
        if self.objects.len() >= MAX_OBJECTS {
            return Err(Stop::Full);
        }
        self.objects.entry(number).or_insert(at);
        Ok(())
    }

    /// Uma tabela como as antigas (7.5.4), com linhas de 20 bytes. Dá o que vem depois dela.
    fn table(&mut self, mut at: u64, out: &mut Out<'_>) -> Result<Dict, Stop> {
        loop {
            let head = self.bytes(at, 64, out)?;
            let mut lexer = Lexer::new(head, 0, false);
            let first = lexer.next()?.ok_or(Stop::Broken)?;
            if first.is("trailer") {
                at += lexer.at as u64;
                break;
            }
            let count = lexer.next()?.and_then(|count| count.whole::<u32>());
            let (first, count) = first.whole::<u32>().zip(count).ok_or(Stop::Broken)?;
            lexer.skip_space();
            out.work(lexer.at + data_cost(1))?;
            at += lexer.at as u64;
            let mut number = first;
            let mut left = count as usize;
            while left > 0 {
                let lines = left.min(CHUNK / 20);
                let data = self.bytes(at, lines * 20, out)?;
                if data.len() < lines * 20 {
                    return Err(Stop::Broken);
                }
                let mut found = Vec::with_capacity(lines);
                for line in data.as_chunks::<20>().0 {
                    let [offset @ .., b' ', _, _, _, _, _, b' ', kind, _, _] = line else {
                        return Err(Stop::Broken);
                    };
                    let digits = offset.iter().try_fold(0_u64, |sum, byte| {
                        byte.is_ascii_digit()
                            .then(|| sum * 10 + u64::from(byte - b'0'))
                    });
                    found.push(match (kind, digits) {
                        (b'n', Some(offset)) if offset > 0 => At::File(offset),
                        (b'n' | b'f', Some(_)) => At::Free,
                        _ => return Err(Stop::Broken),
                    });
                }
                out.work(data_cost(lines))?;
                for place in found {
                    self.add(number, place)?;
                    number = number.checked_add(1).ok_or(Stop::Broken)?;
                }
                at += lines as u64 * 20;
                left -= lines;
            }
        }
        let mut size = 1 << 10;
        loop {
            let data = self.bytes(at, size, out)?;
            let short = data.len() < size;
            let mut lexer = Lexer::new(data, 0, true);
            let (found, ended) = (lexer.next(), lexer.ended);
            out.work(lexer.at + lexer.kept * KEEPING)?;
            if !ended || short || size >= MAX_OBJECT {
                let found = found?.ok_or(Stop::Broken)?;
                return found.dict().cloned().ok_or(Stop::Broken);
            }
            size *= 8;
        }
    }

    /// Uma tabela dentro de um fluxo (7.5.8).
    fn stream_table(&mut self, at: u64, out: &mut Out<'_>) -> Result<Dict, Stop> {
        let (_, (value, stream)) = self.indirect(at, out)?;
        let dict = value.dict().cloned().ok_or(Stop::Broken)?;
        if dict.get("Type").name() != Some(b"XRef") {
            return Err(Stop::Broken);
        }
        let data = self.stream(&dict, stream.ok_or(Stop::Broken)?, out)?;
        let widths = dict.get("W").array();
        let widths: Vec<usize> = widths.iter().filter_map(Object::whole).collect();
        let [kind, second, third] = *widths.as_slice() else {
            return Err(Stop::Broken);
        };
        if kind > 8 || second > 8 || third > 8 || kind + second + third == 0 {
            return Err(Stop::Broken);
        }
        let whole = [Object::Int(0), dict.get("Size").clone()];
        let index = match dict.get("Index").array() {
            [] => &whole[..],
            index => index,
        };
        let mut lines = data.chunks_exact(kind + second + third);
        out.work(data_cost(lines.len()))?;
        for range in index.as_chunks::<2>().0 {
            let [Object::Int(first), Object::Int(count)] = range else {
                return Err(Stop::Broken);
            };
            let first = u32::try_from(*first).map_err(|_| Stop::Broken)?;
            let count = u32::try_from(*count).map_err(|_| Stop::Broken)?;
            for number in first..first.saturating_add(count) {
                let Some(line) = lines.next() else { break };
                let field = |from: usize, size: usize| {
                    let bytes = line.get(from..from + size).unwrap_or_default();
                    bytes
                        .iter()
                        .fold(0_u64, |sum, byte| sum << 8 | u64::from(*byte))
                };
                let place = field(kind, second);
                let place = match if kind == 0 { 1 } else { field(0, kind) } {
                    0 => At::Free,
                    1 => At::File(place),
                    2 => At::Inside(u32::try_from(place).map_err(|_| Stop::Broken)?),
                    // 7.5.8.3: um tipo que não se conhece é nada.
                    _ => At::Free,
                };
                self.add(number, place)?;
            }
        }
        Ok(dict)
    }

    /// Procura os objetos no ficheiro todo, porque as tabelas não servem. O último com um número é o que vale.
    fn rebuild(&mut self, out: &mut Out<'_>) -> Result<(), Stop> {
        (self.rebuilt, out.damaged) = (true, true);
        self.objects.clear();
        self.kept.clear();
        let (mut packed, mut catalog, mut trailers) = (Vec::new(), None, Vec::new());
        let (mut at, mut ending) = (self.start, None);
        // O fim de um bocado volta a ler-se com o seguinte: um objeto pode estar no meio dos dois.
        let overlap = 256;
        let size = self.file.size();
        while at < size {
            let data = self.bytes(at, 4 * CHUNK, out)?;
            let last = at + data.len() as u64 >= size;
            let end = if last {
                data.len()
            } else {
                data.len().saturating_sub(overlap)
            };
            let mut found = Vec::new();
            for (index, _) in data
                .windows(3)
                .enumerate()
                .filter(|(_, part)| *part == b"obj")
            {
                let before = data
                    .get(index.saturating_sub(24)..index)
                    .unwrap_or_default();
                let Some((number, length)) = header(before) else {
                    continue;
                };
                // O que vem no princípio do bocado já se viu no anterior.
                let place = index - length;
                if place >= end {
                    continue;
                }
                let near = data.get(index..(index + overlap).min(data.len()));
                let near = near.unwrap_or_default();
                let ends = near
                    .windows(6)
                    .position(|part| part == b"endobj" || part == b"stream");
                let near = near.get(..ends.unwrap_or(near.len())).unwrap_or_default();
                let has = |word: &[u8]| near.windows(word.len()).any(|part| part == word);
                let kind = if has(b"/ObjStm") {
                    1
                } else if has(b"/XRef") {
                    2
                } else {
                    u8::from(has(b"/Catalog")) * 3
                };
                found.push((number, at + place as u64, kind));
            }
            let last = data.windows(9).rposition(|part| part == b"startxref");
            ending = last.map(|last| at + last as u64).or(ending);
            let words = data.windows(7).enumerate();
            let words = words.filter(|(index, part)| *index < end && *part == b"trailer");
            let before = trailers.len();
            trailers.extend(words.map(|(index, _)| (at + index as u64 + 7, true)));
            // Antes de se guardarem mais: aos milhões, não cabiam na memória.
            out.work((trailers.len() - before) * ASKING)?;
            let next = at + end as u64;
            for (number, place, kind) in found {
                if self.objects.len() >= MAX_OBJECTS {
                    return Err(Stop::Full);
                }
                out.work(ASKING)?;
                self.objects.insert(number, At::File(place - self.start));
                match kind {
                    1 => packed.push(number),
                    2 => trailers.push((place, false)),
                    3 => catalog = Some(number),
                    _ => {}
                }
            }
            at = next;
        }
        if let Some(ending) = ending {
            // Se o que lá está não se percebe, não se sabe quanto há a mais.
            match self.measure_rest(ending, out) {
                Err(Stop::Broken) => {}
                result => result?,
            }
        }
        trailers.sort_unstable();
        for (at, plain) in trailers.into_iter().rev() {
            let found = if plain {
                let mut lexer = Lexer::new(self.bytes(at, CHUNK, out)?, 0, true);
                let found = lexer.next().ok().flatten();
                out.work(lexer.at + lexer.kept * KEEPING)?;
                found
            } else {
                self.indirect(at, out).map(|(_, (value, _))| value).ok()
            };
            if let Some(found) = found.as_ref().and_then(Object::dict) {
                self.end_with(found);
            }
        }
        if let (Some(catalog), [root, ..]) = (catalog, &mut self.trailer) {
            *root = Object::Ref(catalog);
        }
        if self.encrypted(out)? {
            return Ok(());
        }
        for number in packed.into_iter().rev() {
            let inside = match self.packed(number, out) {
                Err(Stop::Broken) => continue,
                inside => inside?,
            };
            let place = |at: Option<&At>| match at {
                Some(At::File(at)) => *at,
                _ => 0,
            };
            // O mesmo fluxo pode estar escrito muitas vezes, e só se abre uma.
            out.work(data_cost(inside.places.len()))?;
            let own = place(self.objects.get(&number));
            for inner in inside.places.keys() {
                // Um que se escreveu sozinho antes deste fluxo é mais velho.
                if (1..own).contains(&place(self.objects.get(inner))) {
                    self.objects.insert(*inner, At::Inside(number));
                }
                self.add(*inner, At::Inside(number))?;
            }
        }
        Ok(())
    }

    /// Um fluxo de objetos, já com o sítio de cada um (7.5.7).
    fn packed(&mut self, number: u32, out: &mut Out<'_>) -> Result<Rc<Packed>, Stop> {
        if let Some((_, packed)) = self.kept.iter().find(|(kept, _)| *kept == number) {
            return Ok(Rc::clone(packed));
        }
        let Some(At::File(at)) = self.objects.get(&number).copied() else {
            return Err(Stop::Broken);
        };
        // O que é preciso para o abrir não pode estar dentro dele, nem de outro: não acabava.
        if std::mem::replace(&mut self.opening, true) {
            out.damaged = true;
            return Err(Stop::Broken);
        }
        let packed = self.unpack(at, out);
        self.opening = false;
        let packed = Rc::new(packed?);
        self.kept.push((number, Rc::clone(&packed)));
        while self.kept.len() > 1
            && (self.kept.len() > MAX_PACKED
                || self.kept.iter().map(|(_, one)| one.size()).sum::<usize>() > MAX_KEPT)
        {
            self.kept.remove(0);
        }
        Ok(packed)
    }

    fn unpack(&mut self, at: u64, out: &mut Out<'_>) -> Result<Packed, Stop> {
        let at = self.start.checked_add(at).ok_or(Stop::Broken)?;
        let (_, (value, stream)) = self.indirect(at, out)?;
        let dict = value.dict().ok_or(Stop::Broken)?;
        let first = dict.get("First").whole::<usize>().ok_or(Stop::Broken)?;
        let data = self.stream(dict, stream.ok_or(Stop::Broken)?, out)?;
        out.work(first)?;
        let mut places = BTreeMap::new();
        let mut lexer = Lexer::new(data.get(..first).ok_or(Stop::Broken)?, 0, false);
        while let Some(number) = lexer.next()? {
            let place = lexer.next()?.and_then(|place| place.whole::<usize>());
            let (number, place) = number.whole().zip(place).ok_or(Stop::Broken)?;
            if places.len() >= MAX_OBJECTS / 4 {
                return Err(Stop::Full);
            }
            places.insert(number, first.saturating_add(place));
        }
        Ok(Packed { data, places })
    }

    /// O objeto com este número. Se não o há, é nada (7.3.10).
    pub fn object(&mut self, number: u32, out: &mut Out<'_>) -> Result<Found, Stop> {
        let result = self.try_object(number, out);
        if result != Err(Stop::Broken) {
            return result;
        }
        if !self.rebuilt && !self.opening {
            self.rebuild(out)?;
            if self.encrypted(out)? {
                return Err(Stop::Encrypted);
            }
            match self.try_object(number, out) {
                Err(Stop::Broken) => {}
                result => return result,
            }
        }
        out.damaged = true;
        Ok((Object::Null, None))
    }

    fn try_object(&mut self, number: u32, out: &mut Out<'_>) -> Result<Found, Stop> {
        out.work(ASKING)?;
        match self.objects.get(&number).copied() {
            None | Some(At::Free) => Ok((Object::Null, None)),
            Some(At::File(at)) => {
                let at = self.start.checked_add(at).ok_or(Stop::Broken)?;
                let (found, object) = self.indirect(at, out)?;
                if found == number {
                    Ok(object)
                } else {
                    Err(Stop::Broken)
                }
            }
            Some(At::Inside(stream)) => {
                let packed = self.packed(stream, out)?;
                let at = *packed.places.get(&number).ok_or(Stop::Broken)?;
                let mut lexer = Lexer::new(&packed.data, at, true);
                let value = lexer.next();
                out.cut |= lexer.long;
                // Também se não se percebeu: pode pedir-se milhares de vezes.
                out.work(lexer.at.saturating_sub(at) + lexer.kept * KEEPING)?;
                Ok((value?.ok_or(Stop::Broken)?, None))
            }
        }
    }

    /// O valor, ou o que ele aponta.
    pub fn follow(&mut self, value: &Object, out: &mut Out<'_>) -> Result<Object, Stop> {
        let mut value = value.clone();
        for _ in 0..8 {
            let Object::Ref(number) = value else {
                return Ok(value);
            };
            value = self.object(number, out)?.0;
        }
        out.damaged = true;
        Ok(Object::Null)
    }

    pub fn get(&mut self, dict: &Dict, key: &str, out: &mut Out<'_>) -> Result<Object, Stop> {
        self.follow(dict.get(key), out)
    }

    /// O dicionário e os bytes do fluxo que esta referência aponta.
    pub fn content(
        &mut self,
        value: &Object,
        out: &mut Out<'_>,
    ) -> Result<Option<(Dict, Vec<u8>)>, Stop> {
        let Object::Ref(number) = value else {
            return Ok(None);
        };
        let (Object::Dict(dict), Some(at)) = self.object(*number, out)? else {
            return Ok(None);
        };
        let data = self.stream(&dict, at, out)?;
        Ok(Some((dict, data)))
    }

    /// Um fluxo já sem os filtros (7.3.8).
    fn stream(&mut self, dict: &Dict, at: u64, out: &mut Out<'_>) -> Result<Vec<u8>, Stop> {
        let length = self.get(dict, "Length", out)?.whole::<u64>();
        let mut data = match length {
            Some(length) if self.ends(at, length, out)? => {
                let size = usize::try_from(length).unwrap_or(usize::MAX);
                out.cut |= size > MAX_STREAM;
                self.raw(at, size.min(MAX_STREAM), out)?
            }
            // O tamanho está errado: vai até à palavra que o acaba.
            _ => {
                out.damaged = true;
                self.until_the_end(at, out)?
            }
        };
        let filters = self.all(dict, ["Filter", "F"], out)?;
        let options = self.all(dict, ["DecodeParms", "DP"], out)?;
        if filters.len() > 8 {
            return Err(Stop::Broken);
        }
        for (index, filter) in filters.iter().enumerate() {
            let options = options.get(index).and_then(Object::dict);
            data = filter::decode(filter.name().ok_or(Stop::Broken)?, options, &data, out)?;
        }
        Ok(data)
    }

    /// Um valor que tanto pode vir sozinho como numa lista.
    fn all(
        &mut self,
        dict: &Dict,
        keys: [&str; 2],
        out: &mut Out<'_>,
    ) -> Result<Vec<Object>, Stop> {
        let [long, short] = keys;
        let value = match dict.get(long) {
            // As abreviaturas só valem nas imagens (8.9.7), mas `F` num fluxo é outro ficheiro.
            Object::Null if short != "F" => dict.get(short),
            value => value,
        };
        match self.follow(value, out)? {
            Object::Null => Ok(Vec::new()),
            Object::Array(all) => all
                .iter()
                .take(9)
                .map(|one| self.follow(one, out))
                .collect(),
            one => Ok(vec![one]),
        }
    }

    fn ends(&mut self, at: u64, length: u64, out: &mut Out<'_>) -> Result<bool, Stop> {
        let Some(end) = at.checked_add(length).filter(|end| *end < self.file.size()) else {
            return Ok(false);
        };
        let after = self.bytes(end, 32, out)?;
        Ok(after.trim_ascii_start().starts_with(b"endstream"))
    }

    fn raw(&self, at: u64, size: usize, out: &mut Out<'_>) -> Result<Vec<u8>, Stop> {
        out.work(size)?;
        let mut data = vec![0; size];
        self.file
            .read_at(at, &mut data)
            .map_err(|_| Stop::Unreadable)?;
        Ok(data)
    }

    fn until_the_end(&self, at: u64, out: &mut Out<'_>) -> Result<Vec<u8>, Stop> {
        let left = self.file.size().checked_sub(at).ok_or(Stop::Broken)?;
        let left = usize::try_from(left).unwrap_or(MAX_STREAM).min(MAX_STREAM);
        let mut data = Vec::new();
        let word = b"endstream";
        while data.len() < left {
            let from = data.len();
            data.extend(self.raw(at + from as u64, CHUNK.min(left - from), out)?);
            let back = from.saturating_sub(word.len());
            let new = data.get(back..).unwrap_or_default();
            if let Some(end) = new.windows(word.len()).position(|part| part == word) {
                data.truncate(back + end);
                break;
            }
        }
        Ok(data)
    }
}

/// Cada linha de uma tabela ocupa na memória mais do que no ficheiro.
const fn data_cost(lines: usize) -> usize {
    lines * 16
}

/// O número de `12 0 ` antes de `obj`, e quantos bytes isso ocupa.
fn header(before: &[u8]) -> Option<(u32, usize)> {
    let digits = |text: &[u8]| {
        text.iter()
            .rev()
            .take_while(|byte| byte.is_ascii_digit())
            .count()
    };
    let text = before.trim_ascii_end();
    let generation = digits(text);
    let text = text.get(..text.len() - generation)?;
    let trimmed = text.trim_ascii_end();
    let length = digits(trimmed);
    if generation == 0 || length == 0 || trimmed.len() == text.len() {
        return None;
    }
    let place = trimmed.len() - length;
    let number = std::str::from_utf8(trimmed.get(place..)?)
        .ok()?
        .parse()
        .ok()?;
    Some((number, before.len() - place))
}
