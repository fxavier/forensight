//! Analisar a evidência: o parser corre num processo isolado, e aqui guarda-se o que ele leu.
//!
//! Corre como uma verificação: uma coisa de cada vez, sem esperar pelo fim. O que o parser entrega
//! não é de confiança. Só o princípio e o fim ficam na custódia; uma análise que não chegou ao fim é
//! sempre dita incompleta, e o que ela já tinha lido continua a ver-se.

use std::{time::Duration, vec};

use parser_sqlite::{
    Severity, Summary, Warn,
    wire::{self, Decoder, Event as Parsed, Layout, Owned},
};
use protocol::{
    BackupCipher, CancelIngestRequest, INGEST_CANCEL, Id, OpenBackupRequest, OpenCopyRequest,
    OpenedCopy, PARSE_START, ParseFinished, ParseOutput, ParseSource, ParseStop, Parser, Payload,
    Secret, Sha256Hex, StartParseRequest, StartParseResponse,
};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use storage_sqlite::{
    AnalysisChange, AnalysisEnd, AnalysisRecord, AnalysisSource, Batch, CaseDb, InputRole,
    NewAnalysis, NewRow, NewTable, NewWarning, RowRecord, SourceObject, StorageError, TableRecord,
    WarningRecord, is_image, is_image_format,
};

use super::{
    Core, Work, action, artifacts,
    backups::{self, Opening},
    cases::{change_error, person},
    documents,
    files::{self, Files, Span, Task},
    images,
    imports::{Job, Running, Shown, new_id, parse_id},
    likeness, report,
};
use crate::{
    broker::RequestError,
    command::{
        BesideState, CaseInput, CellKind, CellView, Command, CommandError, CommandErrorCode,
        ImportInput, JobInput, JobStatus, JobView, ParsedView, RowView, RowsInput,
        StartProcessingInput, TableView, VersionView, WarningView,
    },
    keys::ask,
};

/// Linhas de cada vez no ecrã.
const ROWS_PAGE: u32 = 50;
/// Colunas e caracteres de cada linha no ecrã. O que não cabe é dito.
const COLUMNS_SHOWN: usize = 200;
const TEXT_SHOWN: usize = 500;
/// Bytes do princípio de um valor binário.
const BLOB_SHOWN: usize = 16;
/// O que se junta antes de escrever: cada escrita espera pelo disco.
const FLUSH: usize = 4 << 20;
/// De quanto em quanto tempo se guardam os resumos das imagens: cada um pode demorar segundos, e um lote horas. Se matarem
/// a aplicação, só se perdem os destes segundos.
const KEEP: Duration = Duration::from_secs(5);
/// Mais do que um parser consegue ter na memória.
const MAX_BLOCK: usize = 64 << 20;

/// O que se analisa sozinho, um trabalho a seguir ao outro, em nome de quem extraiu ou de quem o pediu.
/// Só em memória: se a aplicação fechar, o caso diz o que falta.
pub(super) struct Follow {
    pub(super) case_id: String,
    pub(super) user_id: String,
    pub(super) next: Next,
}

pub(super) enum Next {
    /// As respostas de telefones, uma a uma.
    Answers {
        /// Ninguém as pediu: seguiram-se à extração.
        automatic: bool,
        /// As que faltavam ler quando se pediu e ainda não se tentaram. As que vierem depois são de outro pedido.
        left: vec::IntoIter<String>,
    },
    Files(Files),
}

impl Follow {
    /// O que se segue a esta importação, se trouxe respostas.
    pub(super) fn after(running: &Running) -> Option<Self> {
        let session_id = String::from(running.session_id);
        let unread = running.file.unread_answers(Some(&session_id));
        let unread = unread.map_err(|error| report("answers not listed", &change_error(error)));
        let unread = unread.ok().filter(|unread| !unread.is_empty())?;
        Some(Self {
            case_id: String::from(running.case_id),
            user_id: running.operator_id.clone(),
            next: Next::Answers {
                automatic: true,
                left: unread.into_iter(),
            },
        })
    }

    pub(super) fn is_for(&self, case_id: &str) -> bool {
        self.case_id == case_id
    }

    /// O que se diz enquanto o próximo lote não começa. `None` se é de outra pessoa.
    pub(super) fn waiting(&self, user_id: &str) -> Option<Shown> {
        match &self.next {
            Next::Files(files) if self.user_id == user_id => {
                Some(Shown::waiting(&self.case_id, user_id, files))
            }
            _ => None,
        }
    }

    /// O comando de quem o pedisse agora.
    fn command(&self) -> Command {
        let case_id = self.case_id.clone();
        match &self.next {
            Next::Answers { .. } => Command::AnalyseAnswers(CaseInput { case_id }),
            Next::Files(files) => {
                let input = |case_id| ImportInput {
                    case_id,
                    session_id: files.scope.clone(),
                };
                match files.task {
                    Task::Identify => Command::IdentifyFiles(input(case_id)),
                    Task::Read => Command::ReadDocuments(input(case_id)),
                    Task::Compare => Command::CompareImages(CaseInput { case_id }),
                }
            }
        }
    }
}

