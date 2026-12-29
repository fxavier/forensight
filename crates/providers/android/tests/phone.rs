//! O provider contra um telefone falso, e contra um que não cumpre nada.

#![forbid(unsafe_code)]

use std::{io, sync::LazyLock, time::Duration};

use protocol::{FoundItem, Id, PlanItem, ReasonCode};
use provider_android::{AdbKey, Fault, ListStop, Patience, Phone, Pipe, ReadStop};
use test_phone::{FakePhone, Node, Welcome};

static KEY: LazyLock<AdbKey> = LazyLock::new(|| AdbKey::from_seed([1; 32]).unwrap());
const SHORT: Patience = Patience {
    answer: Duration::from_millis(200),
    person: Duration::from_millis(400),
};

fn connect<P: Pipe>(pipe: P) -> Result<Phone<P>, Fault> {
    Phone::connect(pipe, &KEY, SHORT, Box::new(|| true))
}

fn list<P: Pipe>(phone: &mut Phone<P>) -> Result<Vec<FoundItem>, ListStop> {
    list_all(phone).map(|(found, _)| found)
}

/// Com as pastas que vieram sem nada à parte.
fn list_all<P: Pipe>(phone: &mut Phone<P>) -> Result<(Vec<FoundItem>, Vec<String>), ListStop> {
    let (mut found, mut bare) = (Vec::new(), Vec::new());
    phone.list(&mut |item| {
        if item.bare {
            assert_eq!(item.rejected, None);
            bare.push(item.path);
        } else {
            found.push(item);
        }
        Ok(())
    })?;
    Ok((found, bare))
}

fn plan(found: &FoundItem) -> PlanItem {
    PlanItem {
        plan_item_id: Id::random(),
        path: found.path.clone(),
        size_bytes: found.size_bytes,
        modified_at_ms: found.modified_at_ms,
        group_id: None,
        rejected: None,
    }
}

fn read<P: Pipe>(phone: &mut Phone<P>, item: &PlanItem) -> Result<Vec<u8>, ReadStop> {
    let mut content = Vec::new();
    phone.read(item, &mut |bytes| {
        content.extend(bytes);
        Ok(())
    })?;
    Ok(content)
}

fn query(path: &str) -> PlanItem {
    plan(&FoundItem {
        path: path.to_owned(),
        size_bytes: 0,
        modified_at_ms: None,
        rejected: None,
        bare: false,
    })
}

const ROOT: &str = "/storage/emulated/0";

#[test]
fn a_phone_is_listed_and_every_file_comes_out_whole() {
    let large: Vec<u8> = (0..700_001u32).map(|i| (i % 251) as u8).collect();
    for features in ["stat_v2,ls_v2", "cmd"] {
        let mut fake = FakePhone::default();
        features.clone_into(&mut fake.features);
        fake.add("DCIM/b.jpg", &large);
        fake.add("DCIM/a.jpg", b"");
        fake.add("Ação e reação/ç 'x' $(id).txt", b"texto");
        fake.nodes
            .insert(b"/storage/1234-ABCD".to_vec(), Node::Folder);
        let card = Node::File {
            content: b"cartao".to_vec(),
            modified: 5,
        };
        fake.nodes
            .insert(b"/storage/1234-ABCD/c.txt".to_vec(), card);
        let asked = fake.asked.clone();
        let mut phone = connect(fake).unwrap();
        assert_eq!(phone.info().model, "Modelo 1");
        assert_eq!(phone.info().android_version, "13");
        assert_eq!(phone.info().serial, "SERIE123");
        assert_eq!(phone.info().clock_ms, Some(1_700_000_000_000));
        assert_eq!(phone.info().other_users, Some(0));
        let found = list(&mut phone).unwrap();
        let paths: Vec<_> = found.iter().map(|item| item.path.as_str()).collect();
        let files = [
            "/storage/emulated/0/Ação e reação/ç 'x' $(id).txt",
            "/storage/emulated/0/DCIM/a.jpg",
            "/storage/emulated/0/DCIM/b.jpg",
            "/storage/1234-ABCD/c.txt",
        ];
        assert_eq!(paths[..2], ["content://sms", "content://call_log/calls"]);
        // «A» antes de «D».
        assert_eq!(paths[7..], files, "{features}");
        assert!(found.iter().all(|item| item.rejected.is_none()));
        assert_eq!(found[9].size_bytes, 700_001);
        assert_eq!(found[9].modified_at_ms, Some(1_600_000_000_000));
        let contents: [&[u8]; 4] = [b"texto", b"", &large, b"cartao"];
        for (item, content) in found[7..].iter().zip(contents) {
            assert_eq!(read(&mut phone, &plan(item)).unwrap(), content);
        }
        // O nome de um ficheiro nunca entra num comando.
        let asked = asked.lock().unwrap();
        for service in asked.iter().filter(|asked| asked.starts_with("exec:")) {
            assert!(
                [
                    "exec:getprop",
                    "exec:date +%s",
                    "exec:pm list users; echo forensight-end $?",
                ]
                .contains(&service.as_str())
            );
        }
    }
}

