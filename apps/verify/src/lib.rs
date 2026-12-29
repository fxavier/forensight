//! Confirma um pacote exportado, sem o produto, sem rede e sem confiar em nada do que ele diz.
//!
//! A assinatura do ponto de controlo cobre o último evento da custódia; esse evento tem o hash do
//! manifesto; e o manifesto tem o hash de tudo o resto. Por isso não há byte que se possa mudar.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

use std::{
    collections::HashMap,
    fmt,
    fs::{self, File},
    io::{self, BufReader, Read, Write},
    path::Path,
};

use domain_custody::{Chain, Checkpoint, GENESIS};
use domain_processing::files;
use package_format::{
    CHECKPOINT, CUSTODY, Identification, MANIFEST, MAX_TEXT, Manifest, Opener, PackagedFile,
    README, REPORT, ReadError, Report, ReportEvent, ReportMarkedFile, ZipReader, is_sealed,
    object_name,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

/// Um ponto de controlo tem poucas centenas de bytes.
const MAX_CHECKPOINT: usize = 64 * 1024;

/// O que se sabe além do pacote.
#[derive(Debug, Default)]
pub struct Options<'a> {
    /// O código de um pacote cifrado.
    pub code: Option<&'a str>,
    /// Um ponto de controlo que chegou por outra via.
    pub checkpoint: Option<&'a Checkpoint>,
    /// Pasta, já criada e vazia, para onde se escreve o conteúdo.
    pub extract_to: Option<&'a Path>,
}

/// Um pacote que confere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    pub case_number: String,
    pub reference: String,
    pub product_version: String,
    pub objects: usize,
    pub object_bytes: u64,
    /// Eventos da custódia.
    pub events: usize,
    /// Desses, os que não mostram o detalhe, por serem de importações que ficaram de fora.
    pub withheld: usize,
    /// Importações que ficaram de fora.
    pub excluded: usize,
    pub sealed: bool,
    /// O mesmo que a aplicação mostra a quem exporta. Cobre o relatório e os objetos.
    pub manifest_sha256: String,
    /// Chave que assinou. Só outra via pode dizer de quem é.
    pub public_key: String,
    /// Evento até onde a custódia é a do ponto de controlo que se deu, e se foi a mesma chave.
    pub checkpoint: Option<(i64, bool)>,
}

