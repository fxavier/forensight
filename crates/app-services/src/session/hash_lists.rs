//! Listas de hashes conhecidos, trazidas de fora para um caso (DF-018.3).
//!
//! O ficheiro é hostil, mas o que se aceita dele é só isto: linhas com 64 algarismos hexadecimais. Lê-se aqui, em
//! fluxo, como a licença e os pontos de controlo: nada do resto se interpreta nem se guarda, e uma lista que passa dos
//! limites é recusada, e nunca cortada.

use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use storage_sqlite::{HashListRecord, NewHashList};
use uuid::Uuid;

use super::{
    Core, Work, action,
    cases::{change_error, custody_event},
};
use crate::command::{
    AddHashListInput, CommandError, CommandErrorCode, HashListView, UseHashListInput,
};

/// O que cabe numa lista. Dois milhões de hashes são 64 MB em memória enquanto se lê.
#[derive(Clone, Copy)]
struct Limits {
    /// Sem contar as vazias.
    lines: u64,
    bytes: u64,
}
const LIMITS: Limits = Limits {
    lines: 2_000_000,
    bytes: 256 << 20,
};
const PIECE: usize = 64 << 10;

/// Algarismos de um SHA-256, e os dos outros hashes que as listas costumam trazer: MD5, SHA-1, SHA-224, SHA-384 e
/// SHA-512.
const DIGITS: usize = 64;
const OTHERS: [usize; 5] = [32, 40, 56, 96, 128];
/// Uma linha maior do que isto não é um hash, e não se guarda para o saber.
const LONGEST: usize = 256;

/// Uma lista já lida.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Parsed {
    /// Por ordem e sem repetidos.
    hashes: Vec<[u8; 32]>,
    repeated: u64,
    invalid: u64,
    sha256: String,
    size_bytes: u64,
}

/// Lê o ficheiro que se escolheu no diálogo.
pub(super) fn read(path: &Path) -> Result<Parsed, CommandError> {
    let unreadable = |_| CommandErrorCode::InvalidHashList;
    // Um dispositivo ou um canal podiam nunca acabar, e um canal nem sequer abrir.
    let known = std::fs::metadata(path).map_err(unreadable)?;
    if !known.is_file() {
        return Err(CommandErrorCode::InvalidHashList.into());
    }
    if known.len() > LIMITS.bytes {
        return Err(CommandErrorCode::HashListTooLarge.into());
    }
    let file = File::open(path).map_err(unreadable)?;
    Ok(parse(file, known.len(), LIMITS)?)
}

/// `expected` é o tamanho que o ficheiro diz ter: só serve para reservar memória de uma vez.
fn parse(mut input: impl Read, expected: u64, limits: Limits) -> Result<Parsed, CommandErrorCode> {
    let lines = (expected / (DIGITS as u64 + 1) + 1).min(limits.lines);
    let mut lines = Lines {
        most: limits.lines,
        first: true,
        hashes: Vec::with_capacity(usize::try_from(lines).unwrap_or(0)),
        line: Vec::with_capacity(LONGEST),
        long: false,
        read: 0,
        invalid: 0,
    };
    let mut digest = Sha256::new();
    let mut size_bytes = 0_u64;
    let mut piece = vec![0; PIECE];
    loop {
        let read = match input.read(&mut piece) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(CommandErrorCode::InvalidHashList),
        };
        let bytes = piece.get(..read).unwrap_or_default();
        // Pode ter crescido depois de se ver o tamanho.
        size_bytes += read as u64;
        if size_bytes > limits.bytes {
            return Err(CommandErrorCode::HashListTooLarge);
        }
        digest.update(bytes);
        let mut parts = bytes.split(|byte| *byte == b'\n');
        // O último ainda não acabou: continua no pedaço seguinte.
        let last = parts.next_back().unwrap_or_default();
        for part in parts {
            lines.push(part);
            lines.end()?;
        }
        lines.push(last);
    }
    lines.end()?;
    let Lines {
        mut hashes,
        invalid,
        ..
    } = lines;
    if hashes.is_empty() {
        return Err(CommandErrorCode::InvalidHashList);
    }
    let all = hashes.len();
    hashes.sort_unstable();
    hashes.dedup();
    Ok(Parsed {
        repeated: (all - hashes.len()) as u64,
        hashes,
        invalid,
        sha256: hex_of(&digest.finalize()),
        size_bytes,
    })
}