#[test]
fn what_cannot_be_read_is_listed_with_the_reason() {
    let mut fake = FakePhone::default();
    fake.add("vazia/x", b"");
    let mut put = |name: &[u8], node| {
        let path = [ROOT.as_bytes(), b"/", name].concat();
        fake.nodes.insert(path, node);
    };
    put(b"fechada", Node::Closed);
    put(b"link", Node::Link);
    put(b"mau\xff", Node::Link);
    put(b"pasta\xff", Node::Folder);
    put(b"vazia de todo", Node::Folder);
    // Não é um problema, mas diz-se qual é.
    put(b"vazia sem pontos", Node::Bare);
    let mut phone = connect(fake).unwrap();
    let (found, bare) = list_all(&mut phone).unwrap();
    assert_eq!(bare, [format!("{ROOT}/vazia sem pontos/")]);
    let refused: Vec<_> = found
        .iter()
        .filter_map(|item| Some((item.path.strip_prefix(ROOT)?, item.rejected?)))
        .collect();
    let expected = [
        ("/link", ReasonCode::SourceNotAFile),
        ("/mau\u{fffd}", ReasonCode::InvalidPath),
        ("/pasta\u{fffd}/", ReasonCode::InvalidPath),
        ("/fechada/", ReasonCode::PermissionDenied),
    ];
    assert_eq!(refused, expected);
    // E o telefone continua a responder, com as horas de agora e não as de quando se ligou.
    assert!(phone.answers());
    assert_eq!(phone.info().clock_ms, Some(1_700_000_010_000));
    assert_eq!(list(&mut phone).unwrap(), found);
}

#[test]
fn a_file_that_is_not_the_confirmed_one_is_refused() {
    let mut fake = FakePhone::default();
    fake.add("a", b"conteudo");
    let path = format!("{ROOT}/a");
    let item = PlanItem {
        size_bytes: 8,
        modified_at_ms: Some(1_600_000_000_000),
        ..query(&path)
    };
    let mut phone = connect(fake).unwrap();
    let reason = |phone: &mut Phone<FakePhone>, item: &PlanItem| match read(phone, item) {
        Err(ReadStop::Item(reason)) => reason,
        other => panic!("{other:?}"),
    };
    let changes = [
        PlanItem {
            size_bytes: 7,
            ..item.clone()
        },
        PlanItem {
            modified_at_ms: Some(0),
            ..item.clone()
        },
    ];
    for changed in changes {
        assert_eq!(reason(&mut phone, &changed), ReasonCode::SourceChanged);
    }
    for (path, expected) in [
        (format!("{ROOT}/nada"), ReasonCode::SourceNotFound),
        (ROOT.to_owned(), ReasonCode::SourceNotAFile),
        ("/data/local/tmp/x".to_owned(), ReasonCode::InvalidPath),
        (
            "content://settings/secure".to_owned(),
            ReasonCode::InvalidPath,
        ),
        ("shell://reboot".to_owned(), ReasonCode::InvalidPath),
        (
            format!("/storage/{}", "x".repeat(1100)),
            ReasonCode::InvalidPath,
        ),
    ] {
        let item = PlanItem {
            path,
            ..item.clone()
        };
        assert_eq!(reason(&mut phone, &item), expected, "{}", item.path);
    }
    assert_eq!(read(&mut phone, &item).unwrap(), b"conteudo");
}

