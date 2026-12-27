//! Worker de aquisição: abre e lê os ficheiros de uma importação (ADR-022).
//!
//! Não tem chaves nem conhece o cofre. Recebe um pedido por ficheiro, envia os bytes em frames de
//! dados e responde no fim. Só abre para leitura: a origem nunca é alterada.

use std::{
    fs::{self, File, Metadata},
    io::{self, BufRead, BufReader, ErrorKind, Read, Write},
    process::{self, ExitCode},
    sync::mpsc,
    thread,
};

use protocol::{
    FrameKind, FramingError, ITEM_READ, ItemRead, MAX_MESSAGE, Message, Outcome, PlanItem,
    ReasonCode, Request, from_payload, read_frame, to_payload, unix_ms, write_frame,
};

/// Atende o broker pelo stdin e pelo stdout, até ele fechar o canal.
pub fn acquire() -> ExitCode {
    let Some(requests) = requests(&[ITEM_READ]) else {
        return ExitCode::FAILURE;
    };
    let mut output = io::stdout().lock();
    for request in requests {
        if serve(&request, &mut output).is_err() {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// Os pedidos do broker, que só podem ser destes tipos. O processo acaba quando ele fechar o canal.
pub(crate) fn requests(allowed: &'static [&str]) -> Option<mpsc::Receiver<Request>> {
    let (sender, requests) = mpsc::channel();
    // Noutra thread, para que a morte do broker também interrompa uma leitura presa num disco de
    // rede: sem isto o worker ficaria órfão.
    let reader = thread::Builder::new().spawn(move || {
        let mut input = BufReader::new(io::stdin());
        while let Some(request) = next_request(&mut input, allowed) {
            if sender.send(request).is_err() {
                break;
            }
        }
        process::exit(0);
    });
    reader.ok().map(|_| requests)
}

/// `None` se o broker fechou o canal ou se não cumpriu o contrato.
fn next_request(input: &mut impl BufRead, allowed: &[&str]) -> Option<Request> {
    let frame = read_frame(input).ok()??;
    match (frame.kind, Message::decode(&frame.payload)) {
        (FrameKind::Control, Ok(Message::Request(request)))
            if allowed.contains(&request.message_type.as_str()) =>
        {
            Some(request)
        }
        _ => None,
    }
}

fn serve(request: &Request, output: &mut impl Write) -> Result<(), FramingError> {
    let item: PlanItem =
        from_payload(request.payload.clone()).map_err(|_| FramingError::Unencodable)?;
    let failure = match send_file(&item, output) {
        Ok(()) => None,
        Err(Stop::Source(reason)) => Some(reason),
        Err(Stop::Channel(error)) => return Err(error),
    };
    let payload = to_payload(&ItemRead { failure }).map_err(|_| FramingError::Unencodable)?;
    let response = serde_json::to_vec(&request.respond(Outcome::Payload(payload)))
        .map_err(|_| FramingError::Unencodable)?;
    write_frame(output, FrameKind::Control, &response)
}

enum Stop {
    /// O ficheiro não se pôde ler por inteiro.
    Source(ReasonCode),
    /// O broker já não ouve.
    Channel(FramingError),
}

impl From<ReasonCode> for Stop {
    fn from(reason: ReasonCode) -> Self {
        Self::Source(reason)
    }
}

fn send_file(item: &PlanItem, output: &mut impl Write) -> Result<(), Stop> {
    // Antes de abrir: um link não se segue, e abrir um pipe com nome ficaria à espera de alguém.
    let found = fs::symlink_metadata(&item.path).map_err(|error| ReasonCode::from(&error))?;
    if !found.is_file() {
        return Err(ReasonCode::SourceNotAFile.into());
    }
    let mut file = File::open(&item.path).map_err(|error| ReasonCode::from(&error))?;
    let is_confirmed = |file: &File| -> Result<(), Stop> {
        let now = file.metadata().map_err(|error| ReasonCode::from(&error))?;
        if now.is_file()
            && now.len() == item.size_bytes
            && modified_at_ms(&now) == item.modified_at_ms
        {
            Ok(())
        } else {
            Err(ReasonCode::SourceChanged.into())
        }
    };
    is_confirmed(&file)?;
    let mut buffer = vec![0; MAX_MESSAGE];
    let mut total: u64 = 0;
    loop {
        let read = match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(ReasonCode::from(&error).into()),
        };
        total = total.saturating_add(read as u64);
        if total > item.size_bytes {
            return Err(ReasonCode::SourceChanged.into());
        }
        let bytes = buffer.get(..read).unwrap_or_default();
        write_frame(output, FrameKind::Data, bytes).map_err(Stop::Channel)?;
    }
    if total != item.size_bytes {
        return Err(ReasonCode::SourceChanged.into());
    }
    is_confirmed(&file)
}

/// Data de alteração, em milissegundos desde 1970. `None` se o sistema não a souber.
fn modified_at_ms(metadata: &Metadata) -> Option<i64> {
    unix_ms(metadata.modified().ok()?)
}

#[cfg(test)]
mod tests {
    use std::{
        path::Path,
        time::{Duration, UNIX_EPOCH},
    };

    use protocol::Id;
    use tempfile::TempDir;

    use super::*;

    fn item(path: &Path) -> PlanItem {
        let metadata = fs::metadata(path).unwrap();
        PlanItem {
            group_id: None,
            rejected: None,
            plan_item_id: Id::random(),
            path: path.to_str().unwrap().to_owned(),
            size_bytes: metadata.len(),
            modified_at_ms: modified_at_ms(&metadata),
        }
    }

    fn file(content: &[u8]) -> (TempDir, PlanItem) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("origem.bin");
        fs::write(&path, content).unwrap();
        let item = item(&path);
        (folder, item)
    }

    /// Os bytes enviados e o resultado.
    fn read(item: &PlanItem) -> (Vec<u8>, Option<ReasonCode>) {
        let mut output = Vec::new();
        let request = Request::new(
            ITEM_READ.to_owned().try_into().unwrap(),
            Id::random(),
            to_payload(item).unwrap(),
        );
        serve(&request, &mut output).unwrap();
        let mut input = &output[..];
        let mut content = Vec::new();
        loop {
            let frame = read_frame(&mut input).unwrap().unwrap();
            if frame.kind == FrameKind::Data {
                content.extend(frame.payload);
                continue;
            }
            assert!(input.is_empty());
            let Message::Response(response) = Message::decode(&frame.payload).unwrap() else {
                panic!("not a response");
            };
            assert_eq!(response.request_id, request.request_id);
            let Outcome::Payload(payload) = response.outcome else {
                panic!("not a payload");
            };
            return (content, from_payload::<ItemRead>(payload).unwrap().failure);
        }
    }

    #[test]
    fn a_file_is_sent_whole_and_stays_as_it_was() {
        for size in [0, 1, MAX_MESSAGE, 2 * MAX_MESSAGE + 7] {
            let content: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            let (_folder, item) = file(&content);
            let before = fs::metadata(&item.path).unwrap();
            assert_eq!(read(&item), (content.clone(), None));
            let after = fs::metadata(&item.path).unwrap();
            assert_eq!(fs::read(&item.path).unwrap(), content);
            assert_eq!(after.modified().unwrap(), before.modified().unwrap());
            assert_eq!(after.permissions(), before.permissions());
        }
    }

    #[test]
    fn a_file_that_is_not_the_confirmed_one_is_refused() {
        let changed = Some(ReasonCode::SourceChanged);
        let (_folder, item) = file(b"conteudo");
        for other in [
            PlanItem {
                size_bytes: 7,
                ..item.clone()
            },
            PlanItem {
                size_bytes: 9,
                ..item.clone()
            },
            PlanItem {
                modified_at_ms: None,
                ..item.clone()
            },
        ] {
            assert_eq!(read(&other), (Vec::new(), changed));
        }
        // O mesmo tamanho, escrito depois da confirmação.
        fs::write(&item.path, b"alterado").unwrap();
        let later = UNIX_EPOCH + Duration::from_secs(2_000_000_000);
        File::options()
            .write(true)
            .open(&item.path)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert_eq!(read(&item).1, changed);
        fs::remove_file(&item.path).unwrap();
        assert_eq!(read(&item).1, Some(ReasonCode::SourceNotFound));
    }

    /// O tamanho é o mesmo, mas o ficheiro foi tocado enquanto se lia.
    #[test]
    fn a_file_that_changes_while_it_is_read_is_refused() {
        struct Touch<'a>(&'a str);
        impl Write for Touch<'_> {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                let later = UNIX_EPOCH + Duration::from_secs(2_000_000_000);
                let file = File::options().write(true).open(self.0)?;
                file.set_modified(later)?;
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (_folder, item) = file(b"conteudo");
        let stopped = send_file(&item, &mut Touch(&item.path));
        let changed = Err(Stop::Source(ReasonCode::SourceChanged));
        assert!(
            matches!((stopped, changed), (Err(Stop::Source(a)), Err::<(), _>(Stop::Source(b))) if a == b)
        );
    }

    #[test]
    fn only_a_regular_file_is_opened() {
        let (folder, target) = file(b"conteudo");
        let not_a_file = Some(ReasonCode::SourceNotAFile);
        let directory = PlanItem {
            path: folder.path().to_str().unwrap().to_owned(),
            ..target.clone()
        };
        assert_eq!(read(&directory).1, not_a_file);
        #[cfg(unix)]
        {
            let link = folder.path().join("link");
            std::os::unix::fs::symlink(&target.path, &link).unwrap();
            let link = PlanItem {
                path: link.to_str().unwrap().to_owned(),
                ..target
            };
            assert_eq!(read(&link), (Vec::new(), not_a_file));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_without_permission_says_so() {
        use std::os::unix::fs::PermissionsExt;
        let (_folder, item) = file(b"conteudo");
        fs::set_permissions(&item.path, fs::Permissions::from_mode(0o000)).unwrap();
        // Quem corre como root lê tudo.
        if File::open(&item.path).is_err() {
            assert_eq!(read(&item).1, Some(ReasonCode::PermissionDenied));
        }
    }
}
