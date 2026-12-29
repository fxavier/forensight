//! O resumo de muitas imagens, no worker: o módulo corre uma vez por imagem, com memória nova. Uma feita para o fazer
//! falhar, ou para gastar tudo, só se estraga a si própria.

use std::{
    io::Write,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use parser_sqlite::{Meta, Origin, Sink as _, Summary, Table, Value, Warn, wire::Encoder};
use wasm_host::{Compiled, Limits, Sources, Stop};

use crate::parse::Channel;

/// A fonte em que o módulo das imagens espera a que é para resumir. Na primeira, converte-a.
pub(crate) const PLACE: usize = 1;

/// O que ocupa a linha de uma imagem, com folga, e o cabeçalho com o fim.
const ROW: u64 = 256;
const REST: u64 = 64 << 10;

/// De todas: o worker tem para cada uma [`Limits::for_likeness`].
pub(crate) fn limits(count: usize) -> Limits {
    let each = Limits::for_likeness();
    let times = u32::try_from(count).unwrap_or(u32::MAX).max(1);
    Limits {
        instructions: each.instructions.saturating_mul(times.into()),
        time: each.time.checked_mul(times).unwrap_or(Duration::MAX),
        output: ROW.saturating_mul(times.into()).saturating_add(REST),
        ..each
    }
}

/// O que o módulo disse, ou porque não chegou ao fim.
fn answer(ran: Result<(), Stop>, said: &[u8], skipped: bool) -> (&'static str, Option<u64>) {
    // O que se leu a menos não é culpa da imagem.
    if skipped {
        return ("UNREADABLE", None);
    }
    match ran {
        Err(Stop::Memory) => ("TOO_LARGE", None),
        Err(_) => ("FAILED", None),
        Ok(()) => match said {
            [1] => ("UNSUPPORTED", None),
            [2] => ("DAMAGED", None),
            [3] => ("TOO_LARGE", None),
            [4] => ("FLAT", None),
            said => match <[u8; 8]>::try_from(said) {
                Ok(hash) => ("READ", Some(u64::from_be_bytes(hash))),
                Err(_) => ("FAILED", None),
            },
        },
    }
}

/// Resume cada uma das `sources`, e entrega a linha dela antes de passar à seguinte: se alguém parar, o que está feito
/// fica.
pub(crate) fn run(
    channel: &Arc<Mutex<Channel<impl Write + Send + 'static>>>,
    module: &Compiled,
    sources: Sources,
) -> Result<(), Stop> {
    let mut open = true;
    let mut encoder = Encoder::new(|block: &[u8]| {
        let mut channel = channel.lock().unwrap_or_else(PoisonError::into_inner);
        open = open && channel.send(block).is_some();
    });
    encoder.table(Table {
        name: "likeness",
        previous: false,
        columns: Some(&mut ["image", "state", "hash"].iter().copied()),
    });
    let mut summary = Summary::default();
    for (number, source) in (1_u32..).zip(sources.into_iter().skip(PLACE)) {
        channel
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .skipped = false;
        let said = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&said);
        let one = std::iter::repeat_with(|| None).take(PLACE).chain([source]);
        let ran = module.run(
            one.collect(),
            Limits::for_likeness(),
            Box::new(move |block: &[u8]| {
                let mut heard = heard.lock().unwrap_or_else(PoisonError::into_inner);
                heard.extend_from_slice(block);
                true
            }),
        );
        // O broker já não responde.
        if matches!(ran, Err(Stop::SourceLost | Stop::Closed)) {
            return Err(Stop::Closed);
        }
        let skipped = channel
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .skipped;
        let said = said.lock().unwrap_or_else(PoisonError::into_inner);
        let (state, hash) = answer(ran, &said, skipped);
        if state == "UNREADABLE" {
            summary.warnings += 1;
            encoder.warn(Warn::ImageUnreadable, Some(0), number, 0);
        }
        summary.rows += 1;
        let meta = Meta {
            origin: Origin::Live,
            table: Some(0),
            rowid: Some(number.into()),
            page: number,
            offset: 0,
            truncated: false,
            version: None,
        };
        let values = [
            Value::Int(number.into()),
            Value::Text(state.as_bytes().into()),
            // Os mesmos 64 bits: a base só tem inteiros com sinal.
            hash.map_or(Value::Null, |hash| Value::Int(hash.cast_signed())),
        ];
        encoder.row(&meta, &mut values.into_iter());
        encoder.finish();
    }
    encoder.end(&summary);
    drop(encoder);
    if open { Ok(()) } else { Err(Stop::Closed) }
}

#[cfg(test)]
mod tests {
    use std::{io::Cursor, sync::mpsc};

    use parser_sqlite::wire::{Decoder, Event, Owned};
    use protocol::{Frame, FrameKind, read_frame};

    use super::*;
    use crate::parse::Remote;

