//! Análise de um objeto selado: o worker, que corre o parser, e o broker, que lhe dá os bytes.
//!
//! O worker não tem chaves nem conhece o cofre. Pede cada segmento pelo número, e recebe-o já
//! decifrado e autenticado. O que ele devolve não é de confiança: leu bytes hostis.

use std::{
    collections::{HashMap, HashSet},
    io::{self, BufReader, ErrorKind, Write},
    process::{self, Child, ExitCode},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use protocol::{
    Frame, FrameKind, Id, Message, MessageType, OUTPUT_PART, Outcome, PARSE_RUN, ParseRan,
    ParseStop, Parser, ReadSegmentRequest, Request, RunParseRequest, SEGMENT, SEGMENT_READ,
    Sha256Hex, from_payload, read_frame, to_payload, write_frame,
};
use vault::VaultError;
use wasm_host::{Compiled, Limits, ReadFailure, Source, Sources, Stop};
use zeroize::Zeroizing;

use crate::{
    backup::Input,
    ingest::{Worker, report},
    likeness,
};

/// Segmentos que o worker guarda: uma base até 64 MiB lê-se uma só vez. De muitos ficheiros só se lê o
/// princípio e o fim, ou uma parte a seguir à outra, e de cada um por sua vez: guardar os anteriores só gastava memória.
const fn cached(parser: Parser) -> usize {
    match parser {
        Parser::Signature | Parser::Documents | Parser::Likeness => 4,
        _ => 64,
    }
}

/// De quanto em quanto tempo se vê se alguém mandou parar.
const POLL: Duration = Duration::from_millis(50);

/// O módulo de cada parser, e a sua identidade (`PROC-001`).
const fn module(parser: Parser) -> &'static [u8] {
    match parser {
        Parser::Sqlite => wasm_host::SQLITE,
        Parser::Plist | Parser::Json | Parser::Xml | Parser::Content => wasm_host::STRUCTURED_TEXT,
        Parser::Exif => wasm_host::EXIF,
        Parser::Image | Parser::Likeness => wasm_host::IMAGE,
        Parser::Signature => wasm_host::SIGNATURE,
        Parser::Documents => wasm_host::DOCUMENTS,
    }
}

pub(crate) fn module_hash(parser: Parser) -> Sha256Hex {
    Sha256Hex::of(module(parser))
}

/// Tudo o que um worker pode enviar, com folga para a marca de cada frame.
fn limits(parser: Parser, sizes: &[Option<u64>]) -> Limits {
    match parser {
        Parser::Image => Limits::for_image(),
        Parser::Signature => Limits::for_files(sizes.len() as u64),
        Parser::Documents => Limits::for_documents(sizes.len() as u64),
        Parser::Likeness => likeness::limits(sizes.len()),
        _ => Limits::for_input(sizes.iter().flatten().copied().fold(0, u64::saturating_add)),
    }
}

// ---- Worker ----

/// Atende os pedidos do broker, pelo stdin e pelo stdout, até ele fechar o canal. Só para as imagens é que
/// ele faz mais do que um.
pub fn parse() -> ExitCode {
    let (sender, frames) = mpsc::channel();
    // Noutra thread: se o broker morrer enquanto o parser trabalha, o canal fecha-se e isto acaba.
    let reader = thread::Builder::new().spawn(move || {
        let mut input = BufReader::new(io::stdin());
        while let Ok(Some(frame)) = read_frame(&mut input) {
            if sender.send(frame).is_err() {
                break;
            }
        }
        process::exit(0);
    });
    if reader.is_err() {
        return ExitCode::FAILURE;
    }
    work(frames, io::stdout());
    ExitCode::FAILURE
}

/// O canal com o broker, usado pelas fontes e pela saída, uma de cada vez.
pub(crate) struct Channel<W> {
    frames: mpsc::Receiver<Frame>,
    pub(crate) output: W,
    /// Os segmentos usados há menos tempo, com a vez em que o foram.
    cache: HashMap<(usize, u32), (u64, Vec<u8>)>,
    /// Quantos se guardam.
    pub(crate) cached: usize,
    turn: u64,
    /// Um segmento não se conseguiu ler: não é culpa do ficheiro.
    pub(crate) skipped: bool,
}