/// Porque um pacote não é aceite. O texto é para quem o recebeu.
#[derive(Debug)]
pub enum Refusal {
    Read(ReadError),
    /// Falta o código de um pacote cifrado.
    CodeNeeded,
    /// O código não abre o pacote, ou ele foi alterado.
    NotOpened,
    TooLarge(&'static str),
    /// O ficheiro não tem a forma que o produto lhe dá.
    Malformed(&'static str),
    Signature,
    /// As partes não são do mesmo caso.
    AnotherCase,
    /// A cadeia não confere neste evento.
    Custody(i64),
    /// O ponto de controlo não é o do fim da custódia.
    NotCovered,
    /// O manifesto não é o que a custódia registou.
    Manifest,
    /// O conteúdo não é o que o manifesto diz.
    Content(String),
    /// O relatório não tem a mesma custódia do pacote.
    ReportCustody,
    /// Um objeto não corresponde ao que a custódia e o relatório dizem dele.
    Object(String),
    /// A custódia não contém o ponto de controlo que se deu.
    Checkpoint,
    /// O ponto de controlo que se deu é posterior ao pacote: não há com que o comparar.
    LaterCheckpoint,
    /// Não se conseguiu escrever o que se extrai.
    Extract(io::Error),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(ReadError::Io(error)) => write!(f, "Não se conseguiu ler o pacote: {error}."),
            Self::Read(ReadError::Truncated) => {
                f.write_str("O pacote está incompleto: acaba antes do fim.")
            }
            Self::Read(ReadError::Malformed) => f.write_str(
                "O pacote não tem a forma que o ForenSight lhe dá: foi alterado, ou não é um pacote.",
            ),
            Self::Read(ReadError::Altered(name)) => {
                write!(f, "O ficheiro {name} foi alterado dentro do pacote.")
            }
            Self::Read(ReadError::Trailing) => {
                f.write_str("Foi acrescentada alguma coisa ao fim do pacote.")
            }
            Self::CodeNeeded => f.write_str("O pacote está cifrado: é preciso o código dele."),
            Self::NotOpened => f.write_str(
                "O código não é o deste pacote, ou o pacote foi alterado. Confirme primeiro o código.",
            ),
            Self::TooLarge(name) => {
                write!(f, "O ficheiro {name} é grande de mais para ser verdadeiro.")
            }
            Self::Malformed(name) => write!(
                f,
                "O ficheiro {name} não está como o ForenSight o escreve: foi alterado.",
            ),
            Self::Signature => f.write_str(
                "A assinatura do ponto de controlo não confere: ele ou a chave foram alterados.",
            ),
            Self::AnotherCase => f.write_str("As partes do pacote não são todas do mesmo caso."),
            Self::Custody(seq) => write!(
                f,
                "A cadeia de custódia não confere no evento {seq}: foi alterado, retirado ou acrescentado.",
            ),
            Self::NotCovered => f.write_str(
                "A cadeia de custódia não acaba onde a assinatura diz: faltam ou sobram eventos.",
            ),
            Self::Manifest => f.write_str(
                "O manifesto não é o que a cadeia de custódia registou: foi alterado ou trocado.",
            ),
            Self::Content(name) => {
                write!(f, "O ficheiro {name} não é o que o manifesto diz: foi alterado ou trocado.")
            }
            Self::ReportCustody => f.write_str(
                "O relatório não tem a mesma cadeia de custódia que o pacote.",
            ),
            Self::Object(name) => write!(
                f,
                "O ficheiro {name} não corresponde ao que a cadeia de custódia e o relatório dizem dele.",
            ),
            Self::Checkpoint => f.write_str(
                "A cadeia de custódia deste pacote não contém o ponto de controlo indicado: é de outro caso, ou a história do caso foi mudada.",
            ),
            Self::LaterCheckpoint => f.write_str(
                "O ponto de controlo indicado foi assinado depois deste pacote, por isso não se pode comparar com ele. Isto não diz nada contra o pacote. Use um guardado antes da exportação, ou corra o programa sem --checkpoint.",
            ),
            Self::Extract(error) => write!(f, "Não se conseguiu escrever o conteúdo: {error}."),
        }
    }
}

impl std::error::Error for Refusal {}

impl From<ReadError> for Refusal {
    fn from(error: ReadError) -> Self {
        match error {
            // Só quem decifra é que o diz.
            ReadError::Io(error) if error.kind() == io::ErrorKind::InvalidData => Self::NotOpened,
            error => Self::Read(error),
        }
    }
}

/// Confirma um pacote do princípio ao fim. Só é válido se devolver sem erro; até lá, o que já se
/// extraiu também não é de confiança.
///
/// # Errors
/// O primeiro motivo por que não é aceite.
pub fn verify(input: impl Read, options: &Options<'_>) -> Result<Verified, Refusal> {
    let mut input = BufReader::new(input);
    let mut start = Vec::new();
    (&mut input)
        .take(8)
        .read_to_end(&mut start)
        .map_err(ReadError::from)?;
    let sealed = is_sealed(&start);
    let whole = io::Cursor::new(start).chain(input);
    if sealed {
        let code = options.code.ok_or(Refusal::CodeNeeded)?;
        let opener = Opener::new(whole, code).map_err(ReadError::from)?;
        check(ZipReader::new(opener, true), options, true)
    } else {
        check(ZipReader::new(whole, false), options, false)
    }
}