#[test]
fn a_question_keeps_the_answer_as_it_came() {
    let mut fake = FakePhone::default();
    let rows = "Row: 0 _id=1, thread_id=1, address=+258840000000, date=1, date_sent=0, type=1, read=1, body=Olá\nlinha\n";
    fake.answer("content://sms", rows, 0);
    fake.answer("content://mms", "No result found.\n", 0);
    let asked = fake.asked.clone();
    let mut phone = connect(fake).unwrap();
    let sms = read(&mut phone, &query("content://sms")).unwrap();
    let columns = "_id:thread_id:address:date:date_sent:type:read:body";
    let expected = format!("forensight-content 1 content://sms {columns}\n{rows}0\n1\n");
    assert_eq!(String::from_utf8(sms).unwrap(), expected);
    let mms = String::from_utf8(read(&mut phone, &query("content://mms")).unwrap()).unwrap();
    assert!(mms.ends_with("\nNo result found.\n0\n1\n"));
    // Só com erros não há resposta: não é uma lista vazia.
    let refused = read(&mut phone, &query("content://call_log/calls"));
    assert_eq!(refused, Err(ReadStop::Item(ReasonCode::PermissionDenied)));
    let properties = read(&mut phone, &query("shell://getprop")).unwrap();
    assert!(properties.starts_with(b"[ro.build"));
    let packages = read(&mut phone, &query("shell://packages")).unwrap();
    assert!(packages.starts_with(b"package:"));
    // Tudo o que se correu no telefone, letra por letra.
    let question = |uri: &str, columns: &str| {
        format!(
            "exec:{{ content query --uri {uri} --projection {columns} 2>&1 1>&3 | wc -c; \
             content query --uri {uri} --projection _id 2>/dev/null | wc -l; }} 3>&1"
        )
    };
    let commands = [
        "exec:getprop".to_owned(),
        "exec:date +%s".to_owned(),
        "exec:pm list users; echo forensight-end $?".to_owned(),
        question("content://sms", columns),
        question(
            "content://mms",
            "_id:thread_id:date:msg_box:read:m_type:sub",
        ),
        question(
            "content://call_log/calls",
            "_id:number:date:duration:type:name",
        ),
        "exec:getprop; echo forensight-end $?".to_owned(),
        "exec:pm list packages -f -i --user 0; echo forensight-end $?".to_owned(),
    ];
    assert_eq!(*asked.lock().unwrap(), commands);
}

/// Só se lê o utilizador principal: quantos mais há conta-se, e na dúvida diz-se que não se sabe.
#[test]
fn other_users_of_the_phone_are_counted_or_unknown() {
    let count = |users: &str| {
        let mut fake = FakePhone::default();
        let users = ("pm list users;".to_owned(), users.as_bytes().to_vec());
        fake.answers.push(users);
        connect(fake).unwrap().info().other_users
    };
    let owner = "Users:\n\tUserInfo{0:Ana: a dona:4c13} running\n";
    assert_eq!(count(owner), Some(0));
    let more = "\tUserInfo{10:Trabalho:1030} running\n\tUserInfo{95::20001010}\n";
    assert_eq!(count(&format!("{owner}{more}")), Some(2));
    assert_eq!(count(&owner.replace('\n', "\r\n")), Some(0));
    for unknown in [
        "",
        "57\n0\n",
        "Users:\n",
        "Users:\n\tUserInfo{10:Trabalho:1030} running\n",
        "Users:\n\tUserInfo{0:Ana:4c13}\n\tUserInfo{x:?:0}\n",
        "Users:\n\tUserInfo{0:Ana:4c13}\nforensight-end 20\n",
        "java.lang.SecurityException: Shell\n",
        "Users:\n\tUserInfo{0:Ana:4c13}\n\tUser{10:Trabalho:1030}\n",
        "Users:\n\tUserInfo{0:Ana:4c13}\nError: could not list the rest\n",
        &"x".repeat(5 * 1024 * 1024),
    ] {
        assert_eq!(count(unknown), None, "{} bytes", unknown.len());
    }
    // Sem essa resposta, o resto do telefone sai na mesma.
    let users = Some("pm list users".to_owned());
    for (refuses, ignores) in [(users.clone(), None), (None, users)] {
        let mut fake = FakePhone::default();
        fake.add("a.txt", b"texto");
        (fake.refuses, fake.ignores) = (refuses, ignores);
        let mut phone = connect(fake).unwrap();
        assert_eq!(phone.info().other_users, None);
        let found = list(&mut phone).unwrap();
        assert_eq!(read(&mut phone, &plan(&found[7])).unwrap(), b"texto");
    }
}