struct Lines {
    most: u64,
    first: bool,
    hashes: Vec<[u8; 32]>,
    /// A que se está a ler, até [`LONGEST`].
    line: Vec<u8>,
    long: bool,
    /// Sem contar as vazias.
    read: u64,
    invalid: u64,
}

impl Lines {
    fn push(&mut self, part: &[u8]) {
        if self.line.len() + part.len() > LONGEST {
            self.long = true;
        } else {
            self.line.extend_from_slice(part);
        }
    }

    fn end(&mut self) -> Result<(), CommandErrorCode> {
        let mut line = &*self.line;
        if self.first {
            // O sinal de UTF-8 que alguns editores põem no princípio.
            line = line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line);
        }
        let line = line.trim_ascii();
        if self.long || !line.is_empty() {
            self.read += 1;
            if self.read > self.most {
                return Err(CommandErrorCode::HashListTooLarge);
            }
            match digits(line) {
                _ if self.long => self.invalid += 1,
                Some(hash) => self.hashes.push(hash),
                None if OTHERS.contains(&line.len()) && line.iter().all(u8::is_ascii_hexdigit) => {
                    return Err(CommandErrorCode::HashListOfAnotherKind);
                }
                None => self.invalid += 1,
            }
        }
        self.first = false;
        self.line.clear();
        self.long = false;
        Ok(())
    }
}

fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Os 32 bytes de um SHA-256 escrito em hexadecimal, com maiúsculas ou minúsculas.
fn digits(line: &[u8]) -> Option<[u8; 32]> {
    let (pairs, []) = line.as_chunks::<2>() else {
        return None;
    };
    let pairs: &[[u8; 2]; 32] = pairs.try_into().ok()?;
    let mut hash = [0; 32];
    for (byte, [high, low]) in hash.iter_mut().zip(pairs) {
        let value = |digit: u8| char::from(digit).to_digit(16);
        *byte = u8::try_from(value(*high)? * 16 + value(*low)?).ok()?;
    }
    Some(hash)
}

impl Core {
    /// Guarda no caso a lista que se escolheu, já lida por `reader`.
    pub(super) fn add_hash_list(
        &self,
        work: &mut Work,
        input: &AddHashListInput,
        reader: &str,
        list: &Parsed,
    ) -> Result<HashListView, CommandError> {
        // Enquanto se lia, podia ter entrado outra pessoa.
        let user_id = self.session()?.user_id;
        if user_id != reader {
            return Err(CommandErrorCode::NotAuthenticated.into());
        }
        let invalid = CommandErrorCode::InvalidHashListDetails;
        let name = domain_cases::list_text(&input.name).ok_or(invalid)?;
        let origin = domain_cases::list_text(&input.origin).ok_or(invalid)?;
        let version = match input.version.trim() {
            "" => None,
            version => Some(domain_cases::list_text(version).ok_or(invalid)?),
        };
        let id = Uuid::now_v7().to_string();
        let new = NewHashList {
            id: &id,
            name: &name,
            version: version.as_deref(),
            origin: &origin,
            sha256: &list.sha256,
            size_bytes: list.size_bytes,
            hashes: &list.hashes,
            repeated: list.repeated,
            invalid: list.invalid,
        };
        let db = self.db(&mut work.db)?;
        let mut case = self.open_case(db, &input.case_id)?;
        let known = case.file.hash_lists().map_err(change_error)?;
        if known
            .iter()
            .any(|one| one.name == name && one.version == version)
        {
            return Err(CommandErrorCode::HashListNameTaken.into());
        }
        let users = db.users()?;
        let user = users.iter().find(|user| user.id == user_id);
        let user = user.ok_or(CommandErrorCode::AccountChanged)?;
        // Quantos ficheiros estão nela não vai para a custódia: um relatório mostra-a, e diria o que há nas importações
        // que ficaram de fora.
        let detail = json!({
            "listId": id,
            "listName": name,
            "listVersion": version,
            "origin": origin,
            "sha256": list.sha256,
            "sizeBytes": list.size_bytes,
            "hashes": list.hashes.len(),
            "repeated": list.repeated,
            "invalidLines": list.invalid,
        });
        let event = self.event(None, action::HASH_LIST_ADDED, None, Value::Null)?;
        let event = custody_event(user, &event, detail);
        case.file
            .add_hash_list(&new, &event)
            .map_err(change_error)?;
        let added = case.file.hash_lists().map_err(change_error)?.pop();
        Ok(view(added.ok_or(CommandErrorCode::InternalError)?))
    }

