//! O que se escreve no PDF, e por que ordem.

use std::collections::HashMap;

use package_format::{
    ExcludedImport, Exclusion, HashComparison, HashObstacle, Identification, Report,
    ReportAnalysis, ReportFile, ReportHashList, ReportImport, ReportMark, ReportMarkedFile,
    ReportNote, ReportObject, ReportRecord,
};
use serde_json::Value;
use time::{OffsetDateTime, macros::format_description};

use crate::{
    labels::{self, label},
    layout::{Color, Layout, Style},
};

/// Ficheiros por importar, ou incidentes, que se escrevem de cada importação.
const LISTED: usize = 50;

pub fn write(page: &mut Layout, report: &Report, file: &str, sha256: &str) {
    page.footer(format!(
        "{}  ·  {file}  ·  SHA-256 {sha256}",
        report.case.number
    ));
    let case = &report.case;
    page.text(
        Style::Title,
        Color::Black,
        &format!("Relatório do caso {}", case.number),
    );
    page.space(4.0);
    field(page, "Título:", &case.title);
    field(page, "Referência:", &case.reference);
    if let Some(process) = &case.process_number {
        field(page, "Processo:", process);
    }
    field(page, "Classificação:", &case.classification);
    field(page, "Estado:", label(labels::CASE, &case.status));
    field(page, "Criado em:", &instant(&case.created_at));
    let software = format!("{} {}", report.software.product, report.software.version);
    field(page, "Programa:", &software);
    page.space(6.0);
    page.text(
        Style::Body,
        Color::Black,
        &format!(
            "Este PDF foi feito a partir do ficheiro {file}, e é para ler e imprimir. A referência é esse ficheiro: tem a lista de todos os ficheiros importados e toda a cadeia de custódia, que aqui só se resumem. Para confirmar que é o mesmo, compare o SHA-256 dele com este:"
        ),
    );
    page.text(Style::Strong, Color::Black, sha256);
    page.space(4.0);
    page.text(
        Style::Small,
        Color::Grey,
        "As datas estão em UTC. Um código como [U+202E] está no lugar de um carácter que não se vê, ou que este PDF não sabe desenhar: o texto original está no ficheiro de referência. Uma linha mais para dentro continua o texto da linha de cima. Os nomes entre aspas são os dos campos desse ficheiro.",
    );

    let objects = objects(report);
    let analyses: HashMap<_, _> = report
        .analyses
        .iter()
        .enumerate()
        .map(|(index, one)| (&*one.id, (index + 1, one)))
        .collect();
    let (live, lost): (Vec<_>, Vec<_>) = report.records.iter().partition(|record| record.live);

    heading(page, "1. Registos marcados que estão nas bases");
    if live.is_empty() {
        nothing(page, "Nenhum.");
    }
    for (index, one) in live.iter().enumerate() {
        record(page, &format!("1.{}", index + 1), one, &analyses, &objects);
    }

    heading(page, "2. Registos marcados que foram recuperados");
    if lost.is_empty() {
        nothing(page, "Nenhum.");
    } else {
        page.text(
            Style::Body,
            Color::Red,
            "Estes registos já não estavam na base: foram encontrados em espaço que ela já não usa, ou em versões antigas dela. Podem ter erros ou partes trocadas, e podem ser cópias antigas de um registo que ainda existe. Confirme cada um antes de tirar conclusões.",
        );
        page.space(4.0);
    }
    for (index, one) in lost.iter().enumerate() {
        record(page, &format!("2.{}", index + 1), one, &analyses, &objects);
    }

    heading(page, "3. Ficheiros marcados");
    let marked = report.marked_files.as_deref().unwrap_or_default();
    if marked.is_empty() {
        nothing(page, "Nenhum.");
    }
    let lists = report.hash_lists.as_deref().unwrap_or_default();
    for (index, one) in marked.iter().enumerate() {
        let mut imports = report.imports.iter().enumerate();
        let import = imports.find(|(_, import)| import.session_id == one.session_id);
        let import = import.map(|(index, import)| (index + 1, import));
        marked_file(page, index + 1, one, import, &objects, lists);
    }
    hash_lists(page, lists);

    heading(page, "4. Bases de onde vieram os registos");
    if report.analyses.is_empty() {
        nothing(page, "Nenhuma.");
    }
    for (index, one) in report.analyses.iter().enumerate() {
        analysis(page, index + 1, one, &objects);
    }

    heading(page, "5. Importações incluídas");
    if report.imports.is_empty() {
        nothing(page, "Nenhuma.");
    }
    for (index, one) in report.imports.iter().enumerate() {
        import(page, index + 1, one, device(report, &one.session_id));
    }

    heading(page, "6. Importações que ficaram de fora");
    if report.excluded.is_empty() {
        nothing(page, "Nenhuma.");
    }
    for (index, one) in report.excluded.iter().enumerate() {
        excluded(page, index + 1, one);
    }

    integrity(page, report);

    heading(page, "8. O que este relatório não prova");
    for one in &report.limitations {
        page.keep(30.0);
        page.text(Style::Body, Color::Black, &format!("•  {}", one.text));
        page.space(3.0);
    }
}

