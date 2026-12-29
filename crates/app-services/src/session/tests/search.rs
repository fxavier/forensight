//! SEARCH-003: quanto demora a pesquisa num caso com milhões de mensagens. São medições, e não verificações.

use std::{fmt::Write as _, path::PathBuf, process, time::Instant};

use parser_sqlite::{Meta, Origin, Sink as _, Summary, Table, Value as Cell, wire::Encoder};

use super::*;
use crate::command::SearchView;

/// Palavras de mensagens, das mais usadas para as menos usadas.
const WORDS: &str = "de não que a o e é está bom dia para com já vou um tudo em eu te sim mas ok onde casa hoje amanhã \
    lá me se quando agora depois bem obrigado então minha mãe falar vem aqui só isso mais também dinheiro ligar \
    trabalho tarde noite irmão até fazer tenho mandar mensagem número chapa Maputo Matola estou chegar esperar comprar \
    crédito escola mercado amigo família coração pai filha saudade próxima semana sábado domingo reunião polícia carro \
    telefone conta transferência banco m-pesa quanto custa metical documento assinar horário manhã almoço água \
    electricidade hospital médico análise criança aniversário parabéns igreja Beira Nampula Tete Chimoio Inhambane \
    viagem machibombo bilhete fronteira armazém mercadoria combinado encomenda entregar receber fotografia \
    situação problema solução possível impossível atenção urgência verdade confiança ninguém alguém ficámos \
    encontrámos construção capulana xima matapa camarão praia chuva ciclone estrada Zambézia";
const EMOJIS: [&str; 10] = ["😂", "❤️", "🙏🏾", "👍", "😭", "🔥", "🥰", "🚓", "👩🏾‍🌾", "🇲🇿"];
const NAMES: [&str; 12] = [
    "Ana", "João", "Graça", "Amílcar", "Fátima", "Hélder", "Lurdes", "Salomão", "Inês", "Tomé",
    "Júlia", "Eusébio",
];
const SURNAMES: [&str; 12] = [
    "Sitoe",
    "Machava",
    "Muchanga",
    "Nhantumbo",
    "Cossa",
    "Tembe",
    "Mabunda",
    "Conceição",
    "Guambe",
    "Chissano",
    "Matsinhe",
    "Langa",
];
/// Os números que aparecem no telefone.
const PEOPLE: usize = 1200;
/// Uma palavra que está em poucas mensagens, e nenhuma das outras a tem.
const RARE: &str = "Caleidoscópio";
const START_MS: i64 = 1_500_000_000_000;

/// Números que se repetem de uma vez para a outra: a base é sempre a mesma.
struct Dice(u64);

impl Dice {
    const fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: usize) -> usize {
        usize::try_from(self.next() % limit as u64).unwrap()
    }

    /// O primeiro sai muito mais vezes do que o último, como as palavras de uma língua e as pessoas de um telefone.
    fn first_ones(&mut self, limit: usize) -> usize {
        self.below(limit)
            .min(self.below(limit))
            .min(self.below(limit))
    }

    /// Quase sempre curta, às vezes comprida.
    fn text(&mut self, words: &[&str], out: &mut String) {
        out.clear();
        let count = match self.below(20) {
            0..8 => 1 + self.below(5),
            8..17 => 5 + self.below(15),
            _ => 20 + self.below(60),
        };
        for index in 0..count {
            if index > 0 {
                out.push(' ');
            }
            out.push_str(words[self.first_ones(words.len())]);
        }
        if self.below(6) == 0 {
            out.push(' ');
            out.push_str(EMOJIS[self.below(EMOJIS.len())]);
        }
    }
}

fn phone(person: usize) -> String {
    format!("25884{:07}", 1_234_567 + person * 7919)
}

fn name(person: usize) -> String {
    let (first, last) = (person % NAMES.len(), person / NAMES.len() % SURNAMES.len());
    format!("{} {} {}", NAMES[first], SURNAMES[last], person / 144)
}