/// Um telefone que se cala a meio da resposta sobre os utilizadores, depois de enviar estes bytes dela.
struct Cut {
    phone: FakePhone,
    left: Option<usize>,
    after: usize,
}

impl Pipe for Cut {
    fn read(&mut self, want: usize, wait: Duration) -> io::Result<Vec<u8>> {
        let want = self.left.map_or(want, |left| want.min(left));
        if want == 0 {
            std::thread::sleep(wait);
            return Ok(Vec::new());
        }
        let read = self.phone.read(want, wait)?;
        if let Some(left) = &mut self.left {
            *left -= read.len();
        }
        Ok(read)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.starts_with(b"exec:pm list users") {
            self.left = Some(self.after);
        }
        self.phone.write(bytes)
    }
}

/// Só se continua depois de um silêncio entre duas mensagens: com uma a meio, o resto dela passava por outra.
#[test]
fn a_message_cut_in_the_middle_ends_the_conversation() {
    // A primeira mensagem, de 24 bytes, aceita a pergunta; a segunda traz a resposta.
    for (after, ends) in [
        (0, false),
        (10, true),
        (24, false),
        (34, true),
        (48, true),
        (60, true),
    ] {
        let phone = FakePhone::default();
        let cut = Cut {
            phone,
            left: None,
            after,
        };
        let fault = connect(cut).err();
        assert_eq!(fault, ends.then_some(Fault::Lost), "{after} bytes");
    }
}

/// Uma resposta que não chegou ao fim não é uma resposta.
#[test]
fn a_cut_answer_is_not_kept_as_a_whole_one() {
    let mut fake = FakePhone::default();
    fake.answer("content://sms", "Row: 0 _id=1, body=x\n", 0);
    let (_, answer) = fake.answers.last_mut().unwrap();
    answer.truncate(answer.len() - 2);
    let failed = b"cmd: Can't find service: package\nforensight-end 20\n";
    let packages = ("pm list packages".to_owned(), failed.to_vec());
    fake.answers.push(packages);
    let mut phone = connect(fake).unwrap();
    let unreadable = Err(ReadStop::Item(ReasonCode::SourceUnreadable));
    for path in ["content://sms", "shell://packages"] {
        assert_eq!(read(&mut phone, &query(path)), unreadable, "{path}");
    }
}

/// Um armazenamento por montar, ou um cartão estragado, não é um telefone vazio.
#[test]
fn storage_that_does_not_open_is_said() {
    let mut fake = FakePhone::default();
    fake.nodes.remove(ROOT.as_bytes());
    let mut put = |name: &[u8], node| {
        fake.nodes.insert([b"/storage/", name].concat(), node);
    };
    put(b"1234-ABCD", Node::Link);
    put(b"mau\xff", Node::Folder);
    let found = list(&mut connect(fake).unwrap()).unwrap();
    let found: Vec<_> = found[7..]
        .iter()
        .map(|item| (&*item.path, item.rejected.unwrap()))
        .collect();
    let expected = [
        ("/storage/1234-ABCD/", ReasonCode::SourceNotAFile),
        ("/storage/mau\u{fffd}/", ReasonCode::InvalidPath),
        ("/storage/emulated/0/", ReasonCode::SourceNotFound),
    ];
    assert_eq!(found, expected);
}

