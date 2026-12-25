//! Interpretação mínima de CREATE TABLE: ordem física, alias de rowid e afinidade.
use crate::MAX_COLUMNS;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aff {
    Int,
    Text,
    Real,
    Blob,
    Num,
}

#[derive(Debug, Clone)]
pub struct Col {
    /// Como foi escrito na declaração.
    pub name: String,
    /// Índice no registo físico; `None` para colunas virtuais.
    pub phys: Option<usize>,
    pub aff: Aff,
    pub alias: bool,
    /// Pode ter sido acrescentada depois (`ALTER TABLE ADD COLUMN`): as linhas mais antigas não a têm.
    pub addable: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Word(String),
    Quoted(String),
    Sym(char),
}

fn tokens(sql: &str) -> Option<Vec<Tok>> {
    let mut out = Vec::new();
    let mut it = sql.chars().peekable();
    while let Some(c) = it.next() {
        if out.len() >= MAX_TOKENS {
            return None;
        }
        match c {
            // Só estes: para o SQLite, um espaço duro (U+00A0) faz parte do nome.
            c if c.is_ascii_whitespace() => {}
            '-' if it.peek() == Some(&'-') => {
                it.by_ref().find(|c| *c == '\n');
            }
            '/' if it.peek() == Some(&'*') => {
                it.next();
                let mut prev = ' ';
                it.by_ref().find(|c| {
                    let end = prev == '*' && *c == '/';
                    prev = *c;
                    end
                })?;
            }
            '"' | '`' | '\'' | '[' => {
                let q = if c == '[' { ']' } else { c };
                let mut s = String::new();
                loop {
                    let c = it.next()?;
                    if c == q {
                        if q != ']' && it.peek() == Some(&q) {
                            it.next();
                        } else {
                            break;
                        }
                    }
                    s.push(c);
                }
                out.push(Tok::Quoted(s));
            }
            c if c.is_alphanumeric() || c == '_' || c == '$' || !c.is_ascii() => {
                let mut s = String::from(c);
                while let Some(c) =
                    it.next_if(|c| c.is_alphanumeric() || *c == '_' || *c == '$' || !c.is_ascii())
                {
                    s.push(c);
                }
                out.push(Tok::Word(s));
            }
            c => out.push(Tok::Sym(c)),
        }
    }
    Some(out)
}

fn is(t: Option<&Tok>, w: &str) -> bool {
    matches!(t, Some(Tok::Word(s)) if s.eq_ignore_ascii_case(w))
}
fn name(t: Option<&Tok>) -> Option<&str> {
    match t? {
        Tok::Word(s) | Tok::Quoted(s) => Some(s),
        Tok::Sym(_) => None,
    }
}
fn affinity(ty: &str) -> Aff {
    let u = ty.to_ascii_uppercase();
    let has = |x: &[&str]| x.iter().any(|x| u.contains(x));
    if has(&["INT"]) {
        Aff::Int
    } else if has(&["CHAR", "CLOB", "TEXT"]) {
        Aff::Text
    } else if u.is_empty() || has(&["BLOB"]) {
        Aff::Blob
    } else if has(&["REAL", "FLOA", "DOUB"]) {
        Aff::Real
    } else {
        Aff::Num
    }
}

/// Uma declaração maior do que isto não vem de uma aplicação: não se gasta memória com ela.
const MAX_TOKENS: usize = 200_000;

/// Só o que está fora de parênteses: `CHECK (...)`, `AS (...)` e `DECIMAL(10, 5)` ficam sem o conteúdo.
fn outside(part: &[Tok]) -> Vec<&Tok> {
    let mut depth = 0usize;
    part.iter()
        .filter(|t| {
            let inside = depth > 0;
            match t {
                Tok::Sym('(') => depth += 1,
                Tok::Sym(')') => depth = depth.saturating_sub(1),
                _ => {}
            }
            !inside
        })
        .collect()
}