/// O que o parser diz de uma base com `count` mensagens, a passar pelo caminho verdadeiro: linhas, mensagens e fim.
fn fill(app: &App, case_id: &str, object_id: Id, count: usize, whatsapp: bool) {
    let code = app.code(Command::StartProcessing(StartProcessingInput {
        case_id: case_id.to_owned(),
        object_id: String::from(object_id),
        password: None,
        key_object_id: None,
    }));
    assert_eq!(code, None);
    let job_id = app.parsing();
    let mut dice = Dice(if whatsapp { 7 } else { 11 });
    let words: Vec<_> = WORDS.split_whitespace().collect();
    let mut out = Encoder::new(|bytes: &[u8]| app.output(job_id, bytes));
    let (table, columns): (_, &[&str]) = if whatsapp {
        (
            "messages",
            &[
                "_id",
                "key_remote_jid",
                "key_from_me",
                "key_id",
                "status",
                "data",
                "timestamp",
                "media_wa_type",
                "remote_resource",
                "received_timestamp",
            ],
        )
    } else {
        (
            "sms",
            &[
                "_id",
                "thread_id",
                "address",
                "person",
                "date",
                "date_sent",
                "protocol",
                "read",
                "status",
                "type",
                "body",
                "service_center",
                "seen",
            ],
        )
    };
    out.table(Table {
        name: table,
        previous: false,
        columns: Some(&mut columns.iter().copied()),
    });
    if whatsapp {
        out.table(Table {
            name: "wa_contacts",
            previous: false,
            columns: Some(&mut ["_id", "jid", "number", "display_name"].iter().copied()),
        });
    }
    let meta = |table, row: usize, lost| Meta {
        origin: if lost {
            Origin::Recovered
        } else {
            Origin::Live
        },
        table: Some(table),
        rowid: Some(i64::try_from(row).unwrap()),
        page: u32::try_from(row / 25 + 2).unwrap(),
        offset: u16::try_from(row % 25 * 150).unwrap(),
        truncated: row % 5000 == 9,
        version: None,
    };
    let mut text = String::new();
    let mut key = String::new();
    for row in 1..=count {
        let person = dice.first_ones(PEOPLE);
        dice.text(&words, &mut text);
        // Cinco em cada milhão.
        if row % 200_000 == 777 {
            text.push(' ');
            text.push_str(RARE);
        }
        let sent = dice.below(2) == 0;
        // Pela ordem em que chegaram, uma por minuto, com algum atraso.
        let time = START_MS + i64::try_from(row * 60_000 + dice.below(300_000)).unwrap();
        let lost = dice.below(50) == 0;
        let text = Cell::Text(text.as_bytes().into());
        let id = Cell::Null;
        if whatsapp {
            let group = dice.below(3) == 0;
            let own = phone(person) + "@s.whatsapp.net";
            let chat = if group {
                format!("1203630{:011}@g.us", person % 60)
            } else {
                own.clone()
            };
            key.clear();
            write!(key, "3EB0{:016X}", dice.next()).unwrap();
            let writer = if group && !sent {
                Cell::Text(own.as_bytes().into())
            } else {
                Cell::Null
            };
            let mut cells = [
                id,
                Cell::Text(chat.as_bytes().into()),
                Cell::Int(sent.into()),
                Cell::Text(key.as_bytes().into()),
                Cell::Int(if sent { 13 } else { 0 }),
                text,
                Cell::Int(time),
                Cell::Text(b"0".into()),
                writer,
                Cell::Int(time + 900),
            ]
            .into_iter();
            out.row(&meta(0, row, lost), &mut cells);
        } else {
            let address = format!("+{}", phone(person));
            let mut cells = [
                id,
                Cell::Int(i64::try_from(person).unwrap()),
                Cell::Text(address.as_bytes().into()),
                Cell::Null,
                Cell::Int(time),
                Cell::Int(time - 900),
                Cell::Int(0),
                Cell::Int(1),
                Cell::Int(-1),
                Cell::Int(if sent { 2 } else { 1 }),
                text,
                Cell::Text(b"+258840000001".into()),
                Cell::Int(1),
            ]
            .into_iter();
            out.row(&meta(0, row, lost), &mut cells);
        }
    }
    let mut rows = count;
    if whatsapp {
        rows += PEOPLE;
        for person in 0..PEOPLE {
            let (number, name) = (phone(person), name(person));
            let mut cells = [
                Cell::Null,
                Cell::Text((number.clone() + "@s.whatsapp.net").into_bytes().into()),
                Cell::Text(number.into_bytes().into()),
                Cell::Text(name.as_bytes().into()),
            ]
            .into_iter();
            out.row(&meta(1, person + 1, false), &mut cells);
        }
    }
    out.end(&Summary {
        rows: rows as u64,
        ..Summary::default()
    });
    drop(out);
    app.finish(job_id, None);
}

