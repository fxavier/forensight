//! SEARCH-003: com o índice, inteiro, a meio ou desfeito, encontra-se o mesmo que a ler tudo.

use parser_sqlite::Origin;

use super::{
    analyses::{analyse, sms},
    search::{Dice, WORDS, fill, name, phone},
    *,
};
use crate::command::{FoundView, SearchView};

/// O que se escreve de maneiras que podem enganar um índice.
const ODD: [&str; 16] = [
    "zero\0escondido caleidoscópio",
    "reservado\u{fffe}aqui e troca\u{fffd}do",
    "İstanbul ΌΣΟΣ Straße ﬁm",
    "cafe\u{301} CAFÉ caf\u{e9}",
    "a\u{5b0}\u{323}\u{301}b acentos\u{327}\u{5b1} trocados",
    "família 👩🏾‍🌾👩🏾‍🌾 ❤️ e ❤ 🇲🇿🇲🇿",
    "diz \"olá mundo\" AND NOT x* ^y (z)",
    "\"\"\" '' \\ % _ -- ; NEAR(a b)",
    "linha um\nlinha\u{2028}dois\ttab\u{a0}duro",
    "한국어 日本語 中文字",
    "ab",
    "",
    "x\u{200d}y\u{200b}z",
    "𝕬𝖇𝖈 letras de quatro bytes 𐍈𐍈𐍈",
    "o mesmo o mesmo o mesmo",
    "ａｂｃ largas",
];

impl App {
    /// Faz o índice de um caso, ou só tantos lotes. Devolve quantos fez.
    pub(super) fn index(&self, case_id: &str, most: usize) -> usize {
        assert_eq!(self.code(Command::GetCase(case(case_id))), None);
        (0..most).take_while(|_| self.core.tick()).count()
    }

    fn raw(&self, case_id: &str) -> rusqlite::Connection {
        let key = lock(&self.broker).cases[0].database_key.clone();
        let path = self.data().join("cases").join(case_id).join("case.db");
        let db = rusqlite::Connection::open(path).unwrap();
        db.execute_batch(&format!("PRAGMA key = \"x'{key}'\";"))
            .unwrap();
        db
    }

    /// Tudo o que está no índice, com o lugar de cada três letras. O que lá estivesse duas vezes via-se duas vezes.
    pub(super) fn indexed(&self, case_id: &str) -> Vec<String> {
        let db = self.raw(case_id);
        let mut all = Vec::new();
        for part in ["search_artifact", "search_document"] {
            db.execute_batch(&format!(
                "CREATE VIRTUAL TABLE temp.{part}_seen USING fts5vocab(main, {part}, instance)"
            ))
            .unwrap();
            let told = format!(
                "SELECT '{part}' || hex(term) || ' ' || doc || ' ' || offset FROM temp.{part}_seen"
            );
            let mut told = db.prepare(&told).unwrap();
            let told = told.query_map([], |row| row.get::<_, String>(0)).unwrap();
            all.extend(told.map(Result::unwrap));
        }
        let mut records = db
            .prepare(
                "SELECT concat_ws('|', r.artifact_id, r.time_ms, r.incomplete, p.job_number, p.kind, p.lost, p.outgoing,
                   quote(p.number), quote(p.chat), quote(p.recipients), quote(p.name), quote(p.chat_name))
                 FROM search_record AS r JOIN search_party AS p ON p.id = r.party_id",
            )
            .unwrap();
        let records = records.query_map([], |row| row.get(0)).unwrap();
        all.extend(records.map(Result::unwrap));
        all.sort_unstable();
        all
    }

    fn seek(&self, input: SearchInput) -> SearchView {
        match self.core.dispatch(Command::SearchArtifacts(input)) {
            Ok(Reply::Search(found)) => found,
            other => panic!("unexpected {other:?}"),
        }
    }
}