impl<W: Write> Channel<W> {
    pub(crate) fn new(frames: mpsc::Receiver<Frame>, output: W) -> Self {
        Self {
            frames,
            output,
            cache: HashMap::new(),
            cached: 0,
            turn: 0,
            skipped: false,
        }
    }

    fn segment(&mut self, source: usize, index: u32) -> Option<&[u8]> {
        self.turn = self.turn.wrapping_add(1);
        let key = (source, index);
        if !self.cache.contains_key(&key) {
            let request = request(SEGMENT_READ, &ReadSegmentRequest { source, index })?;
            let bytes = serde_json::to_vec(&request).ok()?;
            write_frame(&mut self.output, FrameKind::Control, &bytes).ok()?;
            let frame = self.frames.recv().ok()?;
            if frame.kind != FrameKind::Data {
                return None;
            }
            if self.cache.len() >= self.cached {
                let oldest = self.cache.iter().min_by_key(|(_, (turn, _))| *turn);
                let oldest = oldest.map(|(key, _)| *key)?;
                self.cache.remove(&oldest);
            }
            self.cache.insert(key, (0, frame.payload));
        }
        let (turn, bytes) = self.cache.get_mut(&key)?;
        *turn = self.turn;
        Some(bytes)
    }

    /// Um bloco, em frames que cabem num evento. O primeiro byte diz se continua.
    pub(crate) fn send(&mut self, block: &[u8]) -> Option<()> {
        let mut parts = block.chunks(OUTPUT_PART).peekable();
        while let Some(part) = parts.next() {
            let more = u8::from(parts.peek().is_some());
            let frame = [&[more], part].concat();
            write_frame(&mut self.output, FrameKind::Data, &frame).ok()?;
        }
        Some(())
    }
}

pub(crate) struct Remote<W> {
    pub(crate) channel: Arc<Mutex<Channel<W>>>,
    pub(crate) source: usize,
    pub(crate) size: u64,
}

impl<W: Write> Source for Remote<W> {
    fn size(&self) -> u64 {
        self.size
    }

    fn read(&mut self, mut offset: u64, mut buffer: &mut [u8]) -> Result<(), ReadFailure> {
        let mut channel = self.channel.lock().unwrap_or_else(PoisonError::into_inner);
        while !buffer.is_empty() {
            let index = u32::try_from(offset / SEGMENT).map_err(|_| ReadFailure::Lost)?;
            let within = usize::try_from(offset % SEGMENT).map_err(|_| ReadFailure::Lost)?;
            let segment = channel
                .segment(self.source, index)
                .ok_or(ReadFailure::Lost)?;
            // Vazio, o broker não o conseguiu ler, e quer que se continue.
            if segment.is_empty() {
                channel.skipped = true;
                return Err(ReadFailure::Skipped);
            }
            // Um segmento mais curto do que o tamanho prometia não pode dar uma volta sem fim.
            let from = segment.get(within..).filter(|from| !from.is_empty());
            let from = from.ok_or(ReadFailure::Lost)?;
            let length = from.len().min(buffer.len());
            let (now, later) = buffer.split_at_mut(length);
            now.copy_from_slice(from.get(..length).ok_or(ReadFailure::Lost)?);
            buffer = later;
            offset = offset.saturating_add(length as u64);
        }
        Ok(())
    }
}

/// Só acaba se o broker não cumprir o contrato: quando ele fecha o canal, acaba o processo.
fn work(frames: mpsc::Receiver<Frame>, output: impl Write + Send + 'static) {
    let channel = Arc::new(Mutex::new(Channel::new(frames, output)));
    let mut compiled = None;
    while serve(&channel, &mut compiled).is_some() {}
}