fn excluded(page: &mut Layout, number: usize, one: &ExcludedImport) {
    page.keep(75.0);
    let title = format!("6.{number}  Importação de {}", instant(&one.created_at));
    page.text(Style::Strong, Color::Black, &title);
    page.enter(None);
    field(page, "Origem:", &one.source_description);
    field(page, "Ficheiros:", &one.total.to_string());
    let why = match one.reason {
        Exclusion::Voided => "foi anulada.",
        Exclusion::NotSelected => "não foi escolhida por quem exportou.",
        Exclusion::Running => "ainda estava a decorrer.",
    };
    field(page, "Ficou de fora porque", why);
    if let Some(void) = &one.voided {
        let by = format!("{}, em {}", void.by, instant(&void.at));
        field(page, "Anulada por:", &by);
        page.written(Style::Body, Color::Black, "Motivo:", &void.reason);
    }
    page.leave();
    page.space(6.0);
}

fn heading(page: &mut Layout, text: &str) {
    page.space(14.0);
    page.keep(70.0);
    page.text(Style::Heading, Color::Black, text);
    page.space(3.0);
}

fn nothing(page: &mut Layout, text: &str) {
    page.text(Style::Body, Color::Grey, text);
}

fn field(page: &mut Layout, name: &str, value: &str) {
    page.labelled(Style::Body, Color::Black, name, value);
}

fn small(page: &mut Layout, name: &str, value: &str) {
    page.labelled(Style::Small, Color::Grey, name, value);
}

type Objects<'a> = HashMap<&'a str, (&'a str, &'a ReportObject)>;

/// O caminho e o objeto de cada ficheiro selado.
fn objects(report: &Report) -> Objects<'_> {
    let items = report.imports.iter().flat_map(|import| &import.items);
    items
        .filter_map(|item| {
            let object = item.object.as_ref()?;
            Some((&*object.object_id, (&*item.path, object)))
        })
        .collect()
}

fn record(
    page: &mut Layout,
    number: &str,
    one: &ReportRecord,
    analyses: &HashMap<&str, (usize, &ReportAnalysis)>,
    objects: &Objects<'_>,
) {
    page.keep(75.0);
    let color = if one.live { Color::Grey } else { Color::Red };
    page.enter(Some(color));
    let when = match (one.time_ms.and_then(utc), &one.time_raw) {
        (Some(when), _) => format!(", {when}"),
        (None, Some(_)) => ", data impossível".to_owned(),
        (None, None) if !has_time(one) => String::new(),
        (None, None) if one.truncated => ", não se sabe a data".to_owned(),
        (None, None) => ", sem data".to_owned(),
    };
    let title = format!("{number}  {}{when}", what(one));
    page.text(Style::Strong, Color::Black, &title);
    if !one.live {
        page.text(Style::Strong, Color::Red, &recovered(one));
    }
    if one.recently_deleted {
        page.text(
            Style::Strong,
            Color::Red,
            "Apagada no telefone, que ainda a guardava.",
        );
    }
    people(page, one);
    if let Some(subject) = &one.subject {
        field(page, "Assunto:", subject);
    }
    if one.kind == "CALL" {
        let duration = one.duration_seconds.map_or_else(
            || "não se sabe".to_owned(),
            |all| format!("{:02}:{:02}:{:02}", all / 3600, all / 60 % 60, all % 60),
        );
        field(page, "Duração:", &duration);
        match one.video {
            Some(true) => field(page, "Com vídeo:", "sim"),
            // Só o WhatsApp o diz: numa chamada normal, a pergunta não faz sentido.
            None if one.service.as_deref() == Some("WhatsApp") => {
                field(page, "Com vídeo:", "não se sabe");
            }
            _ => {}
        }
        let of_calls =
            |note: &&ReportNote| matches!(&*note.code, "CALL_SETS" | "GROUP_CALL_PEOPLE");
        if let Some((number, analysis)) = analyses.get(&*one.analysis_id)
            && analysis.notes.iter().any(|note| of_calls(&note))
        {
            let what =
                format!("Veja em 4.{number} o aviso sobre as pessoas das chamadas desta base.");
            page.text(Style::Small, Color::Red, &what);
        }
    }
    if let Some(text) = &one.text {
        // O iPhone marca com este carácter o sítio de cada anexo.
        let text = text.replace('\u{fffc}', "[anexo]");
        page.written(Style::Body, Color::Black, "Texto:", &text);
    } else if one.text_unreadable {
        let what = if one.truncated {
            "Pode ter um texto, que estava na parte que falta ou que não se conseguiu ler."
        } else {
            "Tem um texto que não se conseguiu ler."
        };
        page.text(Style::Body, Color::Red, what);
    } else if one.kind == "MESSAGE"
        && one.files.is_empty()
        && one.subject.is_none()
        && one.text_note.is_none()
    {
        page.text(Style::Body, Color::Grey, "(sem texto)");
    }
    let note = match one.text_note.as_deref() {
        Some("RECOVERED") => "O texto veio de uma linha apagada, e pode não ser desta mensagem.",
        Some("PARTIAL") => "Pode faltar uma parte desta mensagem: texto ou ficheiros.",
        Some("UNKNOWN") => {
            "Não se encontrou o conteúdo desta mensagem: não se sabe se tinha texto ou ficheiros."
        }
        Some(other) => other,
        None => "",
    };
    if !note.is_empty() {
        page.text(Style::Body, Color::Red, note);
    }
    for file in &one.files {
        attached(page, file, objects);
    }
    mark(page, &one.mark);
    origin(page, one, analyses);
    page.leave();
    page.space(8.0);
}