/// A primeira destas respostas que ainda falta ler: entretanto pode ter sido lida, ou anulada a importação.
fn next_answer(
    file: &CaseDb,
    left: &mut vec::IntoIter<String>,
) -> Result<Option<AnalysisSource>, StorageError> {
    let unread = file.unread_answers(None)?;
    let next = left.find(|id| unread.contains(id));
    next.map_or(Ok(None), |id| file.analysis_source(&id))
}

/// Como se pediu uma análise.
#[derive(Default)]
pub(super) struct Asked<'a> {
    pub(super) password: Option<&'a Secret>,
    pub(super) key_object_id: Option<&'a String>,
    /// Ninguém a pediu: seguiu-se à extração.
    pub(super) automatic: bool,
    /// Sem ele, quem lê o ficheiro escolhe-se pelo nome.
    pub(super) parser: Option<Parser>,
}

/// O que uma análise em curso já leu.
pub(super) struct Analysis {
    /// O bloco que ainda não chegou todo.
    block: Vec<u8>,
    decoder: Decoder,
    hash: Sha256,
    summary: Option<Summary>,
    batch: Batch,
    /// Bytes em `batch`.
    waiting: usize,
    /// Quando se escreveu pela última vez, só em [`Task::Compare`].
    kept: Duration,
    /// Porque vai ficar incompleta.
    stop: Option<&'static str>,
    /// O broker já disse como acabou.
    finished: bool,
    pub(super) cancelled_by: Option<String>,
    /// Só na análise do `Manifest.db` de um backup de iPhone.
    backup: Option<Opening>,
    /// A base que estava numa cópia do WhatsApp.
    copy: Option<OpenedCopy>,
    /// Só a que lê muitos ficheiros: o que lhes faz, e que parte é do que se pediu.
    pub(super) files: Option<(Task, Span)>,
}

impl Analysis {
    fn new(backup: Option<Opening>) -> Self {
        Self {
            block: Vec::new(),
            decoder: Decoder::default(),
            hash: Sha256::new(),
            summary: None,
            batch: Batch::default(),
            waiting: 0,
            kept: Duration::ZERO,
            stop: None,
            finished: false,
            cancelled_by: None,
            backup,
            copy: None,
            files: None,
        }
    }

    /// Junta um pedaço da saída. `Err` se não for o que um parser pode dizer.
    fn receive(&mut self, output: &ParseOutput) -> Result<(), ()> {
        if self.block.len().saturating_add(output.data.len()) > MAX_BLOCK {
            return Err(());
        }
        self.block.extend_from_slice(&output.data);
        if output.more {
            return Ok(());
        }
        let block = std::mem::take(&mut self.block);
        self.hash.update(&block);
        self.waiting = self.waiting.saturating_add(block.len());
        let Self {
            decoder,
            batch,
            summary,
            ..
        } = self;
        let decoded = decoder.decode(&block, |tables, event| match event {
            Parsed::Table => batch.tables.extend(table(tables)),
            Parsed::Row {
                origin,
                table,
                rowid,
                page,
                offset,
                truncated,
                version,
                values: _,
                content,
            } => batch.rows.push(NewRow {
                table,
                origin: origin.code(),
                row_number: rowid,
                page,
                offset,
                truncated,
                version: version.map(|found| (found.place.code(), found.offset)),
                content: content.to_vec(),
            }),
            Parsed::Warn {
                kind,
                table,
                page,
                detail,
            } => batch.warnings.push(NewWarning {
                code: kind.code(),
                table,
                page,
                detail,
            }),
            Parsed::End(end) => *summary = Some(end),
        });
        decoded.map_err(|_| ())
    }
}

fn table(tables: &[Layout]) -> Option<NewTable> {
    let last = tables.last()?;
    Some(NewTable {
        position: tables.len().saturating_sub(1),
        name: last.name.clone(),
        previous: last.previous,
        columns: last.columns.as_ref().map(|names| json!(names).to_string()),
    })
}

impl Core {
    /// Começa a analisar um objeto selado, com o que veio ao lado se for uma base. Não espera pelo fim.
    pub(super) fn start_processing(
        &self,
        work: &mut Work,
        input: &StartProcessingInput,
    ) -> Result<(), CommandError> {
        let asked = Asked {
            password: input.password.as_ref(),
            key_object_id: input.key_object_id.as_ref(),
            ..Asked::default()
        };
        self.start_analysis(work, &input.case_id, &asked, |file| {
            file.analysis_source(&input.object_id)
        })
    }