    fn photo() -> Vec<u8> {
        let image = image::RgbImage::from_fn(90, 80, |x, y| {
            image::Rgb([(x / 10 * (y / 10) * 37 % 251) as u8; 3])
        });
        let mut bytes = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new(&mut bytes);
        encoder.encode_image(&image).unwrap();
        bytes
    }

    /// SIM-001: a que não se lê, a que não é uma imagem e a que não cabe não mudam o resumo das outras, e cada
    /// linha sai logo.
    #[test]
    fn a_bad_image_only_spoils_itself() {
        // Um PNG que diz ter mais pontos do que se aceita, com o CRC certo.
        let mut huge = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\x01\0\0\0\x01\0\0\x08\x02\0\0\0".to_vec();
        huge.extend_from_slice(&[0x5f, 0x0d, 0x3b, 0x5c]);
        huge.resize(200, 0);
        let given = [photo(), vec![7; 300], Vec::new(), huge, photo()];
        let (sender, frames) = mpsc::channel();
        for payload in given.clone() {
            let kind = FrameKind::Data;
            sender.send(Frame { kind, payload }).unwrap();
        }
        let mut own = Channel::new(frames, Vec::new());
        own.cached = 4;
        let channel = Arc::new(Mutex::new(own));
        let sources = given.iter().enumerate().map(|(source, bytes)| {
            let size = (bytes.len() as u64).max(300);
            let size = if bytes.is_empty() {
                size
            } else {
                bytes.len() as u64
            };
            let channel = Arc::clone(&channel);
            Some(Box::new(Remote {
                channel,
                source,
                size,
            }) as Box<dyn wasm_host::Source + Send>)
        });
        let sources = std::iter::once(None).chain(sources).collect();
        let module = Compiled::new(wasm_host::IMAGE).unwrap();
        assert_eq!(run(&channel, &module, sources), Ok(()));

        let output = Cursor::new(channel.lock().unwrap().output.clone());
        let mut output = std::io::BufReader::new(output);
        let mut decoder = Decoder::default();
        let (mut rows, mut warned, mut blocks) = (Vec::new(), Vec::new(), 0);
        while let Ok(Some(frame)) = read_frame(&mut output) {
            if frame.kind != FrameKind::Data {
                continue;
            }
            blocks += 1;
            let decoded = decoder.decode(&frame.payload[1..], |_, event| match event {
                Event::Row { values, .. } => rows.push(values),
                Event::Warn { page, .. } => warned.push(page),
                _ => {}
            });
            decoded.unwrap();
        }
        assert!(decoder.ended());
        assert!(blocks > given.len());
        assert_eq!(warned, [3]);
        let states: Vec<_> = rows.iter().map(|row| row[1].clone()).collect();
        let text = |text: &str| Owned::Text(text.into());
        assert_eq!(states[0], text("READ"));
        assert_eq!(states[1], text("UNSUPPORTED"));
        assert_eq!(states[2], text("UNREADABLE"));
        assert_ne!(states[3], text("READ"));
        assert_eq!(rows[0][1..], rows[4][1..]);
        assert_eq!(rows[4][0], Owned::Int(5));
        assert_eq!([&rows[1][2], &rows[2][2], &rows[3][2]], [&Owned::Null; 3]);
    }

    /// Só há resumo quando o módulo chegou ao fim com 8 bytes, e leu a imagem toda.
    #[test]
    fn only_a_whole_answer_is_a_hash() {
        let hash = [1, 2, 3, 4, 5, 6, 7, 8];
        for (ran, said, skipped, state) in [
            (Ok(()), &hash[..], false, "READ"),
            (Ok(()), &hash, true, "UNREADABLE"),
            (Ok(()), &hash[..7], false, "FAILED"),
            (Ok(()), &[], false, "FAILED"),
            (Ok(()), &[9], false, "FAILED"),
            (Ok(()), &[1], false, "UNSUPPORTED"),
            (Ok(()), &[2], false, "DAMAGED"),
            (Ok(()), &[3], false, "TOO_LARGE"),
            (Ok(()), &[4], false, "FLAT"),
            (Err(Stop::Memory), &hash, false, "TOO_LARGE"),
            (Err(Stop::Crashed), &hash, false, "FAILED"),
            (Err(Stop::Time), &[], false, "FAILED"),
        ] {
            let found = answer(ran, said, skipped);
            assert_eq!(found.0, state, "{said:?} {ran:?}");
            assert_eq!(found.1.is_some(), state == "READ");
        }
        assert_eq!(answer(Ok(()), &hash, false).1, Some(0x0102_0304_0506_0708));
    }

    /// O tempo é por imagem, e o broker espera por todas.
    #[test]
    fn the_limits_grow_with_the_images() {
        assert_eq!(limits(1).time, Limits::for_likeness().time);
        assert_eq!(limits(3).time, Limits::for_likeness().time * 3);
        assert!(limits(1_000).output >= 1_000 * ROW);
        assert!(limits(usize::MAX).time >= limits(1_000).time);
    }
}