fn mark(page: &mut Layout, mark: &ReportMark) {
    let by = format!("{}, em {}", mark.by, instant(&mark.at));
    field(page, "Marcado por:", &by);
    if let Some(note) = &mark.note {
        page.written(Style::Body, Color::Black, "Nota de quem marcou:", note);
    }
}

/// Só se diz o que está no relatório: o conteúdo do ficheiro nunca aparece, nem se conclui nada dele.
fn marked_file(
    page: &mut Layout,
    number: usize,
    one: &ReportMarkedFile,
    import: Option<(usize, &ReportImport)>,
    objects: &Objects<'_>,
    lists: &[ReportHashList],
) {
    page.keep(75.0);
    page.enter(Some(Color::Grey));
    let title = format!("3.{number}  Ficheiro");
    page.text(Style::Strong, Color::Black, &title);
    if let Some(original) = &one.original_path {
        field(page, "Nome no telefone:", original);
    }
    field(page, "Ficheiro importado:", &one.path);
    if let Some((number, import)) = import {
        let from = format!("importação 5.{number}, {}", import.source_description);
        field(page, "Origem:", &from);
    }
    field(page, "SHA-256:", &one.sha256);
    field(page, "Tamanho:", &format!("{} bytes", one.size_bytes));
    let format = one.format.as_deref();
    let shown = match one.identification {
        Identification::Unreadable => "não foi possível ler o ficheiro",
        Identification::Pending => "por identificar",
        Identification::Read => format.map_or("", |format| label(labels::FORMATS, format)),
    };
    field(page, "Formato reconhecido nos bytes:", shown);
    if let Some(found) = &one.name_match {
        field(page, "Extensão do nome:", label(labels::NAMES, found));
    }
    // Um ficheiro vazio não tem nada para cifrar.
    if let Some(found) = one.encryption.as_ref().filter(|_| format != Some("EMPTY")) {
        field(page, "Cifra:", label(labels::ENCRYPTION, found));
    }
    if let Some(proof) = &one.proof {
        small(page, "Onde se viu a cifra:", label(labels::PROOFS, proof));
    }
    if one.partial == Some(true) {
        let what = "Reconheceu-se o formato, mas ao ficheiro falta uma parte, ou não se leu tudo o que podia dizer mais.";
        page.text(Style::Small, Color::Grey, what);
    }
    if let Some(found) = one.hash_comparison.as_ref().filter(|_| !lists.is_empty()) {
        compared(page, found, lists);
    }
    let object = objects.get(&*one.object_id);
    if object.is_some_and(|(_, object)| !object.incidents.is_empty()) {
        let what = "Atenção: este ficheiro falhou uma verificação da evidência. Os incidentes estão na importação dele.";
        page.text(Style::Body, Color::Red, what);
    }
    mark(page, &one.mark);
    page.leave();
    page.space(8.0);
}

fn list_name(list: &ReportHashList) -> String {
    match &list.version {
        Some(version) => format!("{} ({version})", list.name),
        None => list.name.clone(),
    }
}

/// Em que listas está, e nunca o que isso quer dizer do ficheiro.
fn compared(page: &mut Layout, found: &HashComparison, lists: &[ReportHashList]) {
    for list in lists.iter().filter(|list| found.lists.contains(&list.id)) {
        field(page, "Está na lista de hashes:", &list_name(list));
    }
    let what = match found.incomparable {
        Some(HashObstacle::EncryptedBackup) => {
            "O hash é o do ficheiro cifrado, de um backup cifrado de iPhone: não se pode comparar com as listas de hashes."
        }
        Some(HashObstacle::UnopenedBackup) => {
            "É de um backup de iPhone por abrir, e não se sabe se está cifrado. Se estiver, não se pode comparar com as listas de hashes."
        }
        None if found.lists.is_empty() => {
            "Não está em nenhuma das listas de hashes em uso no caso. Isso não diz nada sobre o ficheiro."
        }
        None => return,
    };
    page.text(Style::Small, Color::Grey, what);
}