fn check(
    mut zip: ZipReader<impl Read>,
    options: &Options<'_>,
    sealed: bool,
) -> Result<Verified, Refusal> {
    let folder = options.extract_to;
    let text = text(&mut zip, MANIFEST, MAX_TEXT, folder)?;
    let manifest_hash = hash(&text);
    let manifest: Manifest = parse(MANIFEST, &text)?;
    if manifest.to_json().ok().as_deref() != Some(&*text) {
        return Err(Refusal::Malformed(MANIFEST));
    }
    let [report_file, readme_file, objects @ ..] = manifest.files.as_slice() else {
        return Err(Refusal::Malformed(MANIFEST));
    };
    if (&*report_file.name, &*readme_file.name) != (REPORT, README) {
        return Err(Refusal::Malformed(MANIFEST));
    }

    let checkpoint = signed(&mut zip, &manifest, folder)?;
    let events = custody(&mut zip, &checkpoint, &manifest_hash, folder)?;

    let content = self::text(&mut zip, REPORT, MAX_TEXT, folder)?;
    if !matches(report_file, &hash(&content), content.len() as u64) {
        return Err(Refusal::Content(REPORT.to_owned()));
    }
    let report = Report::from_json(&content).map_err(|_| Refusal::Malformed(REPORT))?;
    drop(content);
    if report.case.id != manifest.case_id {
        return Err(Refusal::AnotherCase);
    }
    let before = events.split_last().map(|(_, before)| before);
    if report.custody.broken.is_some() || before != Some(&*report.custody.events) {
        return Err(Refusal::ReportCustody);
    }
    let withheld = events.iter().filter(|event| event.withheld).count();
    // Só se esconde o detalhe do que se diz que ficou de fora.
    if withheld > 0 && report.excluded.is_empty() {
        return Err(Refusal::Malformed(CUSTODY));
    }
    let known = objects_in(&report, &events)?;
    if !marks_agree(&report) || !lists_agree(&report, &events) {
        return Err(Refusal::Malformed(REPORT));
    }
    let matched = match options.checkpoint {
        Some(given) => Some((given.seq, compare(given, &checkpoint, &events)?)),
        None => None,
    };
    let total = events.len();
    drop(events);

    file(&mut zip, readme_file, folder)?;
    let mut object_bytes: u64 = 0;
    // Os mesmos, pela mesma ordem: um que falte também é uma diferença.
    if objects != known {
        let differs = objects.iter().zip(&known).find(|(own, said)| own != said);
        let next = || {
            known
                .get(objects.len())
                .or_else(|| objects.get(known.len()))
        };
        let file = differs.map(|(own, _)| own).or_else(next);
        let name = file.map(|file| file.name.clone());
        return Err(Refusal::Object(name.unwrap_or_default()));
    }
    for object in objects {
        file(&mut zip, object, folder)?;
        object_bytes = object_bytes.saturating_add(object.size_bytes);
    }
    zip.finish()?;
    Ok(Verified {
        case_number: report.case.number,
        reference: report.case.reference,
        product_version: report.software.version,
        objects: objects.len(),
        object_bytes,
        events: total,
        withheld,
        excluded: report.excluded.len(),
        sealed,
        manifest_sha256: manifest_hash,
        public_key: checkpoint.public_key,
        checkpoint: matched,
    })
}

/// O ponto de controlo, já com a assinatura confirmada.
fn signed(
    zip: &mut ZipReader<impl Read>,
    manifest: &Manifest,
    folder: Option<&Path>,
) -> Result<Checkpoint, Refusal> {
    let text = text(zip, CHECKPOINT, MAX_CHECKPOINT, folder)?;
    let checkpoint: Checkpoint = parse(CHECKPOINT, &text)?;
    if checkpoint.to_file().ok().as_deref() != Some(&*text) {
        return Err(Refusal::Malformed(CHECKPOINT));
    }
    if !checkpoint.is_authentic() {
        return Err(Refusal::Signature);
    }
    if checkpoint.case_id != manifest.case_id {
        return Err(Refusal::AnotherCase);
    }
    Ok(checkpoint)
}