    /// Deixa de usar uma lista, ou volta a usá-la.
    pub(super) fn use_hash_list(
        &self,
        work: &mut Work,
        input: &UseHashListInput,
    ) -> Result<(), CommandError> {
        let user_id = self.session()?.user_id;
        let db = self.db(&mut work.db)?;
        let mut case = self.open_case(db, &input.case_id)?;
        let lists = case.file.hash_lists().map_err(change_error)?;
        let list = lists.into_iter().find(|list| list.id == input.list_id);
        let list = list.ok_or(CommandErrorCode::CaseChanged)?;
        let users = db.users()?;
        let user = users.iter().find(|user| user.id == user_id);
        let user = user.ok_or(CommandErrorCode::AccountChanged)?;
        let action = if input.used {
            action::HASH_LIST_RESTORED
        } else {
            action::HASH_LIST_RETIRED
        };
        let detail = json!({
            "listId": list.id,
            "listName": list.name,
            "listVersion": list.version,
            "sha256": list.sha256,
        });
        let event = self.event(None, action, None, Value::Null)?;
        let event = custody_event(user, &event, detail);
        let changed = case.file.use_hash_list(&list.id, input.used, &event);
        changed.map_err(change_error)
    }

    /// As listas do caso, também as que já não se usam.
    pub(super) fn hash_lists(
        &self,
        work: &mut Work,
        case_id: &str,
    ) -> Result<Vec<HashListView>, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, case_id)?;
        let lists = case.file.hash_lists().map_err(change_error)?;
        Ok(lists.into_iter().map(view).collect())
    }
}