fn serve(
    channel: &Arc<Mutex<Channel<impl Write + Send + 'static>>>,
    compiled: &mut Option<(Parser, Compiled)>,
) -> Option<()> {
    let first = {
        let mut channel = channel.lock().unwrap_or_else(PoisonError::into_inner);
        // Os segmentos eram dos ficheiros do pedido anterior.
        channel.cache.clear();
        channel.frames.recv().ok()?
    };
    let Ok(Message::Request(request)) = Message::decode(&first.payload) else {
        return None;
    };
    if first.kind != FrameKind::Control || request.message_type.as_str() != PARSE_RUN {
        return None;
    }
    let run: RunParseRequest = from_payload(request.payload.clone()).ok()?;
    channel
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .cached = cached(run.parser);
    // O módulo que lê texto sabe o que o ficheiro é pelo lugar em que vem.
    let place = match run.parser {
        Parser::Json => 1,
        Parser::Xml => 2,
        Parser::Content => 3,
        Parser::Sqlite
        | Parser::Plist
        | Parser::Exif
        | Parser::Image
        | Parser::Signature
        | Parser::Documents => 0,
        Parser::Likeness => likeness::PLACE,
    };
    let given = run.sizes.iter().enumerate().map(|(source, size)| {
        size.map(|size| -> Box<dyn Source + Send> {
            Box::new(Remote {
                channel: Arc::clone(channel),
                source,
                size,
            })
        })
    });
    let sources: Sources = std::iter::repeat_with(|| None)
        .take(place)
        .chain(given)
        .collect();
    let blocks = Arc::clone(channel);
    let send = move |block: &[u8]| {
        let mut channel = blocks.lock().unwrap_or_else(PoisonError::into_inner);
        channel.send(block).is_some()
    };
    if compiled.as_ref().is_none_or(|(of, _)| *of != run.parser) {
        *compiled = Some((run.parser, Compiled::new(module(run.parser)).ok()?));
    }
    let (_, module) = compiled.as_ref()?;
    let ran = if run.parser == Parser::Likeness {
        likeness::run(channel, module, sources)
    } else {
        module.run(sources, limits(run.parser, &run.sizes), Box::new(send))
    };
    let stop = match ran {
        Ok(()) => None,
        Err(Stop::Crashed) => Some(ParseStop::Crashed),
        Err(Stop::Memory) => Some(ParseStop::Memory),
        Err(Stop::Instructions) => Some(ParseStop::Instructions),
        Err(Stop::Time) => Some(ParseStop::Time),
        Err(Stop::Output) => Some(ParseStop::Output),
        // O broker já não ouve, ou não deu o que se pediu: não há a quem responder.
        Err(Stop::SourceLost | Stop::Closed) => return None,
    };
    let payload = to_payload(&ParseRan { stop }).ok()?;
    let response = serde_json::to_vec(&request.respond(Outcome::Payload(payload))).ok()?;
    let mut channel = channel.lock().unwrap_or_else(PoisonError::into_inner);
    write_frame(&mut channel.output, FrameKind::Control, &response).ok()
}

fn request(message_type: &str, payload: &impl serde::Serialize) -> Option<Request> {
    Some(Request::new(
        MessageType::try_from(message_type.to_owned()).ok()?,
        Id::random(),
        to_payload(payload).ok()?,
    ))
}

// ---- Broker ----

/// Corre o parser num processo novo sobre `sources`. `output` recebe cada pedaço da saída e se ele
/// continua no seguinte; `progress`, os bytes que o parser já leu, sem contar duas vezes os mesmos.
/// Devolve porque parou, ou `None` se chegou ao fim.
pub(crate) fn analyse(
    parser: Parser,
    sources: &mut [Option<Input>],
    cancelled: &AtomicBool,
    output: &mut dyn FnMut(bool, &[u8]) -> Option<()>,
    progress: &mut dyn FnMut(u64),
) -> Option<ParseStop> {
    let sizes: Vec<_> = sources
        .iter()
        .map(|source| source.as_ref().map(Input::size))
        .collect();
    let mut seen = HashSet::new();
    let mut segment = |source: usize, index| {
        let input = sources.get_mut(source).and_then(Option::as_mut);
        let segment = input.ok_or(ParseStop::WorkerFailed)?.segment(index);
        let segment = segment.map_err(lost)?;
        if seen.insert((source, index)) {
            progress(segment.len() as u64);
        }
        Ok(segment)
    };
    analyse_with(parser, &sizes, cancelled, output, &mut segment)
}

