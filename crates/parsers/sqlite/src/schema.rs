//! Interpretação mínima de CREATE TABLE: ordem física, alias de rowid e afinidade.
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
        match c {
            c if c.is_whitespace() => {}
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
    }
    let mut cols: Vec<C> = Vec::new();
    let mut pk: Vec<String> = Vec::new();
    let mut inline_desc = false;
    for p in &parts {
        let first = p.first();
        if ["CONSTRAINT", "PRIMARY", "UNIQUE", "CHECK", "FOREIGN"]
            .iter()
            .any(|k| is(first, k))
        {
            if let Some(i) = p.iter().position(|t| is(Some(t), "PRIMARY")) {
                let mut expect = false;
                for t in p.iter().skip(i + 2) {
                    match t {
                        Tok::Sym('(' | ',') => expect = true,
                        Tok::Sym(')') => break,
                        t if expect => {
                            pk.push(name(Some(t))?.to_owned());
                            expect = false;
                        }
                        _ => {}
                    }
                }
            }
            continue;
        }
        let n = name(first)?.to_owned();
        let mut ty = String::new();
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
        for t in p.iter().skip(1) {
            match t {
                Tok::Word(w) if !stop.iter().any(|s| w.eq_ignore_ascii_case(s)) => {
                    if !ty.is_empty() {
                        ty.push(' ');
                    }
                    ty.push_str(w);
                }
                Tok::Quoted(w) => ty.push_str(w),
                _ => break,
            }
        }
        if let Some(i) = p.iter().position(|t| is(Some(t), "PRIMARY")) {
            pk.push(n.clone());
            inline_desc = is(p.get(i + 2), "DESC");
        }
        let gen_ = p
            .windows(2)
            .any(|w| is(w.first(), "AS") && w.last() == Some(&Tok::Sym('(')));
        let virt = gen_ && !p.iter().any(|t| is(Some(t), "STORED"));
        cols.push(C { name: n, ty, virt });
    }
    if cols.is_empty() {
        return None;
    }
    let mut order: Vec<usize> = Vec::new();
    if without_rowid {
        for k in &pk {
            let i = cols.iter().position(|c| c.name.eq_ignore_ascii_case(k))?;
            if !order.contains(&i) {
                order.push(i);
            }
        }
    }
    for (i, c) in cols.iter().enumerate() {
        if !c.virt && !order.contains(&i) {
            order.push(i);
        }
    }
    let single = pk.len() == 1 && !inline_desc && !without_rowid;
    Some(
        cols.iter()
            .enumerate()
            .map(|(i, c)| Col {
                name: c.name.clone(),
                phys: order.iter().position(|x| *x == i),
                aff: affinity(&c.ty),
                alias: single
                    && pk.first().is_some_and(|k| k.eq_ignore_ascii_case(&c.name))
                    && c.ty.eq_ignore_ascii_case("INTEGER"),
            })
            .collect(),
    )
}