fn input(case_id: &str, text: &str) -> SearchInput {
    SearchInput {
        case_id: case_id.to_owned(),
        text: text.to_owned(),
        person: String::new(),
        from_ms: None,
        until_ms: None,
        application: None,
        session_id: None,
        kind: None,
        lost: false,
        marked: false,
        include: Vec::new(),
        skip: 0,
    }
}

/// WhatsApp com grupos e contactos, SMS, e as mensagens de [`ODD`].
fn full_case(messages: usize) -> (App, String) {
    let (app, id, objects) = App::with_evidence();
    fill(&app, &id, objects[0], messages, true);
    fill(&app, &id, objects[1], messages / 2, false);
    assert_eq!(app.code(analyse(&id, objects[2])), None);
    let job = app.parsing();
    let rows: Vec<_> = (0_i64..)
        .zip(ODD)
        .map(|(row, text)| {
            let origin = if row % 5 == 4 {
                Origin::Recovered
            } else {
                Origin::Live
            };
            (
                origin,
                Some(row),
                1_500_000_000_000 + row * 86_400_000,
                text,
            )
        })
        .collect();
    app.output(job, &sms(&rows, true));
    app.finish(job, None);
    app.enter("rui", PASSWORD);
    (app, id)
}

/// Um pedaço de um texto, às vezes de várias palavras, e às vezes com outras letras maiúsculas e sem os acentos.
fn piece(dice: &mut Dice, text: &str) -> String {
    let letters: Vec<_> = text.chars().collect();
    if letters.is_empty() {
        return String::new();
    }
    let start = dice.below(letters.len());
    let longest = if dice.below(3) == 0 { 25 } else { 9 };
    let length = 1 + dice.below(longest);
    let piece = letters.iter().skip(start).take(length).collect::<String>();
    match dice.below(4) {
        0 => piece.to_uppercase(),
        1 => super::super::search::plain(&piece),
        _ => piece,
    }
}

fn asked(dice: &mut Dice, case_id: &str, texts: &[String]) -> SearchInput {
    let words: Vec<_> = WORDS.split_whitespace().collect();
    let any = |dice: &mut Dice| {
        let text = &texts[dice.below(texts.len())];
        piece(dice, text)
    };
    let (someone, other) = (dice.below(1200), dice.below(300));
    let text = match dice.below(12) {
        0 => String::new(),
        1 => words[dice.below(words.len())].to_owned(),
        2 => any(dice) + " " + &any(dice),
        3 => piece(dice, &phone(someone)),
        4 => piece(dice, &name(someone)),
        5 => {
            let odd = ODD[dice.below(ODD.len())];
            piece(dice, odd)
        }
        _ => any(dice),
    };
    let person = match dice.below(8) {
        0 => name(dice.first_ones(300)),
        1 => phone(dice.first_ones(300)),
        2 => piece(dice, &phone(other)),
        3 => piece(dice, &name(other)),
        _ => String::new(),
    };
    let time =
        |dice: &mut Dice| 1_500_000_000_000 + i64::try_from(dice.below(1500)).unwrap() * 60_000;
    let bounded = dice.below(5) == 0;
    let from_ms = bounded.then(|| time(dice));
    let until_ms = (bounded && dice.below(2) == 0).then(|| time(dice));
    SearchInput {
        person,
        from_ms,
        until_ms,
        application: (dice.below(10) == 0).then(|| "WHATSAPP".to_owned()),
        kind: match dice.below(12) {
            0 => Some(ArtifactKind::Contact),
            1 => Some(ArtifactKind::Message),
            2 => Some(ArtifactKind::Call),
            _ => None,
        },
        lost: dice.below(4) == 0,
        marked: dice.below(12) == 0,
        skip: if dice.below(8) == 0 { 50 } else { 0 },
        ..input(case_id, &text)
    }
}