/// As listas com que se compararam os ficheiros marcados.
fn hash_lists(page: &mut Layout, lists: &[ReportHashList]) {
    if lists.is_empty() {
        return;
    }
    page.keep(75.0);
    page.text(
        Style::Strong,
        Color::Black,
        "Listas de hashes em uso no caso",
    );
    let what = "Estar numa lista não diz o que um ficheiro é, e não estar em nenhuma não diz nada sobre ele. O nome e a origem são os que escreveu quem trouxe a lista.";
    page.text(Style::Body, Color::Black, what);
    page.space(4.0);
    for list in lists {
        page.keep(60.0);
        page.enter(None);
        field(page, "Nome:", &list_name(list));
        field(page, "Origem:", &list.origin);
        let by = format!("{}, em {}", list.added_by, instant(&list.added_at));
        field(page, "Trazida por:", &by);
        let mut counts = format!("{} hashes SHA-256", list.hashes);
        for (count, what) in [
            (list.repeated, "linhas repetidas"),
            (
                list.invalid_lines,
                "linhas que não eram um SHA-256, e não contam",
            ),
        ] {
            if count > 0 {
                counts += &format!("; {what}: {count}");
            }
        }
        field(page, "Tem:", &counts);
        small(page, "SHA-256 do ficheiro da lista:", &list.sha256);
        page.leave();
        page.space(6.0);
    }
}

const fn has_time(one: &ReportRecord) -> bool {
    matches!(one.kind.as_bytes(), b"MESSAGE" | b"CALL")
}

fn what(one: &ReportRecord) -> String {
    let state = one
        .state
        .as_deref()
        .map(|state| label(labels::STATES, state));
    let known = match (&*one.kind, one.direction.as_deref()) {
        ("MESSAGE", Some("INCOMING")) => "Mensagem recebida",
        // Com um estado, não se sabe se chegou a sair.
        ("MESSAGE", Some("OUTGOING")) if state.is_some() => "Mensagem de saída",
        ("MESSAGE", Some("OUTGOING")) => "Mensagem enviada",
        ("MESSAGE", _) => "Mensagem, sem se saber o sentido",
        ("CALL", Some("INCOMING")) => "Chamada recebida",
        ("CALL", Some("OUTGOING")) => "Chamada feita",
        ("CALL", _) => "Chamada, sem se saber o sentido",
        ("MEMBER", _) => "Pessoa de um grupo",
        ("CONTACT", _) => "Contacto",
        (other, _) => other,
    };
    state.map_or_else(|| known.to_owned(), |state| format!("{known} ({state})"))
}

fn recovered(one: &ReportRecord) -> String {
    let found = match (&*one.origin, &one.place.version) {
        ("SUPERSEDED", _) => "RECUPERADO: versão antiga".to_owned(),
        (_, Some(version)) => format!("RECUPERADO {}", label(labels::VERSIONS, version)),
        _ => "RECUPERADO de espaço que a base já não usa".to_owned(),
    };
    let now = match one.still_live {
        Some(true) => {
            "ainda há na base uma linha com este número de linha, e esta pode ser uma cópia dela"
        }
        Some(false) => "não se encontrou na base uma linha com este número de linha",
        None => "não se sabe se ainda está na base",
    };
    format!("{found}; {now}.")
}

/// O WhatsApp junta ao número um fim igual para todos, ou dá um identificador que esconde o número.
fn person(address: &str) -> String {
    let shown = address.split(", ").map(|one| {
        if let Some(id) = one.strip_suffix("@lid") {
            format!("{id} (identificador do WhatsApp, e não um número de telefone)")
        } else {
            one.strip_suffix("@s.whatsapp.net")
                .unwrap_or(one)
                .to_owned()
        }
    });
    shown.collect::<Vec<_>>().join(", ")
}