/// Um segmento de uma fonte. Vazio se não se conseguiu ler, mas se pode continuar sem ele.
type Segments<'a> = dyn FnMut(usize, u32) -> Result<Zeroizing<Vec<u8>>, ParseStop> + 'a;

/// O mesmo, com quem sabe ir buscar cada segmento. Só lhe pede os que cabem em `sizes`.
pub(crate) fn analyse_with(
    parser: Parser,
    sizes: &[Option<u64>],
    cancelled: &AtomicBool,
    output: &mut dyn FnMut(bool, &[u8]) -> Option<()>,
    segment: &mut Segments<'_>,
) -> Option<ParseStop> {
    let Ok(mut worker) = Worker::start("parse") else {
        return Some(ParseStop::WorkerFailed);
    };
    // O limite é do worker, e não conta as esperas. Isto só acaba com um que já não o cumpra.
    let patience = limits(parser, sizes).time.saturating_mul(4);
    supervise(
        &mut worker,
        parser,
        sizes,
        patience,
        cancelled,
        output,
        segment,
    )
}

/// Um pedido a um worker, que morre se for cancelado ou se demorar mais do que `patience`.
pub(crate) fn supervise(
    worker: &mut Worker,
    parser: Parser,
    sizes: &[Option<u64>],
    patience: Duration,
    cancelled: &AtomicBool,
    output: &mut dyn FnMut(bool, &[u8]) -> Option<()>,
    segment: &mut Segments<'_>,
) -> Option<ParseStop> {
    let Worker {
        child,
        input,
        output: frames,
    } = worker;
    let done = AtomicBool::new(false);
    let expired = AtomicBool::new(false);
    let result = thread::scope(|scope| {
        // Um parser num ciclo não envia nada: só se pára por fora.
        let watch = thread::Builder::new();
        let watching = watch.spawn_scoped(scope, || {
            kill_when(child, cancelled, &done, patience, &expired);
        });
        let result = match &watching {
            Ok(_) => converse(parser, sizes, input, frames, output, segment),
            Err(_) => Err(ParseStop::WorkerFailed),
        };
        done.store(true, Ordering::Release);
        // Para não esperar pelo resto da vez dele: são centenas de imagens.
        if let Ok(watching) = &watching {
            watching.thread().unpark();
        }
        result
    });
    match result {
        // Pode ter acabado antes de o pedido chegar: então está completa.
        Err(ParseStop::WorkerFailed) if cancelled.load(Ordering::Acquire) => {
            Some(ParseStop::Cancelled)
        }
        Err(ParseStop::WorkerFailed) if expired.load(Ordering::Acquire) => Some(ParseStop::Time),
        Ok(stop) => stop,
        Err(stop) => Some(stop),
    }
}

fn kill_when(
    child: &mut Child,
    cancelled: &AtomicBool,
    done: &AtomicBool,
    patience: Duration,
    expired: &AtomicBool,
) {
    // Somam-se as esperas: no Windows, o relógio também conta o tempo em que o computador dormiu.
    let mut waited = Duration::ZERO;
    while !done.load(Ordering::Acquire) {
        let late = waited > patience;
        if late || cancelled.load(Ordering::Acquire) {
            expired.store(late, Ordering::Release);
            let _ = child.kill();
            return;
        }
        thread::park_timeout(POLL);
        waited += POLL;
    }
}