/// A custódia, confirmada do primeiro evento até ao que o ponto de controlo assina, que tem o hash
/// do manifesto.
fn custody(
    zip: &mut ZipReader<impl Read>,
    checkpoint: &Checkpoint,
    manifest_hash: &str,
    folder: Option<&Path>,
) -> Result<Vec<ReportEvent>, Refusal> {
    let text = text(zip, CUSTODY, MAX_TEXT, folder)?;
    let chain = Chain::custody(&checkpoint.case_id);
    let mut events: Vec<ReportEvent> = Vec::new();
    let lines = text.strip_suffix('\n');
    for line in lines.ok_or(Refusal::Malformed(CUSTODY))?.split('\n') {
        let event: ReportEvent = parse(CUSTODY, line)?;
        if serde_json::to_string(&event).ok().as_deref() != Some(line) {
            return Err(Refusal::Malformed(CUSTODY));
        }
        let (last_seq, last_hash) = events
            .last()
            .map_or((0, GENESIS), |last| (last.seq, last.event_hash.as_str()));
        // Sem o detalhe, no lugar dele só pode estar o seu hash.
        if event.withheld && !event.payload.get("detail").is_none_or(is_hash) {
            return Err(Refusal::Malformed(CUSTODY));
        }
        let hash = if event.withheld {
            chain.hash_withheld(event.seq, &event.payload, &event.prev_hash)
        } else {
            chain.hash(event.seq, &event.payload, &event.prev_hash)
        };
        let intact = hash.as_ref() == Ok(&event.event_hash);
        if event.seq != last_seq + 1 || event.prev_hash != last_hash || !intact {
            return Err(Refusal::Custody(last_seq + 1));
        }
        events.push(event);
    }
    let last = events
        .last()
        .filter(|last| last.seq == checkpoint.seq && last.event_hash == checkpoint.event_hash)
        .ok_or(Refusal::NotCovered)?;
    let recorded = last.payload.pointer("/detail/manifestSha256");
    if last.withheld || recorded.and_then(Value::as_str) != Some(manifest_hash) {
        return Err(Refusal::Manifest);
    }
    Ok(events)
}

/// Os ficheiros que o pacote tem de ter: os objetos selados do relatório, com o hash e o tamanho com
/// que a custódia diz que foram selados.
fn objects_in(report: &Report, events: &[ReportEvent]) -> Result<Vec<PackagedFile>, Refusal> {
    let sealed: HashMap<&str, (&str, u64)> = events
        .iter()
        .filter(|event| !event.withheld)
        .filter(|event| event.payload.get("action") == Some(&Value::from("EVIDENCE_SEALED")))
        .filter_map(|event| {
            let detail = event.payload.get("detail")?;
            let text = |name: &str| detail.get(name).and_then(Value::as_str);
            let size = detail.get("sizeBytes").and_then(Value::as_u64)?;
            Some((text("objectId")?, (text("sha256")?, size)))
        })
        .collect();
    let items = report.imports.iter().flat_map(|import| &import.items);
    items
        .filter_map(|item| item.object.as_ref())
        .filter(|object| object.state == "SEALED")
        .map(|object| {
            let (sha256, size_bytes) = object.sha256.as_deref().zip(object.size_bytes)?;
            let same = sealed.get(object.object_id.as_str()) == Some(&(sha256, size_bytes));
            same.then_some(PackagedFile {
                name: object_name(&object.object_id)?,
                sha256: sha256.to_owned(),
                size_bytes,
            })
        })
        .collect::<Option<_>>()
        .ok_or(Refusal::Malformed(REPORT))
}