fn people(page: &mut Layout, one: &ReportRecord) {
    let name = match (&*one.kind, one.direction.as_deref()) {
        ("MEMBER" | "CONTACT", _) => "Número:",
        // Numa chamada estão todas as pessoas, e não se sabe qual delas ligou.
        ("CALL", _) => "Com:",
        (_, Some("INCOMING")) => "De:",
        (_, Some("OUTGOING")) => "Para:",
        _ => "Número:",
    };
    let unknown = match &*one.kind {
        "CONTACT" => Some("sem número nem email"),
        // Numa mensagem enviada para um grupo não falta nada: só há o grupo.
        _ if one.chat.is_some() && one.direction.as_deref() == Some("OUTGOING") => None,
        _ => Some("não se sabe"),
    };
    let number = one.number.as_deref().map(person);
    if let Some(number) = number.or_else(|| unknown.map(str::to_owned)) {
        field(page, name, &number);
    }
    if one.number_recovered {
        let what = if one.kind == "CONTACT" {
            "O nome veio de uma linha apagada, e pode não ser deste número."
        } else {
            "O número veio de uma linha apagada, e pode não ser o certo."
        };
        page.text(Style::Body, Color::Red, what);
    }
    if let Some(all) = &one.recipients {
        field(page, "Enviada a várias pessoas:", &person(all));
        let what = "Uma delas pode ser a deste telefone.";
        page.text(Style::Small, Color::Grey, what);
    }
    if let Some(name) = &one.name {
        field(page, "Nome na própria base:", name);
    }
    if one.kind == "CONTACT" {
        if let Some(name) = &one.chat_name {
            field(page, "Nome que deu a si próprio no WhatsApp:", name);
        }
    } else if one.chat.is_some() && (one.chat != one.number || one.chat_name.is_some())
        || one.chat_name.is_some()
    {
        let (name, address) = if one.kind == "MEMBER" {
            ("Nome do grupo:", "Grupo:")
        } else {
            ("Nome da conversa:", "Conversa:")
        };
        if let Some(chat) = &one.chat_name {
            field(page, name, chat);
        }
        if let Some(chat) = &one.chat {
            field(page, address, &person(chat));
        }
    }
    for name in &one.names {
        let from = if name.own {
            "Nome que deu a si próprio no WhatsApp:"
        } else {
            "Nome nos contactos:"
        };
        field(page, from, &name.name);
        if name.uncertain {
            let what = "Este nome é de um contacto apagado, ou pode não ser deste número.";
            page.text(Style::Body, Color::Red, what);
        }
        small(page, "Associado ao número:", &person(&name.number));
        small(page, "Está em:", &name.path);
        if name.elsewhere {
            let what = "O mesmo nome está noutro ficheiro da mesma importação.";
            page.text(Style::Small, Color::Grey, what);
        }
        if name.more {
            page.text(Style::Small, Color::Grey, "Este número tem mais nomes.");
        }
    }
}

fn attached(page: &mut Layout, file: &ReportFile, objects: &Objects<'_>) {
    let title = file.name.as_deref();
    let title = title.or_else(|| file.path.as_deref()?.rsplit('/').next());
    let kind = format!("{}:", label(labels::MEDIA, &file.kind));
    field(page, &kind, title.unwrap_or("não se sabe o nome"));
    if let Some(size) = file.size_bytes {
        small(page, "Tamanho, segundo a base:", &format!("{size} bytes"));
    }
    if let Some(caption) = &file.caption {
        page.written(
            Style::Body,
            Color::Black,
            "Escrito com o ficheiro:",
            caption,
        );
    }
    let sealed = file.object_id.as_deref().and_then(|id| objects.get(id));
    let state = match &*file.state {
        "PRESENT" => match file.confirmed {
            None => "Está neste caso. Foi encontrado pelo nome.",
            Some(true) => "Está neste caso. O conteúdo é o que a mensagem diz.",
            Some(false) => {
                "Atenção: há neste caso um ficheiro com este nome, mas o conteúdo não é o que a mensagem diz."
            }
        },
        "EXCLUDED" => {
            "Não está neste relatório. Numa importação que ficou de fora há pelo menos um ficheiro com este nome, ou com o conteúdo que a mensagem diz."
        }
        "AMBIGUOUS" => {
            "Há neste relatório vários ficheiros diferentes com este nome, e não se sabe qual é."
        }
        "MISSING" if file.path.is_none() => "Em falta: não se sabe onde o telefone o guardou.",
        "MISSING" => "Em falta: não está neste caso.",
        other => other,
    };
    page.text(Style::Small, Color::Grey, state);
    if file.other_excluded {
        let what = "Atenção: numa importação que ficou de fora deste relatório há outro ficheiro com este nome, ou com o conteúdo que a mensagem diz.";
        page.text(Style::Small, Color::Red, what);
    }
    if let Some((path, object)) = sealed {
        small(page, "Ficheiro importado:", path);
        let sha256 = object.sha256.as_deref().unwrap_or("não se sabe");
        small(page, "SHA-256:", sha256);
    } else if let Some(path) = &file.path {
        small(page, "No telefone, estava em:", path);
    }
    if file.recovered {
        page.text(
            Style::Small,
            Color::Red,
            "O que se diz deste ficheiro veio de uma linha apagada, e pode não ser desta mensagem.",
        );
    }
}

fn origin(
    page: &mut Layout,
    one: &ReportRecord,
    analyses: &HashMap<&str, (usize, &ReportAnalysis)>,
) {
    let mut parts = Vec::new();
    if let Some(application) = &one.application {
        parts.push(label(labels::APPLICATIONS, application).to_owned());
    }
    if let Some((number, _)) = analyses.get(&*one.analysis_id) {
        parts.push(format!("base 4.{number}"));
    }
    if one.live && one.origin != "LIVE" {
        parts.push(label(labels::ORIGINS, &one.origin).to_owned());
    }
    // O que não é uma base de dados não tem páginas.
    let paged = one.place.page > 0;
    if paged {
        parts.push(format!(
            "página {}, byte {}",
            one.place.page, one.place.offset
        ));
    }
    if let (Some(version), Some(offset)) = (&one.place.version, one.place.version_offset) {
        let file = label(labels::VERSION_FILES, version);
        parts.push(format!("na versão que começa no byte {offset} {file}"));
    }
    if one.truncated {
        let doubt = if paged {
            "falta uma parte da linha"
        } else {
            "na resposta do telefone, esta linha pode ser falsa ou ter um bocado de outra"
        };
        parts.push(doubt.to_owned());
    }
    if !parts.is_empty() {
        small(page, "De onde veio:", &format!("{}.", parts.join("; ")));
    }
    if let Some(row) = &one.place.row_number {
        small(page, "Número da linha:", row);
    }
    small(page, "Tabela:", &one.table);
    if let Some(raw) = &one.time_raw {
        let name = match one.time_precision.as_deref() {
            Some("MILLISECOND") => "Data na base, que conta frações do segundo:",
            Some("SECOND") => "Data na base, que conta segundos:",
            _ => "Data na base:",
        };
        small(page, name, raw);
    }
    if let Some(service) = &one.service {
        small(page, "Serviço:", service);
    }
}