    /// Começa a analisar o que os telefones deste caso responderam e ainda ninguém leu.
    pub(super) fn analyse_answers(
        &self,
        work: &mut Work,
        input: CaseInput,
    ) -> Result<(), CommandError> {
        let user_id = self.session()?.user_id;
        let mut left = Vec::new().into_iter();
        self.start_analysis(work, &input.case_id, &Asked::default(), |file| {
            left = file.unread_answers(None)?.into_iter();
            next_answer(file, &mut left)
        })?;
        // Um pedido novo toma o lugar do que esperava, que já tem tudo: senão, as que falham repetiam-se duas vezes.
        work.follow.retain(|follow| {
            follow.user_id != user_id
                || !follow.is_for(&input.case_id)
                || !matches!(follow.next, Next::Answers { .. })
        });
        work.follow.push(Follow {
            case_id: input.case_id,
            user_id,
            next: Next::Answers {
                automatic: false,
                left,
            },
        });
        Ok(())
    }

    /// Começa a análise que se segue sozinha, com as mesmas condições de quem a pedisse agora. Com a sessão
    /// bloqueada o cofre não abre: espera que a mesma pessoa volte.
    pub(super) fn follow(&self, work: &mut Work) {
        if work.running.is_some() || work.follow.is_empty() {
            return;
        }
        let Some(session) = self.session().ok().filter(|session| !session.locked) else {
            return;
        };
        let own = work.follow.iter().enumerate();
        let own = own.filter(|(_, follow)| follow.user_id == session.user_id);
        // As mensagens primeiro: identificar ou ler os ficheiros pode demorar horas.
        let first = own.min_by_key(|(_, follow)| matches!(follow.next, Next::Files(_)));
        let Some((index, _)) = first else {
            return;
        };
        let mut follow = work.follow.remove(index);
        let next = self
            .permits(&follow.command())
            .and_then(|()| self.next_job(work, &mut follow));
        match next {
            Ok(()) => work.follow.insert(index, follow),
            // Não sobrar nada, ou quem extraiu não poder analisar, não é uma falha.
            Err(error)
                if matches!(
                    error.code,
                    CommandErrorCode::NothingToAnalyse | CommandErrorCode::Forbidden
                ) => {}
            Err(error) => report("analysis not followed", &error),
        }
        self.rest(work);
    }

    /// Cada resposta só se tenta uma vez: a que falha não impede as outras.
    fn next_job(&self, work: &mut Work, follow: &mut Follow) -> Result<(), CommandError> {
        let case_id = &follow.case_id;
        let (automatic, left) = match &mut follow.next {
            Next::Answers { automatic, left } => (*automatic, left),
            Next::Files(files) => return self.next_files(work, case_id, files),
        };
        let asked = Asked {
            automatic,
            ..Asked::default()
        };
        self.start_analysis(work, case_id, &asked, |file| next_answer(file, left))
    }