/// `FUZZ_SEARCH` é quantas pesquisas, e `FUZZ_MESSAGES` em quantas mensagens.
#[test]
fn the_index_finds_the_same_as_reading_everything() {
    let number = |name: &str, default| {
        std::env::var(name).map_or(default, |value| value.parse::<usize>().unwrap())
    };
    let (app, id) = full_case(number("FUZZ_MESSAGES", 700));
    let mut texts: Vec<_> = ODD.map(str::to_owned).into();
    for skip in [0, 50, 100, 150, 200, 250, 300] {
        let page = app
            .seek(SearchInput {
                skip,
                ..input(&id, "")
            })
            .found;
        for found in &page {
            let artifact = &found.record().unwrap().artifact;
            texts.extend(artifact.text.clone());
            if artifact.id % 9 == 0 {
                app.core
                    .dispatch(Command::Bookmark(BookmarkInput {
                        case_id: id.clone(),
                        artifact_id: artifact.id,
                        marked: true,
                        note: String::new(),
                    }))
                    .unwrap();
            }
        }
    }
    let mut dice = Dice(number("FUZZ_SEED", 5) as u64);
    let mut all: Vec<_> = (0..number("FUZZ_SEARCH", 150))
        .map(|_| asked(&mut dice, &id, &texts))
        .collect();
    // As três letras que se seguem, em cada sítio dos textos que podem enganar.
    for text in ODD {
        let letters: Vec<_> = text.chars().collect();
        let threes = letters.windows(3);
        all.extend(threes.map(|three| input(&id, &three.iter().collect::<String>())));
    }
    let expected: Vec<_> = all.iter().map(|input| app.seek(input.clone())).collect();
    let some = expected
        .iter()
        .filter(|view| !view.found.is_empty())
        .count();
    assert!(some > 40, "{some}");
    let same = |when: &str| {
        for (input, expected) in all.iter().zip(&expected) {
            assert_eq!(app.seek(input.clone()), *expected, "{when}: {input:?}");
        }
    };
    // Com uma análise já pronta e outra a meio.
    assert_eq!(app.index(&id, 8), 8);
    same("a meio");
    app.index(&id, usize::MAX);
    same("inteiro");
    println!("{} pesquisas, {some} com resultados", all.len());
}

/// Um lote que falha não deixa nada, e o que se segue continua dali.
#[test]
fn an_index_cut_in_the_middle_goes_on_without_repeating_or_skipping() {
    let (app, id) = full_case(1200);
    app.index(&id, usize::MAX);
    let whole = app.indexed(&id);
    assert!(whole.len() > 10_000, "{}", whole.len());

    app.tamper(&id, "UPDATE search_index SET rule = 0");
    // Um registo que está a meio de um lote.
    let at = "(SELECT MIN(id) + 1300 FROM artifact)";
    app.index(&id, 1);
    app.tamper(
        &id,
        &format!(
            "CREATE TABLE falha AS SELECT {at} AS id; CREATE TRIGGER falha BEFORE INSERT ON search_record
             WHEN NEW.artifact_id = (SELECT id FROM falha) BEGIN SELECT RAISE(ABORT, 'falha'); END"
        ),
    );
    let mut app = app;
    let mut stopped = 0;
    // Não insiste numa falha, até se voltar a abrir o caso.
    while app.index(&id, 1) == 1 && stopped < 100 {
        stopped += 1;
        // A aplicação fecha-se entre cada lote.
        app = app.restart();
        app.enter("rui", PASSWORD);
    }
    assert!((1..100).contains(&stopped), "{stopped}");
    assert!(!app.core.tick());
    let partial = app.indexed(&id);
    assert!(partial.len() < whole.len());
    app.tamper(&id, "DROP TRIGGER falha; DROP TABLE falha");
    while app.index(&id, 1) == 1 {
        app = app.restart();
        app.enter("rui", PASSWORD);
    }
    assert!(app.indexed(&id) == whole);
}