/// Um armazenamento inteiro sem nada não passa por vazio, ao contrário de uma pasta dentro dele.
#[test]
fn storage_that_comes_with_nothing_is_said() {
    for features in ["stat_v2,ls_v2", "cmd"] {
        let mut fake = FakePhone::default();
        features.clone_into(&mut fake.features);
        fake.nodes.insert(ROOT.as_bytes().to_vec(), Node::Bare);
        for card in ["/storage/1234-ABCD", "/storage/5678-ABCD/vazia"] {
            fake.nodes.insert(card.as_bytes().to_vec(), Node::Bare);
        }
        let card = b"/storage/5678-ABCD".to_vec();
        fake.nodes.insert(card, Node::Folder);
        let (found, bare) = list_all(&mut connect(fake).unwrap()).unwrap();
        assert_eq!(bare, ["/storage/5678-ABCD/vazia/"]);
        let found: Vec<_> = found[7..]
            .iter()
            .map(|item| (&*item.path, item.rejected))
            .collect();
        let expected = [
            ("/storage/emulated/0/", Some(ReasonCode::SourceUnreadable)),
            ("/storage/1234-ABCD/", Some(ReasonCode::SourceUnreadable)),
        ];
        assert_eq!(found, expected, "{features}");
    }
    let mut fake = FakePhone::default();
    fake.nodes.insert(b"/storage".to_vec(), Node::Bare);
    let (found, bare) = list_all(&mut connect(fake).unwrap()).unwrap();
    let unseen = ("/storage/", Some(ReasonCode::SourceUnreadable));
    assert_eq!((&*found[7].path, found[7].rejected), unseen);
    assert_eq!((found.len(), bare.len()), (8, 0));
}

/// Bytes que nunca acabam não prendem ninguém.
#[test]
fn a_phone_that_never_stops_talking_is_left() {
    struct Dripping;
    impl Pipe for Dripping {
        fn read(&mut self, _: usize, _: Duration) -> io::Result<Vec<u8>> {
            std::thread::sleep(Duration::from_millis(10));
            Ok(vec![0])
        }
        fn write(&mut self, _: &[u8]) -> io::Result<()> {
            Ok(())
        }
    }
    let started = std::time::Instant::now();
    assert_eq!(connect(Dripping).err(), Some(Fault::Lost));
    assert!(started.elapsed() < Duration::from_secs(30));
}

#[test]
fn someone_has_to_accept_on_the_phone() {
    let with = |welcome| {
        let mut fake = FakePhone::default();
        fake.welcome = welcome;
        fake
    };
    assert!(connect(with(Welcome::Asks(3))).is_ok());
    let ignored = connect(with(Welcome::Ignored)).err();
    assert_eq!(ignored, Some(Fault::NotAuthorised));
    // Quem pediu deixou de esperar.
    let patience = Patience {
        person: Duration::from_secs(60),
        ..SHORT
    };
    let stopped = Phone::connect(with(Welcome::Ignored), &KEY, patience, Box::new(|| false));
    assert_eq!(stopped.err(), Some(Fault::Stopped));
}

#[test]
fn a_cable_that_comes_out_is_never_a_complete_file() {
    let content = vec![7; 300_000];
    let item = PlanItem {
        size_bytes: 300_000,
        modified_at_ms: Some(1_600_000_000_000),
        ..query(&format!("{ROOT}/a"))
    };
    let mut lost = 0;
    for after in (0..340_000).step_by(9_973) {
        let mut fake = FakePhone::default();
        fake.unplug_after = Some(after);
        fake.add("a", &content);
        let Ok(mut phone) = connect(fake) else {
            continue;
        };
        match read(&mut phone, &item) {
            Ok(read) => assert_eq!(read, content),
            Err(stop) => {
                assert_eq!(stop, ReadStop::Phone(Fault::Lost));
                lost += 1;
            }
        }
    }
    assert!(lost > 20);
}

#[test]
fn what_an_earlier_conversation_left_is_ignored() {
    let mut fake = FakePhone::default();
    fake.stale = vec![0xaa; 100_000];
    assert!(connect(fake).is_ok());
}