    /// Começa a analisar o que `source` encontrar no caso.
    pub(super) fn start_analysis(
        &self,
        work: &mut Work,
        case_id: &str,
        asked: &Asked<'_>,
        source: impl FnOnce(&CaseDb) -> Result<Option<AnalysisSource>, StorageError>,
    ) -> Result<(), CommandError> {
        let &Asked {
            password,
            key_object_id,
            automatic,
            parser: chosen,
        } = asked;
        if work.running.is_some() {
            return Err(CommandErrorCode::ImportRunning.into());
        }
        let user_id = self.session()?.user_id;
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, case_id)?;
        if case.info.status != "OPEN" {
            return Err(CommandErrorCode::CaseChanged.into());
        }
        let users = db.users()?;
        let operator = users.iter().find(|user| user.id == user_id);
        let operator = operator.ok_or(CommandErrorCode::AccountChanged)?;
        let source = source(&case.file).map_err(change_error)?;
        let source = source.ok_or(CommandErrorCode::NothingToAnalyse)?;
        let (wal, journal) = (source.wal.sealed(), source.journal.sealed());
        let name = source.original.as_deref().unwrap_or(&source.path);
        let is_copy = chosen.is_none() && is_copy(name);
        // Uma cópia cifrada e a lista de um backup conhecem-se pelo nome, e abrem-se de outra maneira.
        let by_name = is_copy || source.manifest.is_some();
        let format = source.format.as_deref().filter(|_| !by_name);
        let (by_content, parser) = match (chosen, parser(name, format)) {
            (Some(chosen), _) => (format.and_then(content_parser) == Some(chosen), chosen),
            (None, found) => found,
        };
        let role = match parser {
            Parser::Exif => InputRole::Image,
            Parser::Signature | Parser::Documents | Parser::Likeness => InputRole::File,
            _ => InputRole::Database,
        };
        let keyless = source.manifest.is_none() && !is_copy;
        if password.is_some() && keyless || key_object_id.is_some() && !is_copy {
            return Err(CommandErrorCode::NotABackup.into());
        }
        // A que o programa pôs no iPhone já está no caso: não se pede a ninguém.
        let stored = if password.is_none() && source.manifest.is_some() {
            let stored = case.file.temporary_password(&source.object.object_id);
            stored.map_err(change_error)?.map(Secret::from)
        } else {
            None
        };
        let password = password.or(stored.as_ref());
        // Quem deu a chave escolheu-a: aqui nunca se procura uma que sirva.
        let key_file = key_object_id
            .map(|id| case.file.analysis_source(id).map_err(change_error))
            .transpose()?;
        let key_file = key_file
            .map(|found| found.ok_or(CommandErrorCode::NothingToAnalyse))
            .transpose()?
            .map(|found| found.object);
        let copy = if is_copy {
            Some(OpenCopyRequest {
                key: password.cloned(),
                key_file: key_file.as_ref().map(parse_source).transpose()?,
            })
        } else {
            None
        };
        let manifest = source.manifest.as_ref();
        let opening = manifest.map(|manifest| Opening {
            database_id: source.object.object_id.clone(),
            path: source.path.clone(),
            manifest_id: manifest.object_id.clone(),
            opened: None,
        });
        let backup = manifest.map(|manifest| -> Result<_, CommandError> {
            Ok(OpenBackupRequest {
                manifest: parse_source(manifest)?,
                password: password.cloned(),
            })
        });
        let mut sources = vec![Some(parse_source(&source.object)?)];
        let mut before = source.object.cipher.as_ref();
        for image in &source.more {
            let mut given = parse_source(image)?;
            if let Some((cipher, own)) = given.cipher.as_mut().zip(image.cipher.as_ref()) {
                if before.is_some_and(|before| before.keys == own.keys) {
                    cipher.keys = None;
                }
                before = Some(own);
            }
            sources.push(Some(given));
        }
        if parser == Parser::Sqlite {
            for beside in [wal, journal] {
                sources.push(beside.map(parse_source).transpose()?);
            }
        }
        let mut running = Running {
            session_id: new_id()?,
            case_id: parse_id(case_id)?,
            key_version: case.copy.key_version,
            operator_id: user_id,
            operator_name: person(operator),
            job: Job::Analysis(Box::new(Analysis::new(opening))),
            file: case.file,
        };
        let request = StartParseRequest {
            job_id: running.session_id,
            case_id: running.case_id,
            case_key_version: case.copy.key_version,
            wrapped_key: case.copy.wrapped_key,
            parser,
            sources,
            backup: backup.transpose()?,
            copy,
        };
        let started: Result<StartParseResponse, _> = ask(&*self.broker, PARSE_START, &request);
        if matches!(started, Err(RequestError::TimedOut)) {
            // Pode ter começado: só um processo novo garante que não continua às escondidas.
            self.broker.replace();
        }
        let StartParseResponse {
            parser_version,
            module_sha256,
        } = started?;
        // Os eventos do broker esperam por `work`, que está ocupado.
        let id = String::from(running.session_id);
        let object =
            |object: &SourceObject| json!({"objectId": object.object_id, "sha256": object.sha256});
        let detail = json!({
            "jobId": id,
            // Ninguém a pediu: seguiu-se à extração.
            "automatic": automatic,
            "object": object(&source.object),
            "images": list_detail(&source).filter(|_| role == InputRole::Image),
            "files": list_detail(&source).filter(|_| role == InputRole::File),
            "wal": wal.map(object),
            "walState": source.wal.as_str(),
            "journal": journal.map(object),
            "journalState": source.journal.as_str(),
            "original": source.original,
            "originalRecovered": source.original_recovered,
            "backup": manifest.map(|manifest| json!({
                "manifest": object(manifest),
                "passwordGiven": password.is_some() && stored.is_none(),
                "temporaryPassword": stored.is_some(),
            })),
            "copy": is_copy.then(|| json!({
                "keyGiven": password.is_some(),
                "keyFile": key_file.as_ref().map(object),
            })),
            "parser": parser.as_str(),
            // Para identificar um ficheiro, ou resumir uma imagem, não se escolhe nada.
            "chosenBy": (role != InputRole::File).then_some(if by_content { "CONTENT" } else { "NAME" }),
            "parserVersion": parser_version,
            "moduleSha256": module_sha256,
        });
        let change = AnalysisChange::Started(NewAnalysis {
            id: &id,
            parser_name: parser.as_str(),
            parser_version: &parser_version,
            module_hash: module_sha256.as_str(),
            role,
            source: &source,
        });
        let recorded = self
            .custody_event(&running, None, action::ANALYSIS_STARTED, detail)
            .and_then(|event| {
                let changed = running.file.change_analysis(&change, &event);
                changed.map_err(change_error)
            });
        if let Err(error) = recorded {
            self.cancel_job_in_broker(running.session_id);
            return Err(error);
        }
        self.begin(work, running);
        Ok(())
    }

    fn cancel_job_in_broker(&self, session_id: Id) {
        let request = CancelIngestRequest { session_id };
        let cancelled: Result<Payload, _> = ask(&*self.broker, INGEST_CANCEL, &request);
        if let Err(error) = cancelled {
            report("analysis not cancelled", &error.into());
        }
    }

    /// Guarda um pedaço do que o parser leu.
    pub(super) fn parse_output(&self, running: &mut Running, output: &ParseOutput) {
        let Job::Analysis(analysis) = &mut running.job else {
            return;
        };
        // Depois de uma falha, o resto já não tem sítio.
        if output.job_id != running.session_id || analysis.stop.is_some() {
            return;
        }
        let malformed = analysis.receive(output).is_err();
        let compares = matches!(analysis.files, Some((Task::Compare, _)));
        let now = self.clock.now().monotonic;
        // A meio de um bloco ainda não há linhas novas para guardar.
        let late = compares && !output.more && now.saturating_sub(analysis.kept) >= KEEP;
        let stop = if malformed {
            Some("MALFORMED")
        } else if analysis.waiting >= FLUSH || late {
            analysis.kept = now;
            let batch = std::mem::take(&mut analysis.batch);
            analysis.waiting = 0;
            let id = String::from(running.session_id);
            let added = running.file.add_parsed(&id, &batch).map_err(change_error);
            added
                .map_err(|error| report("analysis not stored", &error))
                .err()
                .map(|()| "NOT_STORED")
        } else {
            None
        };
        if stop.is_some() {
            analysis.stop = stop;
            self.cancel_job_in_broker(running.session_id);
        }
    }

    pub(super) fn parse_finished(running: &mut Running, finished: &ParseFinished) {
        if let Job::Analysis(analysis) = &mut running.job
            && finished.job_id == running.session_id
        {
            // O que se viu aqui explica melhor do que a paragem que isso provocou.
            let stop = finished.stop.map(ParseStop::as_str);
            analysis.stop = analysis.stop.or(stop);
            analysis.finished = true;
            analysis.copy.clone_from(&finished.copy);
            if let Some(backup) = &mut analysis.backup {
                backup.opened.clone_from(&finished.backup);
            }
        }
    }

    /// Regista como acabou. Só está completa se o parser o disse, e se tudo ficou guardado. Devolve porque não
    /// está.
    pub(super) fn analysis_ended(&self, running: &mut Running) -> Result<(), &'static str> {
        let Job::Analysis(analysis) = &mut running.job else {
            return Ok(());
        };
        let batch = std::mem::take(&mut analysis.batch);
        let summary = analysis
            .summary
            .filter(|_| analysis.decoder.ended() && analysis.block.is_empty());
        let hash = Sha256Hex::from_digest(&analysis.hash.clone().finalize().into());
        let result = match (analysis.stop, summary) {
            _ if !analysis.finished => Err("INTERRUPTED"),
            (Some(stop), _) => Err(stop),
            (None, None) => Err("NO_END"),
            (None, Some(summary)) => Ok(summary),
        };
        let cancelled_by = analysis.cancelled_by.clone();
        let layouts = std::mem::take(&mut analysis.decoder.tables);
        let backup = analysis.backup.take();
        let task = analysis.files.map(|(task, _)| task);
        // Um resumo que chegou está completo, mesmo que os outros já não venham.
        let read = (analysis.finished || task == Some(Task::Compare))
            && analysis.stop != Some("NOT_STORED");
        let id = String::from(running.session_id);
        // As linhas ficam primeiro: é delas que se tiram as mensagens, e sem elas não há nenhuma.
        let stored = running.file.add_parsed(&id, &batch).map_err(change_error);
        let (batch, result) = match stored {
            Ok(()) => {
                // Se falhar, falta a nota de que se procurou em tudo, e é isso que se mostra.
                if read {
                    let file = &mut running.file;
                    let notes = match &backup {
                        // Sem abrir, só a palavra-passe falhou, e é isso que se diz.
                        Some(backup) if backup.opened.is_some() || result.is_ok() => {
                            let whole = result.is_ok();
                            backups::derive(file, &id, &layouts, backup, whole)
                        }
                        _ => Ok(Vec::new()),
                    };
                    let derived = notes.and_then(|notes| {
                        images::derive(file, &id, &layouts)?;
                        match task {
                            Some(Task::Identify) => files::derive(file, &id, &layouts)?,
                            Some(Task::Read) => documents::derive(file, &id, &layouts)?,
                            Some(Task::Compare) => likeness::derive(file, &id, &layouts)?,
                            None => {}
                        }
                        artifacts::derive(file, &id, &layouts, notes)
                    });
                    if let Err(error) = derived {
                        report("messages not derived", &error);
                    }
                }
                (Batch::default(), result)
            }
            Err(error) => {
                report("analysis not stored", &error);
                (Batch::default(), Err("NOT_STORED"))
            }
        };
        let recorded = self.record_analysis(running, &batch, result, &hash, cancelled_by.as_ref());
        let Err(error) = recorded else {
            return result.map(|_| ());
        };
        report("analysis not stored", &error);
        // Sem espaço para as linhas, pode ainda haver para dizer que faltam.
        let empty = Batch::default();
        let result = Err("NOT_STORED");
        if let Err(error) = self.record_analysis(running, &empty, result, &hash, None) {
            // Fica sem fim, e é como interrompida que se mostra.
            report("analysis end not recorded", &error);
        }
        Err("NOT_STORED")
    }

    fn record_analysis(
        &self,
        running: &mut Running,
        rest: &Batch,
        result: Result<Summary, &'static str>,
        hash: &Sha256Hex,
        cancelled_by: Option<&String>,
    ) -> Result<(), CommandError> {
        let id = String::from(running.session_id);
        let (action, mut detail, end) = match result {
            Ok(summary) => (
                action::ANALYSIS_COMPLETED,
                json!({
                    "rows": summary.rows,
                    "warnings": summary.warnings,
                    "outputSha256": hash,
                }),
                AnalysisEnd::Completed {
                    rows: summary.rows,
                    warnings: summary.warnings,
                    output_hash: hash.as_str(),
                },
            ),
            Err(reason) => (
                action::ANALYSIS_INCOMPLETE,
                json!({
                    "reasonCode": reason,
                    // Só se parou por causa disso.
                    "cancelledBy": cancelled_by
                        .filter(|_| reason == ParseStop::Cancelled.as_str()),
                }),
                AnalysisEnd::Incomplete { reason },
            ),
        };
        if let Value::Object(detail) = &mut detail {
            detail.insert("jobId".to_owned(), json!(id));
            if let Job::Analysis(analysis) = &running.job
                && let Some(copy) = &analysis.copy
            {
                detail.insert("copy".to_owned(), json!(copy));
            }
        }
        let event = self.custody_event(running, None, action, detail)?;
        let change = AnalysisChange::Ended { id: &id, rest, end };
        let changed = running.file.change_analysis(&change, &event);
        changed.map_err(change_error)
    }

    /// As análises do caso, da mais recente para a mais antiga.
    pub(super) fn jobs(
        &self,
        work: &mut Work,
        case_id: &str,
    ) -> Result<Vec<JobView>, CommandError> {
        let current = current(work);
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, case_id)?;
        let found = case.file.analyses(None).map_err(change_error)?;
        let views = found
            .into_iter()
            .map(|record| job_view(&case.file, record, current.as_deref()));
        views.collect()
    }

    /// As tabelas e os avisos de uma análise.
    pub(super) fn job(
        &self,
        work: &mut Work,
        input: &JobInput,
    ) -> Result<ParsedView, CommandError> {
        let current = current(work);
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let file = &case.file;
        let found = file.analyses(Some(&input.job_id)).map_err(change_error)?;
        // Também se a importação foi anulada entretanto.
        let record = found.into_iter().next();
        let record = record.ok_or(CommandErrorCode::NothingToAnalyse)?;
        let tables = file.parsed_tables(&input.job_id).map_err(change_error)?;
        let warnings = file.parser_warnings(&input.job_id).map_err(change_error)?;
        let (artifacts, mut artifact_notes) = artifacts::summary(file, &input.job_id)?;
        let backup = backups::summary(file, &input.job_id)?;
        if backup.is_some() {
            // A lista de um backup não tem contactos.
            artifact_notes.retain(|note| note.code != "NO_CONTACTS");
        }
        Ok(ParsedView {
            artifacts,
            artifact_notes,
            backup,
            images: images::summary(file, &input.job_id)?,
            job: job_view(file, record, current.as_deref())?,
            tables: tables
                .into_iter()
                .map(table_view)
                .collect::<Result<_, _>>()?,
            warnings: warnings
                .into_iter()
                .map(|warning| WarningView {
                    gap: Warn::severity(&warning.code) > Severity::Note,
                    code: warning.code,
                    count: warning.count,
                    detail: warning.detail,
                })
                .collect(),
        })
    }

    /// Uma página de linhas de uma tabela: as vivas, ou as que já não o estão.
    pub(super) fn job_rows(
        &self,
        work: &mut Work,
        input: &RowsInput,
    ) -> Result<Vec<RowView>, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let RowsInput {
            job_id,
            table,
            lost,
            after,
            ..
        } = input;
        let rows = case
            .file
            .parsed_rows(job_id, *table, *lost, *after, ROWS_PAGE)
            .map_err(change_error)?;
        let read_all = read_all(&case.file, job_id)?;
        rows.into_iter()
            .map(|row| {
                let still_live = row.still_live.filter(|live| *live || read_all);
                row_view(row, still_live)
            })
            .collect()
    }
}