fn converse(
    parser: Parser,
    sizes: &[Option<u64>],
    input: &mut impl Write,
    frames: &mut impl io::BufRead,
    output: &mut dyn FnMut(bool, &[u8]) -> Option<()>,
    segment: &mut Segments<'_>,
) -> Result<Option<ParseStop>, ParseStop> {
    let failed = ParseStop::WorkerFailed;
    let mut allowed = limits(parser, sizes).output;
    let sizes = sizes.to_vec();
    let run = request(
        PARSE_RUN,
        &RunParseRequest {
            parser,
            sizes: sizes.clone(),
        },
    );
    let run = run.ok_or(failed)?;
    let bytes = serde_json::to_vec(&run).map_err(|_| failed)?;
    write_frame(input, FrameKind::Control, &bytes).map_err(|_| failed)?;
    loop {
        let frame = read_frame(frames).map_err(|_| failed)?.ok_or(failed)?;
        if frame.kind == FrameKind::Data {
            let (more, part) = match frame.payload.split_first() {
                Some((more @ (0 | 1), part)) if !part.is_empty() && part.len() <= OUTPUT_PART => {
                    (*more == 1, part)
                }
                _ => return Err(failed),
            };
            // O limite é do worker; aqui só se impede que um comprometido encha o disco.
            allowed = allowed.checked_sub(part.len() as u64).ok_or(failed)?;
            // Sem quem ouça, o processo está a acabar.
            output(more, part).ok_or(failed)?;
            continue;
        }
        match Message::decode(&frame.payload) {
            Ok(Message::Request(request)) if request.message_type.as_str() == SEGMENT_READ => {
                let ReadSegmentRequest { source, index } =
                    from_payload(request.payload).map_err(|_| failed)?;
                let size = sizes.get(source).copied().flatten().ok_or(failed)?;
                // Pedir o que não existe é falta do worker, e não do objeto.
                if u64::from(index).saturating_mul(SEGMENT) >= size {
                    return Err(failed);
                }
                let segment = segment(source, index)?;
                write_frame(input, FrameKind::Data, &segment).map_err(|_| failed)?;
            }
            Ok(Message::Response(response)) if response.request_id == run.request_id => {
                let Outcome::Payload(payload) = response.outcome else {
                    return Err(failed);
                };
                let ParseRan { stop } = from_payload(payload).map_err(|_| failed)?;
                return match stop {
                    None
                    | Some(
                        ParseStop::Crashed
                        | ParseStop::Memory
                        | ParseStop::Instructions
                        | ParseStop::Time
                        | ParseStop::Output,
                    ) => Ok(stop),
                    // Do objeto e do cancelamento sabe o broker.
                    _ => Err(failed),
                };
            }
            _ => return Err(failed),
        }
    }
}