/// Um nome que sai da pasta, ou que finge ser um caminho, nunca chega a ser pedido.
#[test]
fn a_name_that_is_a_path_is_refused() {
    struct Slashes(FakePhone);
    impl Pipe for Slashes {
        fn read(&mut self, want: usize, wait: Duration) -> io::Result<Vec<u8>> {
            let bytes = self.0.read(want, wait)?;
            let slash = |byte| if byte == b'~' { b'/' } else { byte };
            Ok(bytes.into_iter().map(slash).collect())
        }
        fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.0.write(bytes)
        }
    }
    let mut fake = FakePhone::default();
    fake.without_sums = true;
    fake.add("..~..~fora", b"x");
    fake.add("a~b", b"x");
    fake.add("bom", b"x");
    let found = list(&mut connect(Slashes(fake)).unwrap()).unwrap();
    let files: Vec<_> = found
        .iter()
        .filter_map(|item| Some((item.path.strip_prefix(ROOT)?, item.rejected)))
        .collect();
    let refused = Some(ReasonCode::InvalidPath);
    let expected = [("/../../fora", refused), ("/a/b", refused), ("/bom", None)];
    assert_eq!(files, expected);
}

/// Baralha, corta, repete e troca bytes do que o telefone diz.
struct Hostile {
    phone: FakePhone,
    /// Um bloco que já passou, para o dar outra vez no lugar de outro.
    before: Vec<u8>,
    seed: u64,
    calm: u64,
}

impl Hostile {
    fn random(&mut self) -> u64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed
    }
}

impl Pipe for Hostile {
    fn read(&mut self, want: usize, _: Duration) -> io::Result<Vec<u8>> {
        let mut bytes = self.phone.read(want, Duration::ZERO)?;
        if !bytes.is_empty() && self.random().is_multiple_of(self.calm) {
            let at = self.random() as usize % bytes.len();
            match self.random() % 4 {
                0 => bytes[at] = self.random() as u8,
                1 => bytes.truncate(at),
                2 => std::mem::swap(&mut bytes, &mut self.before),
                _ => bytes.insert(at, self.random() as u8),
            }
        } else if self.random().is_multiple_of(4) {
            self.before.clone_from(&bytes);
        }
        Ok(bytes)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.phone.write(bytes)
    }
}

/// Nada que o telefone diga rebenta o programa, o prende ou lhe enche a memória.
/// `FUZZ_ADB=<casos>` faz mais.
#[test]
fn a_hostile_phone_never_breaks_the_reader() {
    let cases = std::env::var("FUZZ_ADB").map_or(300, |cases| cases.parse().unwrap());
    let patience = Patience {
        answer: Duration::from_millis(2),
        person: Duration::from_millis(2),
    };
    let run = |seed: u64| {
        let mut phone = FakePhone::default();
        phone.add("a/b", &[1; 100_000]);
        phone.answer("content://sms", "Row: 0 _id=1, body=x\n", 0);
        // Com as somas, um bloco estragado nem chega a ser lido.
        phone.without_sums = seed.is_multiple_of(2);
        let hostile = Hostile {
            phone,
            before: Vec::new(),
            seed: seed * 0x9e37_79b9,
            calm: 20 + seed % 200,
        };
        let Ok(mut phone) = Phone::connect(hostile, &KEY, patience, Box::new(|| true)) else {
            return (0, 0);
        };
        // Lê-se tudo, também depois de uma recusa: o ficheiro é o último da lista.
        let mut finished = false;
        for item in list(&mut phone).unwrap_or_default() {
            let bytes = read(&mut phone, &plan(&item));
            finished |= item.path.ends_with("a/b") && bytes.is_ok();
        }
        (1, u64::from(finished))
    };
    // Um caso passa quase todo o tempo à espera: repartem-se pelos núcleos.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() as u64);
    let (connected, finished) = std::thread::scope(|scope| {
        let workers: Vec<_> = (1..=threads)
            .map(|first| {
                scope.spawn(move || {
                    (first..=cases)
                        .step_by(threads as usize)
                        .map(run)
                        .fold((0, 0), |sum, of| (sum.0 + of.0, sum.1 + of.1))
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .fold((0, 0), |sum, of| (sum.0 + of.0, sum.1 + of.1))
    });
    assert!(connected > cases / 4, "{connected}");
    assert!(finished > cases / 20, "{finished}");
    println!("{cases} cases: {connected} connected, {finished} finished");
}