/// Quem lê um ficheiro deste formato. Os outros não têm leitor.
fn content_parser(format: &str) -> Option<Parser> {
    Some(match format {
        "SQLITE" => Parser::Sqlite,
        "PLIST" => Parser::Plist,
        "JSON" => Parser::Json,
        "XML" => Parser::Xml,
        format if is_image_format(format) => Parser::Exif,
        _ => return None,
    })
}

/// Quem lê um ficheiro, e se foi o conteúdo que o disse. Se não se conhece, ou não tem leitor, decide o nome.
fn parser(name: &str, format: Option<&str>) -> (bool, Parser) {
    // Uma resposta do telefone, que só o programa escreve assim.
    if name.starts_with("content://") {
        return (false, Parser::Content);
    }
    if let Some(parser) = format.and_then(content_parser) {
        return (true, parser);
    }
    let lower = name.to_ascii_lowercase();
    let parser = if lower.ends_with(".plist") {
        Parser::Plist
    } else if lower.ends_with(".json") {
        Parser::Json
    } else if lower.ends_with(".xml") {
        Parser::Xml
    } else if is_image(name) {
        Parser::Exif
    } else {
        Parser::Sqlite
    };
    (false, parser)
}

/// Com muitos ficheiros, uma lista deles não cabia num evento: fica o SHA-256 dela, com uma linha por ficheiro,
/// «identificador, espaço, SHA-256», pela ordem em que se leram. A lista está na base do caso.
fn list_detail(source: &AnalysisSource) -> Option<Value> {
    if source.more.is_empty() {
        return None;
    }
    let mut hash = Sha256::new();
    for object in std::iter::once(&source.object).chain(&source.more) {
        hash.update(format!("{} {}\n", object.object_id, object.sha256));
    }
    let list = Sha256Hex::from_digest(&hash.finalize().into());
    Some(json!({"count": source.more.len() + 1, "listSha256": list}))
}