/// `without_rowid` vem do tipo da página raiz, não do SQL.
pub fn columns(sql: &str, without_rowid: bool) -> Option<Vec<Col>> {
    let t = tokens(sql)?;
    let open = t.iter().position(|t| *t == Tok::Sym('('))?;
    let mut parts: Vec<Vec<Tok>> = vec![Vec::new()];
    let mut depth = 1usize;
    for tok in t.into_iter().skip(open + 1) {
        match &tok {
            Tok::Sym('(') => depth += 1,
            Tok::Sym(')') => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            Tok::Sym(',') if depth == 1 => {
                if parts.len() >= MAX_COLUMNS {
                    return None;
                }
                parts.push(Vec::new());
                continue;
            }
            _ => {}
        }
        parts.last_mut()?.push(tok);
    }
    if depth != 0 {
        return None;
    }
    struct C {
        name: String,
        ty: String,
        virt: bool,
        /// O tipo é só a palavra INTEGER. `INTEGER(10)` não chega para ser um alias do rowid.
        integer: bool,
        addable: bool,
    }
    let mut cols: Vec<C> = Vec::new();
    let mut pk: Vec<String> = Vec::new();
    let mut unique: BTreeSet<String> = BTreeSet::new();
    let mut inline_desc = false;
    for p in &parts {
        let first = p.first();
        if ["CONSTRAINT", "PRIMARY", "UNIQUE", "CHECK", "FOREIGN"]
            .iter()
            .any(|k| is(first, k))
        {
            let key = p.iter().position(|t| is(Some(t), "PRIMARY"));
            let start = key.map(|i| i + 2).or_else(|| {
                let unique = p.iter().position(|t| is(Some(t), "UNIQUE"));
                unique.map(|i| i + 1)
            });
            let mut expect = false;
            for t in start.into_iter().flat_map(|i| p.iter().skip(i)) {
                match t {
                    Tok::Sym('(' | ',') => expect = true,
                    Tok::Sym(')') => break,
                    t if expect => {
                        let column = name(Some(t))?.to_ascii_lowercase();
                        if key.is_some() {
                            pk.push(column);
                        } else {
                            unique.insert(column);
                        }
                        expect = false;
                    }
                    _ => {}
                }
            }
            continue;
        }
        let n = name(first)?.to_owned();
        let after = outside(p.get(1..)?);
        let mut ty: Vec<&str> = Vec::new();
        let mut arguments = false;
        let stop = [
            "CONSTRAINT",
            "PRIMARY",
            "NOT",
            "NULL",
            "UNIQUE",
            "CHECK",
            "DEFAULT",
            "COLLATE",
            "REFERENCES",
            "GENERATED",
            "AS",
        ];
        for t in &after {
            match t {
                Tok::Word(w) if stop.iter().any(|s| w.eq_ignore_ascii_case(s)) => break,
                Tok::Word(w) | Tok::Quoted(w) => ty.push(w),
                Tok::Sym('(') => arguments = true,
                Tok::Sym(_) => break,
            }
        }
        let find = |word: &str| after.iter().position(|t| is(Some(t), word));
        if let Some(i) = find("PRIMARY") {
            pk.push(n.to_ascii_lowercase());
            inline_desc = is(after.get(i + 2).copied(), "DESC");
        }
        let calculated = after
            .windows(2)
            .position(|w| is(w.first().copied(), "AS") && w.last() == Some(&&Tok::Sym('(')));
        // Só conta logo a seguir ao cálculo: noutro sítio é o nome de outra coisa.
        let stored = calculated.is_some_and(|i| is(after.get(i + 2).copied(), "STORED"));
        let required = after
            .windows(2)
            .any(|w| is(w.first().copied(), "NOT") && is(w.last().copied(), "NULL"));
        cols.push(C {
            integer: !arguments && ty.len() == 1 && ty.first()?.eq_ignore_ascii_case("INTEGER"),
            ty: ty.join(" "),
            virt: calculated.is_some() && !stored,
            // O SQLite recusa acrescentar as outras.
            addable: !stored
                && find("PRIMARY").is_none()
                && find("UNIQUE").is_none()
                && (!required || find("DEFAULT").is_some()),
            name: n,
        });
    }
    if cols.is_empty() {
        return None;
    }
    // A ordem em que as colunas estão gravadas, e a posição de cada uma nessa ordem.
    let mut place: Vec<Option<usize>> = vec![None; cols.len()];
    let mut next = 0usize;
    if without_rowid {
        let mut by_name: BTreeMap<String, usize> = BTreeMap::new();
        for (i, c) in cols.iter().enumerate() {
            by_name.entry(c.name.to_ascii_lowercase()).or_insert(i);
        }
        for k in &pk {
            let place = place.get_mut(*by_name.get(k)?)?;
            // Uma coluna repetida na chave pode ficar gravada uma ou duas vezes: não se adivinha.
            if place.is_some() {
                return None;
            }
            *place = Some(next);
            next += 1;
        }
    }
    for (c, place) in cols.iter().zip(&mut place) {
        if !c.virt && place.is_none() {
            *place = Some(next);
            next += 1;
        }
    }
    let in_key: BTreeSet<&String> = pk.iter().collect();
    let single = pk.len() == 1 && !inline_desc && !without_rowid;
    Some(
        cols.into_iter()
            .zip(place)
            .map(|(c, phys)| {
                let key = c.name.to_ascii_lowercase();
                Col {
                    phys,
                    aff: affinity(&c.ty),
                    alias: single && c.integer && pk.first() == Some(&key),
                    addable: c.addable && !in_key.contains(&key) && !unique.contains(&key),
                    name: c.name,
                }
            })
            .collect(),
    )
}

/// As linhas gravadas com `old` leem-se da mesma maneira com `new`, que só lhe acrescentou colunas no fim.
pub fn extends(old: &[Col], new: &[Col]) -> bool {
    let stored = |cols: &[Col]| {
        let mut cols: Vec<_> = cols.iter().filter(|c| c.phys.is_some()).cloned().collect();
        cols.sort_by_key(|c| c.phys);
        cols
    };
    let (old, new) = (stored(old), stored(new));
    old.len() <= new.len()
        && old.iter().zip(&new).all(|(a, b)| {
            a.name.eq_ignore_ascii_case(&b.name)
                && a.alias == b.alias
                && (a.aff == Aff::Real) == (b.aff == Aff::Real)
        })
}