/// Um caso com três quintos das mensagens no WhatsApp e o resto em SMS, e a sua `case.db`.
fn large_case(count: usize) -> (App, String, PathBuf) {
    let (app, id, objects) = App::with_evidence();
    let path = app
        .folder
        .path()
        .join("data/cases")
        .join(&id)
        .join("case.db");
    let whatsapp = count * 3 / 5;
    for (object, count, whatsapp) in [
        (objects[0], whatsapp, true),
        (objects[1], count - whatsapp, false),
    ] {
        let started = Instant::now();
        fill(&app, &id, object, count, whatsapp);
        println!("{count} mensagens em {:?}", started.elapsed());
        // A sessão só dura um certo tempo do relógio a fingir; o verdadeiro não conta.
        app.enter("rui", PASSWORD);
    }
    println!(
        "case.db com {} MiB",
        fs::metadata(&path).unwrap().len() >> 20
    );
    (app, id, path)
}

fn number(name: &str, default: usize) -> usize {
    std::env::var(name).map_or(default, |value| value.parse().unwrap())
}

fn search(app: &App, case_id: &str, text: &str, person: &str) -> SearchView {
    let input = SearchInput {
        case_id: case_id.to_owned(),
        text: text.to_owned(),
        person: person.to_owned(),
        from_ms: None,
        until_ms: None,
        application: None,
        session_id: None,
        kind: None,
        lost: false,
        marked: false,
        skip: 0,
    };
    match app.core.dispatch(Command::SearchArtifacts(input)) {
        Ok(Reply::Search(found)) => found,
        other => panic!("unexpected {other:?}"),
    }
}

/// Segundos de processador que este processo já gastou: com a máquina ocupada, dizem o que é da pesquisa.
fn processor() -> f64 {
    let own = process::id().to_string();
    let told = process::Command::new("ps")
        .args(["-o", "time=", "-p", &own])
        .output();
    let told = String::from_utf8(told.unwrap().stdout).unwrap();
    let parts = told.trim().split(':');
    parts.fold(0.0, |all, part| all * 60.0 + part.parse::<f64>().unwrap())
}

fn load() -> String {
    let told = process::Command::new("uptime").output().unwrap();
    String::from_utf8(told.stdout).unwrap().trim().to_owned()
}

/// `FORENSIGHT_MESSAGES` é quantas (5 milhões), e `FORENSIGHT_ROUNDS` quantas vezes se repete cada pesquisa (20, ou só
/// 5 das que demoram muito). `FORENSIGHT_COLD_ROUNDS` é o mesmo a frio (5).
/// `FORENSIGHT_COLD` é um programa que tira da memória do sistema o ficheiro que recebe; sem ele, só se mede a quente.
#[test]
#[ignore = "faz uma base de muitos gigabytes e demora"]
fn measure_a_large_case() {
    let (app, id, path) = large_case(number("FORENSIGHT_MESSAGES", 5_000_000));
    let whole = phone(700);
    let searches = [
        ("timeline vazia", "", ""),
        ("palavra rara", "caleidoscopio", ""),
        ("palavra comum", "amanha", ""),
        ("pessoa, por número", "", &*whole),
        ("pessoa, por nome", "", "graca tembe 4"),
        ("duas letras", "xi", ""),
    ];
    // Para comparar duas versões do programa: têm de encontrar o mesmo.
    for (what, text, person) in searches {
        let found = search(&app, &id, text, person);
        let ids: Vec<_> = found.found.iter().map(|one| one.artifact.id).collect();
        println!(
            "{what}: {} na base, {} recuperadas, {} por ler, {} sem se saber de quem, {ids:?}",
            found.total, found.lost_total, found.unread, found.anonymous,
        );
    }
    let cold = std::env::var_os("FORENSIGHT_COLD");
    let warm_rounds = number("FORENSIGHT_ROUNDS", 20);
    for (state, rounds) in [
        ("a frio", number("FORENSIGHT_COLD_ROUNDS", 5)),
        ("a quente", warm_rounds),
    ] {
        if rounds == 0 || state == "a frio" && cold.is_none() {
            continue;
        }
        println!("{state}: {}", load());
        let mut taken = [const { Vec::new() }; 6];
        // Às voltas, e não uma de cada vez: um pico de carga não cai todo na mesma.
        for _ in 0..rounds {
            for ((_, text, person), taken) in searches.iter().zip(&mut taken) {
                // Uma que já demorou muito não precisa de mais vezes para se saber que demora.
                if taken.len() >= 5
                    && taken.iter().map(|one: &(f64, f64, u64)| one.0).sum::<f64>() > 60.0
                {
                    continue;
                }
                if state == "a frio" {
                    let program = cold.as_ref().unwrap();
                    assert!(
                        process::Command::new(program)
                            .arg(&path)
                            .status()
                            .unwrap()
                            .success()
                    );
                }
                let (before, started) = (processor(), Instant::now());
                let found = search(&app, &id, text, person);
                let elapsed = started.elapsed().as_secs_f64();
                taken.push((elapsed, processor() - before, found.total));
            }
        }
        println!("{state}: {}", load());
        for ((what, ..), mut taken) in searches.iter().zip(taken) {
            taken.sort_by(|one, other| one.0.total_cmp(&other.0));
            // A que fica acima da parte pedida das outras.
            let at = |part: usize| taken[(taken.len() * part).div_ceil(100).max(1) - 1].0;
            let mut own: Vec<_> = taken.iter().map(|one| one.1).collect();
            own.sort_by(f64::total_cmp);
            println!(
                "{state}, {what}: {} encontradas, {} vezes, p50 {:.2} s, p95 {:.2} s, menor {:.2} s, processador {:.2} s",
                taken[0].2,
                taken.len(),
                at(50),
                at(95),
                taken[0].0,
                own[own.len() / 2],
            );
        }
    }
}