/// Se cada ficheiro marcado é, uma só vez, um dos que o relatório diz que foram selados, com o mesmo hash. O que ficou
/// de fora não se pode marcar aqui.
fn marks_agree(report: &Report) -> bool {
    let Some(marked) = report.marked_files.as_deref().filter(|all| !all.is_empty()) else {
        return true;
    };
    let items = report.imports.iter().flat_map(|import| {
        let session_id = import.session_id.as_str();
        import.items.iter().map(move |item| (session_id, item))
    });
    let mut sealed: HashMap<_, _> = items
        .filter_map(|(session_id, item)| {
            let object = item.object.as_ref().filter(|one| one.state == "SEALED")?;
            let content = (object.sha256.as_deref()?, object.size_bytes?);
            Some((&*object.object_id, (session_id, &*item.path, content)))
        })
        .collect();
    marked.iter().all(|file| {
        if !identity_agrees(file) {
            return false;
        }
        let content = (&*file.sha256, file.size_bytes);
        sealed.remove(&*file.object_id) == Some((&file.session_id, &file.path, content))
    })
}

/// Se as listas de hashes do relatório são as que a custódia diz que estavam em uso, com o mesmo nome, origem, hash e
/// contagens, e se cada ficheiro marcado só diz estar em listas dessas, uma vez em cada. Os hashes delas não vêm no
/// pacote: que o ficheiro está na lista, só quem a tiver o pode confirmar.
fn lists_agree(report: &Report, events: &[ReportEvent]) -> bool {
    // Só a versão 1.3 as tem, e cada versão só com o que é seu já se confirmou.
    let Some(lists) = report.hash_lists.as_deref() else {
        return true;
    };
    let mut known: Vec<(Value, bool)> = Vec::new();
    // Um pacote hostil pode ter muitas listas e muitos eventos: cada uma procura-se pelo identificador.
    let mut places: HashMap<&str, usize> = HashMap::new();
    for event in events.iter().filter(|event| !event.withheld) {
        let text = |name: &str| event.payload.get(name).and_then(Value::as_str);
        let detail = event.payload.get("detail").unwrap_or(&Value::Null);
        let id = detail.get("listId").and_then(Value::as_str);
        let used = match text("action") {
            Some("HASH_LIST_ADDED") => {
                let (Some(mut list), Some(id)) = (detail.as_object().cloned(), id) else {
                    return false;
                };
                // Nenhuma entra duas vezes.
                if places.insert(id, known.len()).is_some() {
                    return false;
                }
                list.insert("addedAt".to_owned(), text("occurredAt").into());
                list.insert("addedBy".to_owned(), text("actorName").into());
                known.push((Value::Object(list), true));
                continue;
            }
            Some("HASH_LIST_RETIRED") => false,
            Some("HASH_LIST_RESTORED") => true,
            _ => continue,
        };
        let place = id.and_then(|id| places.get(id));
        if let Some((_, was)) = place.and_then(|place| known.get_mut(*place)) {
            *was = used;
        }
    }
    let said = lists.iter().map(|list| {
        json!({
            "addedAt": list.added_at, "addedBy": list.added_by, "hashes": list.hashes,
            "invalidLines": list.invalid_lines, "listId": list.id, "listName": list.name,
            "listVersion": list.version, "origin": list.origin, "repeated": list.repeated,
            "sha256": list.sha256, "sizeBytes": list.size_bytes,
        })
    });
    let used = known.iter().filter(|(_, used)| *used);
    if !said.eq(used.map(|(list, _)| list.clone())) {
        return false;
    }
    let ids = lists.iter().map(|list| &*list.id);
    let order: HashMap<&str, usize> = ids.zip(0..).collect();
    let mut files = report.marked_files.iter().flatten();
    files.all(|file| {
        let own = file.hash_comparison.iter().flat_map(|one| &one.lists);
        let own: Option<Vec<_>> = own.map(|id| order.get(&**id)).collect();
        // Pela mesma ordem, e por isso sem repetir nenhuma.
        own.is_some_and(|own| own.is_sorted_by(|one, next| one < next))
    })
}