fn analysis(page: &mut Layout, number: usize, one: &ReportAnalysis, objects: &Objects<'_>) {
    page.keep(60.0);
    page.text(Style::Strong, Color::Black, &format!("4.{number}  Base"));
    page.enter(None);
    field(page, "Ficheiro:", &one.source_path);
    if let Some((path, object)) = objects.get(&*one.object_id) {
        if *path != one.source_path {
            field(page, "Ficheiro importado:", path);
        }
        let sha256 = object.sha256.as_deref().unwrap_or("não se sabe");
        field(page, "SHA-256:", sha256);
    }
    let beside: Vec<_> = [("-wal", &one.wal), ("-journal", &one.journal)]
        .into_iter()
        .filter_map(|(name, state)| match &**state {
            "INCLUDED" => Some(format!(" Com o seu ficheiro «{name}».")),
            "UNAVAILABLE" => Some(format!(" O seu ficheiro «{name}» não se leu.")),
            _ => None,
        })
        .collect();
    let read = format!(
        "por {}, em {}, com o leitor {} {}, SHA-256 {}.{}",
        one.started_by,
        instant(&one.started_at),
        one.parser_name,
        one.parser_version,
        one.module_hash,
        beside.concat()
    );
    field(page, "Lida", &read);
    if !one.complete {
        page.text(
            Style::Body,
            Color::Red,
            "Não se leu toda, ou tem partes que o programa não conhece. Pode haver nela mais do que o que se encontrou.",
        );
    }
    for note in &one.notes {
        let Some((_, text)) = labels::NOTES.iter().find(|(code, _)| *code == note.code) else {
            continue;
        };
        let start = match &*note.code {
            "GROUP_CALL_PEOPLE" => format!("Em {} ", note.count),
            "CALL_SETS" => format!("O iPhone juntou {} ", note.count),
            _ => String::new(),
        };
        page.text(Style::Body, Color::Red, &format!("{start}{text}"));
    }
    page.leave();
    page.space(6.0);
}

/// O telefone de uma extração, como a custódia o registou ao confirmar o plano.
fn device<'a>(report: &'a Report, session_id: &str) -> Option<&'a Value> {
    let mut events = report.custody.events.iter().map(|event| &event.payload);
    events.find_map(|event| {
        let detail = &event["detail"];
        (event["action"] == "IMPORT_CONFIRMED" && detail["sessionId"] == session_id)
            .then(|| detail.get("device"))
            .flatten()
    })
}

fn telephone(page: &mut Layout, plan: &Value) {
    let device = &plan["device"];
    let of = |name: &str| device[name].as_str().unwrap_or_default();
    let name = format!("{} {}", of("manufacturer"), of("model"));
    field(
        page,
        "Telefone:",
        &format!("{name}, número de série {}", of("serial")),
    );
    let iphone = &device["iphone"];
    let system = if let Some(version) = iphone["iosVersion"].as_str() {
        format!("iOS {version}")
    } else {
        format!(
            "Android {}, atualização de segurança de {}",
            of("androidVersion"),
            of("securityPatch")
        )
    };
    field(page, "Sistema:", &system);
    let clock = |value: &Value| value.as_i64().and_then(utc);
    let clock = |value| clock(value).unwrap_or_else(|| "não se sabe".to_owned());
    let clocks = format!(
        "telefone: {}; computador: {}",
        clock(&device["clockMs"]),
        clock(&plan["workstationClockMs"])
    );
    field(page, "Relógios ao ligar:", &clocks);
    if !iphone.is_null() {
        let encrypted = match iphone["encryptsBackup"].as_bool() {
            Some(true) => "já a tinha: o backup vem cifrado com ela",
            Some(false) => {
                "não tinha: a Apple não inclui o registo de chamadas, as palavras-passe nem os dados de saúde"
            }
            None => "não se sabe",
        };
        let encrypted = if plan["temporaryPassword"].as_bool() == Some(true) {
            "não tinha: aceitou-se pôr uma temporária, só durante o backup; o resultado está na custódia"
        } else {
            encrypted
        };
        field(page, "Palavra-passe do backup:", encrypted);
    }
    let others = match device["otherUsers"].as_u64() {
        _ if !iphone.is_null() => None,
        Some(0) => None,
        Some(1) => Some("1 além do principal. Não foi extraído: só se leu o principal".to_owned()),
        Some(count) => Some(format!(
            "{count} além do principal. Não foram extraídos: só se leu o principal"
        )),
        // Também as extrações de antes de se perguntar.
        None => Some(
            "não se sabe se há mais do que o principal. Se houver, não foram extraídos".to_owned(),
        ),
    };
    if let Some(others) = others {
        field(page, "Utilizadores ou perfis do telefone:", &others);
    }
    // Nas extrações de antes de se contarem, cada uma vinha como um item que falhou.
    let bare = device["bareFolders"].as_u64().unwrap_or_default();
    if bare > 0 {
        let bare = format!(
            "{bare}. O telefone responde da mesma forma a uma pasta vazia e a uma que não conseguiu ler"
        );
        field(page, "Pastas que vieram sem nada:", &bare);
    }
    for left in plan["omitted"].as_array().into_iter().flatten() {
        let area = label(labels::AREAS, left["area"].as_str().unwrap_or_default());
        let count = |name: &str| left.get(name).and_then(Value::as_u64).unwrap_or_default();
        let text = match (left["area"].as_str(), count("rejected")) {
            (Some("RECORDS"), _) => area.to_owned(),
            (_, 0) => format!("{area} ({})", files(count("files"))),
            (_, refused) => format!(
                "{area} ({}; itens que não se podiam ler: {refused})",
                files(count("files"))
            ),
        };
        field(page, "Ficou no telefone, por escolha:", &text);
    }
}