/// O que custaria um índice de trigramas dentro da `case.db` (docs/04-ERD.md, «Indexes»): um protótipo, que não é o do
/// produto. `FORENSIGHT_MESSAGES` é quantas mensagens (1 milhão).
#[test]
#[ignore = "faz uma base grande e demora"]
fn measure_a_trigram_index() {
    let (app, id, path) = large_case(number("FORENSIGHT_MESSAGES", 1_000_000));
    let key = lock(&app.broker).cases[0].database_key.clone();
    let mut db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(&format!(
        "PRAGMA key = \"x'{key}'\"; PRAGMA synchronous = FULL; PRAGMA temp_store = MEMORY;"
    ))
    .unwrap();
    let told = |db: &rusqlite::Connection, query: &str| -> String {
        db.query_row(query, [], |row| row.get(0)).unwrap()
    };
    println!(
        "SQLite {}, SQLCipher {}, FTS5 {}",
        told(&db, "SELECT sqlite_version()"),
        told(&db, "PRAGMA cipher_version"),
        told(&db, "SELECT sqlite_compileoption_used('ENABLE_FTS5')||''"),
    );
    let size = |db: &rusqlite::Connection| -> i64 {
        db.query_row(
            "SELECT (SELECT * FROM pragma_page_count) * (SELECT * FROM pragma_page_size)",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    let mib = |bytes: i64| bytes >> 20;

    // Para saber as que têm o texto cortado sem ler `parsed_row`.
    let (before, started) = (size(&db), Instant::now());
    db.execute_batch("CREATE INDEX parsed_row_truncated ON parsed_row (id) WHERE truncated = 1")
        .unwrap();
    println!(
        "índice das cortadas: {:?}, {} KiB",
        started.elapsed(),
        (size(&db) - before) >> 10
    );
    for (how, cut) in [
        (
            "na tabela",
            "(SELECT truncated FROM parsed_row AS r WHERE r.id = row_id)",
        ),
        (
            "no índice",
            "EXISTS (SELECT 1 FROM parsed_row AS r INDEXED BY parsed_row_truncated
                     WHERE r.id = row_id AND truncated = 1)",
        ),
    ] {
        let started = Instant::now();
        let query = format!("SELECT SUM({cut} AND length(text) >= 0)||'' FROM artifact");
        println!(
            "cortadas {how}: {} em {:?}",
            told(&db, &query),
            started.elapsed()
        );
    }

    // Um número para cada registo, pela ordem do ecrã: a página mais recente sai do fim do índice, sem se ordenar.
    let (before, started) = (size(&db), Instant::now());
    db.execute_batch(
        "CREATE TABLE searched (number INTEGER PRIMARY KEY, artifact_id INTEGER NOT NULL) STRICT;
         INSERT INTO searched (artifact_id)
         SELECT id FROM artifact WHERE kind IN ('MESSAGE', 'CALL') ORDER BY lost DESC, time_ms, id;",
    )
    .unwrap();
    println!(
        "ordem: {:?}, {} MiB",
        started.elapsed(),
        mib(size(&db) - before)
    );

    const TEXTS: &str =
        "SELECT s.number, a.text, a.subject, a.name, a.chat_name, a.number, a.chat, a.recipients
         FROM searched AS s CROSS JOIN artifact AS a ON a.id = s.artifact_id";
    let texts = |row: &rusqlite::Row<'_>| -> Vec<String> {
        let all = (1..8).map(|column| row.get::<_, Option<String>>(column).unwrap());
        all.flatten().collect()
    };
    for detail in ["full", "none"] {
        db.execute_batch(&format!(
            "CREATE VIRTUAL TABLE trigrams_{detail} USING fts5(text, content = '', columnsize = 0,
               detail = {detail}, tokenize = 'trigram case_sensitive 1')"
        ))
        .unwrap();
        let (before, spent, started) = (size(&db), processor(), Instant::now());
        let (mut last, mut longest) = (0_i64, Duration::ZERO);
        loop {
            let batch = Instant::now();
            let transaction = db.transaction().unwrap();
            let mut count = 0;
            {
                let query = format!("{TEXTS} WHERE s.number > ?1 ORDER BY s.number LIMIT 20000");
                let mut read = transaction.prepare(&query).unwrap();
                let insert = format!("INSERT INTO trigrams_{detail} (rowid, text) VALUES (?1, ?2)");
                let mut insert = transaction.prepare(&insert).unwrap();
                let mut rows = read.query([last]).unwrap();
                while let Some(row) = rows.next().unwrap() {
                    last = row.get(0).unwrap();
                    let all: Vec<_> = texts(row)
                        .iter()
                        .map(|text| super::super::search::plain(text))
                        .collect();
                    insert
                        .execute(rusqlite::params![last, all.join("\n")])
                        .unwrap();
                    count += 1;
                }
            }
            transaction.commit().unwrap();
            longest = longest.max(batch.elapsed());
            if count == 0 {
                break;
            }
        }
        println!(
            "trigramas, detail={detail}: {last} registos em {:?} ({:.0} s de processador), maior lote {longest:?}, {} MiB",
            started.elapsed(),
            processor() - spent,
            mib(size(&db) - before),
        );
    }
    println!("com tudo: {} MiB; {}", mib(size(&db)), load());

    for (what, text) in [
        ("palavra rara", "caleidoscopio".to_owned()),
        ("palavra comum", "amanha".to_owned()),
        ("três letras", "sao".to_owned()),
        ("número", phone(700)),
    ] {
        let found = search(&app, &id, &text, "");
        for detail in ["full", "none"] {
            let letters: Vec<_> = text.chars().collect();
            let wanted = if detail == "full" {
                format!("\"{text}\"")
            } else {
                // Sem as posições, só se sabe que estão lá todos os pedaços, e não que estão seguidos.
                let parts = letters
                    .windows(3)
                    .map(|part| format!("\"{}\"", part.iter().collect::<String>()));
                parts.collect::<Vec<_>>().join(" AND ")
            };
            let table = format!("trigrams_{detail}");
            let mut counts = Vec::new();
            let mut taken = [const { Vec::new() }; 3];
            for _ in 0..5 {
                let started = Instant::now();
                let count = format!("SELECT COUNT(*) FROM {table} WHERE {table} MATCH ?1");
                counts.push(
                    db.query_row(&count, [&wanted], |row| row.get::<_, u64>(0))
                        .unwrap(),
                );
                taken[0].push(started.elapsed());
                let started = Instant::now();
                let page = format!(
                    "SELECT rowid FROM {table} WHERE {table} MATCH ?1 ORDER BY rowid DESC LIMIT 50"
                );
                let mut page = db.prepare(&page).unwrap();
                assert!(
                    page.query_map([&wanted], |row| row.get::<_, i64>(0))
                        .unwrap()
                        .count()
                        <= 50
                );
                taken[1].push(started.elapsed());
            }
            // Ler cada candidato para o confirmar.
            let started = Instant::now();
            let query = format!(
                "{TEXTS} WHERE s.number IN (SELECT rowid FROM {table} WHERE {table} MATCH ?1)"
            );
            let mut read = db.prepare(&query).unwrap();
            let mut rows = read.query([&wanted]).unwrap();
            let mut confirmed = 0_u64;
            while let Some(row) = rows.next().unwrap() {
                let all = texts(row);
                confirmed += u64::from(super::super::search::has_all(
                    std::slice::from_ref(&text),
                    all.iter().map(String::as_str),
                ));
            }
            taken[2].push(started.elapsed());
            taken.iter_mut().for_each(|taken| taken.sort_unstable());
            println!(
                "{what}, detail={detail}: {} candidatos; contar {:?}, página {:?}, confirmar todos {:?}",
                counts[0], taken[0][2], taken[1][2], taken[2][0],
            );
            // O mesmo que a leitura total.
            assert_eq!(confirmed, found.total + found.lost_total, "{what}");
        }
    }
}