fn view(list: HashListRecord) -> HashListView {
    HashListView {
        id: list.id,
        name: list.name,
        version: list.version,
        origin: list.origin,
        sha256: list.sha256,
        hashes: list.hashes,
        repeated: list.repeated,
        invalid: list.invalid,
        added_by: list.added_by,
        added_at: list.added_at,
        used: list.used,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: Limits = Limits {
        lines: 20,
        bytes: 4_096,
    };

    fn text(byte: u8) -> String {
        format!("{byte:02x}").repeat(32)
    }

    fn read_text(text: &[u8]) -> Result<Parsed, CommandErrorCode> {
        let whole = parse(text, text.len() as u64, SMALL);
        // Venha como vier em pedaços, lê-se o mesmo.
        let slow = parse(One(text), 0, SMALL);
        assert_eq!(whole, slow);
        whole
    }

    /// Dá um byte de cada vez.
    struct One<'a>(&'a [u8]);

    impl Read for One<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let one = buffer.len().min(1);
            self.0.read(&mut buffer[..one])
        }
    }

    /// HASH-001: só entra o que é um SHA-256, e o resto conta-se.
    #[test]
    fn only_a_sha256_enters_and_the_rest_is_counted() {
        let (a, b) = (text(0xab), text(1));
        let long = "a".repeat(1_000);
        let lines = format!(
            "\u{feff}{}\r\n\n  {b}\t\r\n{a}\n# comentário\n{a}  foto.jpg\n{long}\n{}g\n\u{fffd}",
            a.to_uppercase(),
            &a[..63]
        );
        let found = read_text(lines.as_bytes()).unwrap();
        assert_eq!(found.hashes, [[1; 32], [0xab; 32]]);
        assert_eq!((found.repeated, found.invalid), (1, 5));
        assert_eq!(found.size_bytes, lines.len() as u64);
        assert_eq!(found.sha256, hex_of(&Sha256::digest(&lines)));
        // Sem fim de linha no fim, e só com fins de linha.
        assert_eq!(read_text(a.as_bytes()).unwrap().hashes.len(), 1);
        for nothing in ["", "\n\n", "olá\n", "\u{feff}"] {
            let refused = read_text(nothing.as_bytes()).unwrap_err();
            assert_eq!(refused, CommandErrorCode::InvalidHashList, "{nothing:?}");
        }
        // UTF-16: nenhuma linha é um hash.
        let wide: Vec<u8> = a.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let refused = read_text(&[b"\xff\xfe", &*wide, b"\n\0"].concat());
        assert_eq!(refused.unwrap_err(), CommandErrorCode::InvalidHashList);
    }

    /// Uma lista com hashes de outro tipo é recusada, mesmo que também tenha SHA-256.
    #[test]
    fn a_list_with_another_kind_of_hash_is_refused() {
        for digits in OTHERS {
            for start in ["", &format!("{}\n", text(1))] {
                let lines = format!("{start}{}\n", "aB".repeat(digits / 2));
                let refused = read_text(lines.as_bytes()).unwrap_err();
                assert_eq!(refused, CommandErrorCode::HashListOfAnotherKind, "{digits}");
            }
            // Com o mesmo tamanho, mas sem ser um hash, é só uma linha que não serve.
            let lines = format!("{}\n{}\n", text(1), "z".repeat(digits));
            assert_eq!(read_text(lines.as_bytes()).unwrap().invalid, 1);
        }
    }

    /// Uma lista que passa dos limites não entra cortada.
    #[test]
    fn a_list_over_the_limits_is_refused_whole() {
        let most = u8::try_from(SMALL.lines).unwrap();
        let lines = |many: u8| (0..many).map(|byte| text(byte) + "\n").collect::<String>();
        let full = read_text(lines(most).as_bytes()).unwrap();
        assert_eq!(full.hashes.len(), usize::from(most));
        let large = Err(CommandErrorCode::HashListTooLarge);
        assert_eq!(read_text(lines(most + 1).as_bytes()), large);
        // Também o que não conta como hash, em linhas ou em bytes.
        let other = lines(1) + &"x\n".repeat(usize::from(most));
        assert_eq!(read_text(other.as_bytes()), large);
        let blank = lines(1) + &"\n".repeat(4_096);
        assert_eq!(read_text(blank.as_bytes()), large);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("lista.txt");
        File::create(&path)
            .unwrap()
            .set_len(LIMITS.bytes + 1)
            .unwrap();
        let code = |path: &Path| read(path).unwrap_err().code;
        assert_eq!(code(&path), CommandErrorCode::HashListTooLarge);
        assert_eq!(code(folder.path()), CommandErrorCode::InvalidHashList);
        let missing = folder.path().join("não há");
        assert_eq!(code(&missing), CommandErrorCode::InvalidHashList);
    }

    /// `cargo test --release -p app-services -- --ignored --nocapture measure_reading_a_hash_list`.
    /// `FORENSIGHT_HASHES` diz quantos.
    #[test]
    #[ignore = "mede"]
    fn measure_reading_a_hash_list() {
        use std::io::Write as _;
        let many = std::env::var("FORENSIGHT_HASHES");
        let many: u64 = many.map_or(1_000_000, |many| many.parse().unwrap());
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("lista.txt");
        let mut file = io::BufWriter::new(File::create(&path).unwrap());
        for number in 0..many {
            writeln!(file, "{}", hex_of(&Sha256::digest(number.to_le_bytes()))).unwrap();
        }
        file.into_inner().unwrap().sync_all().unwrap();
        let timed = std::time::Instant::now();
        let found = read(&path).unwrap();
        println!(
            "ler {} hashes, {} MiB: {:?}",
            found.hashes.len(),
            found.size_bytes >> 20,
            timed.elapsed()
        );
    }
}