/// Se é uma cópia cifrada do WhatsApp, pelo nome.
fn is_copy(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.ends_with(".crypt14") || path.ends_with(".crypt15")
}

/// O trabalho que está a correr agora.
fn current(work: &Work) -> Option<String> {
    let running = work.running.as_ref();
    running.map(|running| String::from(running.session_id))
}

pub(super) fn parse_source(object: &SourceObject) -> Result<ParseSource, CommandError> {
    // Uma linha que não se consegue ler foi alterada na base.
    let object_id = Id::try_from(object.object_id.clone());
    Ok(ParseSource {
        object_id: object_id.map_err(|_| CommandErrorCode::CaseUnreadable)?,
        size_bytes: object.size_bytes,
        cipher: object.cipher.as_ref().map(|cipher| BackupCipher {
            keys: Some(cipher.keys.clone()),
            file_key: cipher.file_key.clone(),
        }),
    })
}

/// O pior do que os avisos dizem.
fn worst(warnings: &[WarningRecord]) -> Severity {
    let all = warnings.iter();
    all.map(|warning| Warn::severity(&warning.code))
        .max()
        .unwrap_or(Severity::Note)
}

/// Se a base se leu toda. Só então se pode dizer que uma linha já não está lá.
pub(super) fn read_all(file: &CaseDb, job_id: &str) -> Result<bool, CommandError> {
    let record = file.analyses(Some(job_id)).map_err(change_error)?;
    let ended = record.first().is_some_and(|job| job.status == "COMPLETED");
    Ok(ended && nothing_live_missed(file, job_id)?)
}