fn import(page: &mut Layout, number: usize, one: &ReportImport, device: Option<&Value>) {
    page.keep(75.0);
    let title = format!("5.{number}  Importação de {}", instant(&one.created_at));
    page.text(Style::Strong, Color::Black, &title);
    page.enter(None);
    field(page, "Origem:", &one.source_description);
    if let Some(device) = device {
        telephone(page, device);
    }
    field(page, "Resultado:", label(labels::IMPORTS, &one.status));
    let acquired = format!(
        "{} de {} selados",
        one.counts.acquired,
        files(one.counts.total)
    );
    field(page, "Ficheiros:", &acquired);
    field(page, "Por:", &one.operator);
    let ended = one.finished_at.as_deref().map(instant);
    let ended = ended.unwrap_or_else(|| "não se sabe".to_owned());
    let period = format!("{}. Fim: {ended}", instant(&one.created_at));
    field(page, "Início:", &period);
    let method = format!("{} {}", one.method.provider_id, one.method.provider_version);
    field(page, "Método:", &method);
    if let Some(purpose) = &one.purpose {
        field(page, "Finalidade:", purpose);
    }
    if let Some(reference) = &one.authorization_reference {
        field(page, "Referência da autorização:", reference);
    }
    small(page, "Hash do plano:", &one.plan_hash);

    let left = one.items.iter().filter(|item| item.outcome != "ACQUIRED");
    let red = Color::Red;
    listed(
        page,
        red,
        "Ficheiros que não foram importados:",
        left,
        |item| {
            let reason = item
                .reason_code
                .as_deref()
                .unwrap_or("sem motivo registado");
            format!("{}, {reason}: {}", item.outcome, item.path)
        },
    );
    let failed = one.items.iter().filter(|item| {
        let object = item.object.as_ref();
        object.is_some_and(|object| !object.incidents.is_empty() || object.state != "SEALED")
    });
    let title = "Ficheiros em quarentena, ou que falharam uma verificação:";
    listed(page, red, title, failed, |item| {
        let incidents = item.object.iter().flat_map(|object| &object.incidents);
        let incidents = incidents.map(|one| {
            let when = instant(&one.detected_at);
            format!(", {} em {when}", one.reason_code)
        });
        let state = item.object.as_ref().map(|object| &*object.state);
        let incidents: String = incidents.collect();
        format!("{}{incidents}: {}", state.unwrap_or_default(), item.path)
    });
    // Não é um problema: não vai a vermelho.
    let title = "As pastas que vieram sem nada:";
    listed(
        page,
        Color::Black,
        title,
        one.bare_folders.iter(),
        String::clone,
    );
    let count = device.and_then(|plan| plan.pointer("/device/bareFolders")?.as_u64());
    if one.bare_folders.is_empty() && count.unwrap_or_default() > 0 {
        let why = "Quais são as pastas que vieram sem nada não ficou registado: não se escolheu nenhuma parte com ficheiros.";
        page.text(Style::Small, Color::Black, why);
    }
    page.leave();
    page.space(6.0);
}

/// Os primeiros de uma lista, e quantos mais há.
fn listed<T>(
    page: &mut Layout,
    color: Color,
    title: &str,
    mut all: impl Iterator<Item = T>,
    show: impl Fn(T) -> String,
) {
    let first: Vec<_> = all.by_ref().take(LISTED).map(show).collect();
    if first.is_empty() {
        return;
    }
    page.text(Style::Strong, color, title);
    for one in &first {
        page.labelled(Style::Small, Color::Black, "•", one);
    }
    let more = all.count();
    if more > 0 {
        let more = format!("E mais {more}, que estão no ficheiro de referência.");
        page.text(Style::Small, color, &more);
    }
}