/// Não é ele que guarda nada: apaga-se, e volta a fazer-se. Feito com outra regra não se usa.
#[test]
fn the_index_can_be_thrown_away() {
    let (app, id) = full_case(1200);
    let total = || app.seek(input(&id, "capulana")).total;
    let person = || {
        app.seek(SearchInput {
            person: phone(3),
            ..input(&id, "")
        })
        .total
    };
    let (expected, theirs) = (total(), person());
    assert!(expected > 0 && theirs > 0);
    app.index(&id, usize::MAX);
    let whole = app.indexed(&id);
    assert_eq!((total(), person()), (expected, theirs));

    // Estragado, vê-se que era por ele que se procurava.
    app.tamper(
        &id,
        "INSERT INTO search_artifact (search_artifact) VALUES ('delete-all'); DELETE FROM search_record",
    );
    assert_eq!((total(), person()), (0, 0));
    app.tamper(&id, "UPDATE search_index SET rule = 0");
    assert_eq!((total(), person()), (expected, theirs));
    // DB-001: as letras que ele guarda também não estão em claro.
    let home = app.data().join("cases").join(&id);
    for file in fs::read_dir(home).unwrap() {
        let bytes = fs::read(file.unwrap().path()).unwrap();
        for clear in ["trigram", "caleid", "machibombo"] {
            assert!(
                !bytes
                    .windows(clear.len())
                    .any(|part| part == clear.as_bytes())
            );
        }
    }
    app.index(&id, usize::MAX);
    assert_eq!((total(), person()), (expected, theirs));
    assert!(app.indexed(&id) == whole);
}

/// Só com o cofre aberto e sem nada a correr, e para quem pode ver o caso.
#[test]
fn the_index_waits_for_its_turn() {
    let (app, id, objects) = App::with_evidence();
    fill(&app, &id, objects[0], 1200, true);
    app.enter("rui", PASSWORD);
    assert_eq!(app.index(&id, 1), 1);
    assert_eq!(app.code(analyse(&id, objects[1])), None);
    assert!(!app.core.tick());
    let job = app.parsing();
    app.output(
        job,
        &sms(&[(Origin::Live, Some(1), 5, "capulana nova")], false),
    );
    app.finish(job, None);
    // Sem se abrir o caso: a análise acabou.
    assert!(app.core.tick());
    assert_eq!(app.code(Command::Lock), None);
    assert!(!app.core.tick());
    app.core.dispatch(reauthenticate(PASSWORD)).unwrap();
    assert!(app.core.tick());
    // Quem não é do caso não o continua.
    app.enter("ana", PASSWORD);
    assert!(!app.core.tick());
    app.enter("rui", PASSWORD);
    app.index(&id, usize::MAX);
    let found = app.seek(input(&id, "capulana nova"));
    assert_eq!(found.total, 1);
    let FoundView::Record(record) = &found.found[0] else {
        panic!("{found:?}");
    };
    // O que se anulou não aparece, com o índice feito.
    let session = app.evidence(&id).remove(0).session_id;
    assert_eq!(record.artifact.text.as_deref(), Some("capulana nova"));
    assert_eq!(app.code(void(&id, &session, "engano")), None);
    assert_eq!(app.seek(input(&id, "capulana nova")).total, 0);
    assert_eq!(app.code(restore_import(&id, &session)), None);
    assert_eq!(app.seek(input(&id, "capulana nova")).total, 1);
}

/// Se isto falhar, `plain` mudou (uma versão nova do Unicode, por exemplo), e o `RULE` do índice tem de subir.
#[test]
fn a_new_way_to_write_the_text_needs_a_new_index() {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for letter in '\0'..=char::MAX {
        for byte in super::super::search::plain(&format!("{letter}a\u{301}{letter}\u{5b0}")).bytes()
        {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    assert_eq!(
        (super::super::index::RULE, hash),
        (1, 324_723_157_227_400_281)
    );
}