/// Se nada do que se leu diz que podem faltar linhas vivas. Se a leitura chegou ao fim é outra coisa.
pub(super) fn nothing_live_missed(file: &CaseDb, job_id: &str) -> Result<bool, CommandError> {
    let record = file.analyses(Some(job_id)).map_err(change_error)?;
    let warnings = file.parser_warnings(job_id).map_err(change_error)?;
    let beside_read = record.first().is_some_and(|job| !beside_unread(job));
    Ok(beside_read && worst(&warnings) < Severity::MayMissLive)
}

/// Se há avisos de que pode faltar alguma coisa, mesmo que só do que foi apagado.
pub(super) fn has_gaps(file: &CaseDb, job_id: &str) -> Result<bool, CommandError> {
    let warnings = file.parser_warnings(job_id).map_err(change_error)?;
    Ok(worst(&warnings) > Severity::Note)
}

/// Veio com a base um ficheiro com alterações, que não se leu.
fn beside_unread(record: &AnalysisRecord) -> bool {
    [&record.wal, &record.journal].contains(&&"UNAVAILABLE".to_owned())
}

fn job_view(
    file: &CaseDb,
    record: AnalysisRecord,
    current: Option<&str>,
) -> Result<JobView, CommandError> {
    let status = match &*record.status {
        // Ficou assim porque a aplicação foi morta.
        "RUNNING" if current != Some(&*record.id) => JobStatus::Interrupted,
        "RUNNING" => JobStatus::Running,
        "COMPLETED" => JobStatus::Completed,
        "INCOMPLETE" => JobStatus::Incomplete,
        _ => return Err(CommandErrorCode::CaseUnreadable.into()),
    };
    let beside = |state: &str| match state {
        "NONE" => Ok(BesideState::None),
        "INCLUDED" => Ok(BesideState::Included),
        "UNAVAILABLE" => Ok(BesideState::Unavailable),
        _ => Err(CommandErrorCode::CaseUnreadable),
    };
    let warnings = file.parser_warnings(&record.id).map_err(change_error)?;
    let notes = file.artifact_notes(&record.id).map_err(change_error)?;
    let gaps = worst(&warnings) > Severity::Note
        || beside_unread(&record)
        || (status == JobStatus::Completed && !artifacts::was_read(&notes));
    let artifacts = artifacts::counts(file, &record.id)?;
    Ok(JobView {
        id: record.id,
        object_id: record.object_id,
        path: record.path,
        original: record.original,
        images: record.images,
        files: record.files,
        status,
        stop_reason: record.stop_reason,
        parser: record.parser_name,
        parser_version: record.parser_version,
        module_sha256: record.module_hash,
        wal: beside(&record.wal)?,
        journal: beside(&record.journal)?,
        versions_searched: record.versions_searched,
        gaps,
        artifacts,
        started_by: record.started_by,
        started_at: record.started_at,
        finished_at: record.finished_at,
    })
}