/// O que se diz de um objeto que o cofre não consegue ler.
pub(crate) fn lost(error: VaultError) -> ParseStop {
    match error {
        VaultError::Integrity => ParseStop::Altered,
        VaultError::Io(error) if error.kind() == ErrorKind::NotFound => ParseStop::Missing,
        error => {
            report(&error);
            ParseStop::Unreadable
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Read};

    use super::*;

    /// O que o broker conclui de um worker que envia isto, e quanta saída deixou passar.
    fn heard(frames: impl Read) -> (Result<Option<ParseStop>, ParseStop>, u64) {
        let mut passed = 0;
        let result = converse(
            Parser::Sqlite,
            &[None, None],
            &mut io::sink(),
            &mut BufReader::new(frames),
            &mut |_, part| {
                passed += part.len() as u64;
                Some(())
            },
            &mut |_, _| panic!("nothing to read"),
        );
        (result, passed)
    }

    fn frame(kind: FrameKind, payload: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, kind, payload).unwrap();
        bytes
    }

    #[test]
    fn a_worker_outside_the_contract_is_not_believed() {
        let control =
            |request: Request| frame(FrameKind::Control, &serde_json::to_vec(&request).unwrap());
        let read = |source, index| {
            control(request(SEGMENT_READ, &ReadSegmentRequest { source, index }).unwrap())
        };
        // Uma resposta certa, a um pedido que não é este.
        let other = request(PARSE_RUN, &ParseRan { stop: None }).unwrap();
        let ran = to_payload(&ParseRan { stop: None }).unwrap();
        let ran = serde_json::to_vec(&other.respond(Outcome::Payload(ran))).unwrap();
        for (name, bytes) in [
            ("silence", vec![]),
            ("garbage", vec![0xff; 64]),
            ("no mark", frame(FrameKind::Data, &[])),
            ("no content", frame(FrameKind::Data, &[0])),
            ("bad mark", frame(FrameKind::Data, &[2, 1])),
            ("too big", frame(FrameKind::Data, &vec![1; OUTPUT_PART + 2])),
            ("not json", frame(FrameKind::Control, b"{")),
            ("no such source", read(1, 0)),
            ("beyond the sources", read(usize::MAX, 0)),
            (
                "another request",
                control(request("parse.start", &ParseRan { stop: None }).unwrap()),
            ),
            ("another answer", frame(FrameKind::Control, &ran)),
        ] {
            let (result, passed) = heard(Cursor::new(bytes));
            assert_eq!(
                (result, passed),
                (Err(ParseStop::WorkerFailed), 0),
                "{name}"
            );
        }
        // O que veio antes de falhar serviu.
        let (result, passed) = heard(Cursor::new(frame(FrameKind::Data, &[0, 7, 7])));
        assert_eq!((result, passed), (Err(ParseStop::WorkerFailed), 2));
    }

    /// Um worker comprometido não enche o disco.
    #[test]
    fn output_without_end_is_cut() {
        struct Forever(Vec<u8>, usize);
        impl Read for Forever {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                let count = Read::read(&mut &self.0[self.1..], buffer)?;
                self.1 = (self.1 + count) % self.0.len();
                Ok(count)
            }
        }
        let part = frame(FrameKind::Data, &vec![1; OUTPUT_PART + 1]);
        let (result, passed) = heard(Forever(part, 0));
        assert_eq!(result, Err(ParseStop::WorkerFailed));
        assert_eq!(passed, limits(Parser::Sqlite, &[]).output);
    }

    /// Os limites de muitos ficheiros são por ficheiro: 500 GB de vídeos não dão tempo sem fim a um hostil.
    #[test]
    fn the_limits_of_many_files_do_not_grow_with_their_size() {
        let of = |size| limits(Parser::Signature, &[Some(size); 3]);
        assert_eq!(of(0), of(500 << 30));
        assert_eq!(of(0), Limits::for_files(3));
        assert_ne!(Limits::for_files(3), Limits::for_files(4));
        let of = |size| limits(Parser::Documents, &[Some(size); 3]);
        assert_eq!(of(0), of(500 << 30));
        assert_eq!(of(0), Limits::for_documents(3));
    }

    /// De milhares de ficheiros grandes, o worker só guarda os segmentos do que está a ler.
    #[test]
    fn segments_of_earlier_files_are_dropped() {
        let (sender, frames) = mpsc::channel();
        let mut channel = Channel::new(frames, Vec::new());
        channel.cached = cached(Parser::Signature);
        for file in 0..100 {
            for index in [0, 9] {
                let payload = vec![file as u8; 3];
                let kind = FrameKind::Data;
                sender.send(Frame { kind, payload }).unwrap();
                assert_eq!(channel.segment(file, index), Some(&[file as u8; 3][..]));
            }
            // O princípio ainda lá está: não havia outra resposta à espera.
            assert!(channel.segment(file, 0).is_some());
            assert!(channel.cache.len() <= 4);
        }
    }

    /// Um worker que deixou de obedecer não ocupa o broker para sempre.
    #[cfg(unix)]
    #[test]
    fn a_worker_that_never_ends_is_killed() {
        let mut child = std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap();
        let (cancelled, done) = (AtomicBool::new(false), AtomicBool::new(false));
        let expired = AtomicBool::new(false);
        kill_when(&mut child, &cancelled, &done, Duration::ZERO, &expired);
        assert!(expired.load(Ordering::Acquire));
        assert!(!child.wait().unwrap().success());
    }
}