fn integrity(page: &mut Layout, report: &Report) {
    heading(page, "7. Integridade");
    let events = &report.custody.events;
    let custody = match (&report.custody.broken, events.last()) {
        (Some(broken), _) => {
            let what = format!(
                "A cadeia de custódia foi alterada: deixa de conferir no evento {} ({}).",
                broken.seq, broken.kind
            );
            page.text(Style::Strong, Color::Red, &what);
            count(events.len())
        }
        (None, Some(last)) => format!(
            "{}. A cadeia confere, e o último tem o hash {}.",
            count(events.len()),
            last.event_hash
        ),
        (None, None) => "sem eventos.".to_owned(),
    };
    field(page, "Cadeia de custódia:", &custody);
    let anchoring = &report.anchoring;
    let anchor = anchoring.last_anchor.as_ref().map_or_else(
        || "ninguém declarou ter guardado um fora do computador.".to_owned(),
        |anchor| {
            format!(
                "até ao evento {}, declarado em {} por {}.",
                anchor.seq,
                instant(&anchor.declared_at),
                anchor.declared_by
            )
        },
    );
    field(page, "Último ponto de controlo:", &anchor);
    if let Some(anchor) = &anchoring.last_anchor {
        field(page, "Onde se declarou que ficou:", &anchor.location);
        if !anchor.matches_custody {
            let what = "Atenção: a custódia já não tem esse evento, e o ponto não cobre nada.";
            page.text(Style::Body, Color::Red, what);
        }
    }
    field(
        page,
        "Eventos por ancorar:",
        &anchoring.unanchored.to_string(),
    );
    if anchoring.signed != "CONSISTENT" {
        let what = match &*anchoring.signed {
            "REGRESSED" => {
                "Atenção: a custódia já não tem o último ponto que este computador assinou. Perdeu eventos, ou tem outros no lugar deles."
            }
            "DAMAGED" => {
                "Atenção: o registo do que este computador já assinou neste caso está danificado ou incompleto."
            }
            _ => {
                "Atenção: não se conseguiu confirmar se a custódia ainda tem o último ponto assinado."
            }
        };
        page.text(Style::Body, Color::Red, what);
    }
    verifications(page, report);
}

fn verifications(page: &mut Layout, report: &Report) {
    let objects = objects(report);
    page.text(Style::Strong, Color::Black, "Verificações da evidência");
    let unrecorded = &mut report.limitations.iter();
    if unrecorded.any(|one| one.code == "VERIFICATION_NOT_RECORDED") {
        let what = "Houve uma verificação que não se conseguiu registar, e não está aqui.";
        page.text(Style::Body, Color::Red, what);
    }
    if report.verifications.is_empty() {
        nothing(page, "Este relatório não tem nenhuma.");
    }
    for one in report.verifications.iter().rev().take(LISTED) {
        let left = match one.quarantined {
            0 => String::new(),
            left => format!(" {left} em quarentena, que não se verificaram."),
        };
        let what = format!(
            "{} por {}: {}. Verificados {} de {}; {} não passaram.{left}",
            instant(&one.finished_at),
            one.verified_by,
            label(labels::VERIFICATIONS, &one.result),
            one.checked,
            files(one.total.into()),
            one.failed,
        );
        page.labelled(Style::Body, Color::Black, "•", &what);
        page.enter(None);
        match &one.object_id {
            None => page.text(Style::Small, Color::Grey, "Foi a todo o caso."),
            Some(id) => {
                let path = objects.get(&**id).map_or(&**id, |(path, _)| *path);
                small(page, "Foi só a este ficheiro:", path);
            }
        }
        page.leave();
    }
    let more = report.verifications.len().saturating_sub(LISTED);
    if more > 0 {
        let more = format!("E mais {more} anteriores, que estão no ficheiro de referência.");
        page.text(Style::Small, Color::Red, &more);
    }
}

fn count(events: usize) -> String {
    if events == 1 {
        "1 evento".to_owned()
    } else {
        format!("{events} eventos")
    }
}

fn files(count: u64) -> String {
    if count == 1 {
        "1 ficheiro".to_owned()
    } else {
        format!("{count} ficheiros")
    }
}

/// `2026-12-26T09:00:00Z` como se lê. O que não tiver essa forma fica como está.
fn instant(value: &str) -> String {
    match value
        .strip_suffix('Z')
        .and_then(|value| value.split_once('T'))
    {
        Some((day, hour)) => format!("{day} {hour} UTC"),
        None => value.to_owned(),
    }
}

/// Milissegundos desde 1970. `None` se a data é impossível.
fn utc(ms: i64) -> Option<String> {
    let when = OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000).ok()?;
    let format = format_description!(
        "[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:3] UTC"
    );
    when.format(&format).ok()
}