fn table_view(record: TableRecord) -> Result<TableView, CommandError> {
    let columns: Option<Vec<String>> = record
        .columns
        .map(|columns| serde_json::from_str(&columns))
        .transpose()
        .map_err(|_| CommandErrorCode::CaseUnreadable)?;
    let hidden = columns.as_ref().map_or(0, |columns| {
        super::imports::count(columns.len().saturating_sub(COLUMNS_SHOWN))
    });
    Ok(TableView {
        position: record.position,
        name: record.name,
        previous: record.previous,
        columns: columns.map(|columns| columns.into_iter().take(COLUMNS_SHOWN).collect()),
        hidden_columns: hidden,
        live: record.live,
        lost: record.lost,
    })
}

pub(super) fn version_view((place, offset): (String, u64)) -> VersionView {
    VersionView { place, offset }
}

fn row_view(record: RowRecord, still_live: Option<bool>) -> Result<RowView, CommandError> {
    let values = wire::values(&record.content).ok_or(CommandErrorCode::CaseUnreadable)?;
    Ok(RowView {
        id: record.id,
        origin: record.origin,
        number: record.row_number.map(|number| number.to_string()),
        page: record.page,
        offset: record.offset,
        truncated: record.truncated,
        version: record.version.map(version_view),
        still_live,
        hidden_values: super::imports::count(values.len().saturating_sub(COLUMNS_SHOWN)),
        values: values.iter().take(COLUMNS_SHOWN).map(cell).collect(),
    })
}

fn cell(value: &Owned) -> CellView {
    let (kind, text, cut) = match value {
        Owned::Null => (CellKind::Null, String::new(), false),
        Owned::Absent => (CellKind::Absent, String::new(), false),
        // Em texto: o JavaScript perderia os algarismos de um inteiro grande.
        Owned::Int(number) => (CellKind::Integer, number.to_string(), false),
        Owned::Real(bits) => (CellKind::Real, f64::from_bits(*bits).to_string(), false),
        Owned::Text(bytes) => {
            // Cada carácter ocupa no máximo quatro bytes: não se converte o que não se mostra.
            let start = bytes.get(..TEXT_SHOWN * 4).unwrap_or(bytes);
            let text = String::from_utf8_lossy(start);
            let shown: String = text.chars().take(TEXT_SHOWN).collect();
            let cut = shown.len() < text.len() || start.len() < bytes.len();
            (CellKind::Text, shown, cut)
        }
        Owned::Blob(bytes) => {
            let start = bytes.iter().take(BLOB_SHOWN);
            let shown = start.map(|byte| format!("{byte:02x}")).collect();
            (CellKind::Blob, shown, bytes.len() > BLOB_SHOWN)
        }
    };
    let size = match value {
        Owned::Text(bytes) | Owned::Blob(bytes) => super::imports::count(bytes.len()),
        _ => 0,
    };
    CellView {
        kind,
        text,
        cut,
        size,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_shows_its_value_and_says_what_it_cut() {
        let text = |value: &str| cell(&Owned::Text(value.as_bytes().to_vec()));
        let short = text("Olá");
        assert_eq!((&*short.text, short.cut, short.size), ("Olá", false, 4));
        let exact = "ã".repeat(TEXT_SHOWN);
        assert!(!text(&exact).cut);
        for long in [exact + "x", "😀".repeat(TEXT_SHOWN + 1), "a".repeat(9_000)] {
            let shown = text(&long);
            assert!(shown.cut && long.starts_with(&shown.text));
            assert_eq!(shown.text.chars().count(), TEXT_SHOWN);
        }
        // Bytes que não são texto não escondem que ali há alguma coisa.
        assert_eq!(cell(&Owned::Text(vec![b'a', 0xff])).text, "a\u{fffd}");
        let blob = cell(&Owned::Blob(vec![0xab; 20]));
        assert_eq!(
            (blob.text, blob.cut, blob.size),
            ("ab".repeat(16), true, 20)
        );
        let big = cell(&Owned::Int(i64::MAX));
        assert_eq!(big.text, "9223372036854775807");
        assert_eq!(cell(&Owned::Real(0.1_f64.to_bits())).text, "0.1");
        assert_eq!(cell(&Owned::Absent).kind, CellKind::Absent);
    }
}