/// Se o que se diz do conteúdo de um ficheiro marcado é o que o formato permite: tudo ou nada, conforme se leu, só
/// com palavras conhecidas, e nenhuma cifra afirmada sem prova.
fn identity_agrees(file: &ReportMarkedFile) -> bool {
    let known = (&file.format, &file.name_match, &file.encryption);
    let proof = file.proof.as_deref();
    if file.identification != Identification::Read {
        return known == (&None, &None, &None) && file.partial.is_none() && proof.is_none();
    }
    let (Some(format), Some(name), Some(encryption)) = known else {
        return false;
    };
    let encryption = match &**encryption {
        "ENCRYPTED" => proof.is_some_and(|proof| files::PROOFS.contains(&proof)),
        "POSSIBLE" => proof.is_none() && format == files::UNKNOWN,
        "NOT_SEEN" => proof.is_none(),
        _ => false,
    };
    encryption
        && files::known(format).is_some()
        && matches!(&**name, "MATCH" | "MISMATCH" | "NO_EXTENSION" | "UNKNOWN")
        && file.partial.is_some()
}

/// Se a custódia contém o ponto de controlo dado, e se foi assinado com a mesma chave.
fn compare(given: &Checkpoint, own: &Checkpoint, events: &[ReportEvent]) -> Result<bool, Refusal> {
    let contained = events
        .iter()
        .any(|event| event.seq == given.seq && event.event_hash == given.event_hash);
    if !given.is_authentic() || given.case_id != own.case_id {
        Err(Refusal::Checkpoint)
    } else if given.seq > own.seq {
        Err(Refusal::LaterCheckpoint)
    } else if contained {
        Ok(given.public_key == own.public_key)
    } else {
        Err(Refusal::Checkpoint)
    }
}

fn parse<'a, T: Deserialize<'a>>(name: &'static str, text: &'a str) -> Result<T, Refusal> {
    serde_json::from_str(text).map_err(|_| Refusal::Malformed(name))
}

fn is_hash(value: &Value) -> bool {
    let digest = value.as_str().and_then(|text| text.strip_prefix("sha256:"));
    digest.is_some_and(|digest| {
        digest.len() == 64
            && digest
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hash(text: &str) -> String {
    hex(&Sha256::digest(text))
}

fn matches(file: &PackagedFile, sha256: &str, size: u64) -> bool {
    file.sha256 == sha256 && file.size_bytes == size
}

/// Cria o ficheiro onde se extrai. Os nomes são constantes ou identificadores já conferidos.
fn target(folder: Option<&Path>, name: &str) -> Result<Option<File>, Refusal> {
    let Some(folder) = folder else {
        return Ok(None);
    };
    let path = folder.join(name);
    path.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| File::create_new(path))
        .map(Some)
        .map_err(Refusal::Extract)
}

/// Lê um ficheiro de texto para a memória.
fn text(
    zip: &mut ZipReader<impl Read>,
    name: &'static str,
    limit: usize,
    folder: Option<&Path>,
) -> Result<String, Refusal> {
    let mut content = Vec::new();
    zip.read(name, |piece| {
        if content.len().saturating_add(piece.len()) > limit {
            return Err(Refusal::TooLarge(name));
        }
        content.extend_from_slice(piece);
        Ok(())
    })?;
    if let Some(mut file) = target(folder, name)? {
        file.write_all(&content).map_err(Refusal::Extract)?;
    }
    String::from_utf8(content).map_err(|_| Refusal::Malformed(name))
}

/// Confirma um ficheiro sem o ter todo em memória.
fn file(
    zip: &mut ZipReader<impl Read>,
    expected: &PackagedFile,
    folder: Option<&Path>,
) -> Result<(), Refusal> {
    let mut output = target(folder, &expected.name)?;
    let mut hash = Sha256::new();
    let size = zip.read(&expected.name, |piece| {
        hash.update(piece);
        if let Some(output) = &mut output {
            output.write_all(piece).map_err(Refusal::Extract)?;
        }
        Ok::<(), Refusal>(())
    })?;
    if matches(expected, &hex(&hash.finalize()), size) {
        Ok(())
    } else {
        Err(Refusal::Content(expected.name.clone()))
    }
}
