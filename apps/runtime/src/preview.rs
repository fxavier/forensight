//! Converter uma imagem selada, para a mostrar (ADR-025).
//!
//! Quem abre o ficheiro é o conversor, num processo sem chaves. Dele só se aceitam pontos de cor, contados;
//! o JPEG que segue para o ecrã é feito aqui.

use std::{
    io::Write,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use image::{ExtendedColorType, codecs::jpeg::JpegEncoder};
use protocol::{
    ErrorCode, Id, Outcome, ParseSource, ParseStop, Parser, PreviewFailure, PreviewImage,
    PreviewRequest, PreviewResponse, Request,
};
use vault::Vault;
use zeroize::Zeroizing;

use crate::{
    backup::CaseVault,
    broker::{Output, send},
    identity::reply,
    ingest::Worker,
    parse,
};

/// Quanto se espera por uma imagem, com tudo: menos do que a aplicação espera pela resposta.
const PATIENCE: Duration = Duration::from_secs(25);
/// O lado maior do que o conversor dá.
const SIDE: u32 = 1600;
/// Tenta-se com menos qualidade até caber numa mensagem.
const QUALITIES: [u8; 4] = [85, 60, 35, 15];

/// Uma imagem pedida, e a chave que a abre.
pub(crate) struct Order {
    /// O pedido, sem o conteúdo: só serve para lhe responder.
    pub request: Request,
    pub preview: PreviewRequest,
    pub key: Zeroizing<[u8; 32]>,
    /// O prazo da aplicação já conta desde aqui, e não desde que chega a vez.
    pub received: Instant,
}

/// As imagens de uma sessão, uma de cada vez, numa thread que responde quando acaba: entretanto, o broker
/// atende o resto.
///
/// Largá-lo pára a que estiver a meio, e só volta quando já não há processo nem chaves.
pub(crate) struct Previews {
    orders: Option<Sender<Order>>,
    cancelled: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Previews {
    pub(crate) fn start(
        output: Output<impl Write + Send + 'static>,
        vault: Vault,
    ) -> Result<Self, ErrorCode> {
        let (orders, received) = mpsc::channel::<Order>();
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut converter = Converter {
            vault,
            cancelled: Arc::clone(&cancelled),
            open: None,
        };
        let thread = thread::Builder::new().name("previews".to_owned());
        let thread = thread.spawn(move || {
            for order in received {
                let answer = converter.answer(&order);
                let response = match answer {
                    Ok(payload) => order.request.respond(Outcome::Payload(payload)),
                    Err(code) => order.request.fail(code),
                };
                // Falha se a aplicação já não está: o ciclo do broker dá por isso.
                let _ = send(&output, &response);
            }
        });
        Ok(Self {
            orders: Some(orders),
            cancelled,
            thread: Some(thread.map_err(|_| ErrorCode::InternalError)?),
        })
    }

    pub(crate) fn convert(&self, order: Order) -> Result<(), ErrorCode> {
        let orders = self.orders.as_ref().ok_or(ErrorCode::InternalError)?;
        orders.send(order).map_err(|_| ErrorCode::InternalError)
    }
}

impl Drop for Previews {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        self.orders = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Converter {
    vault: Vault,
    cancelled: Arc<AtomicBool>,
    /// O processo que converte, aberto entre uma imagem e a seguinte do mesmo caso: arrancá-lo demora mais
    /// do que converter.
    open: Option<(Id, Worker)>,
}

impl Converter {
    fn answer(&mut self, order: &Order) -> Result<protocol::Payload, ErrorCode> {
        let vault = CaseVault {
            vault: &self.vault.clone(),
            case_id: order.preview.case_id,
            key: &order.key,
        };
        let converted = self.convert(&vault, &order.preview.source, order.received);
        // A sessão em que se pediu acabou: já não há a quem mostrar.
        if self.cancelled.load(Ordering::Acquire) {
            return Err(ErrorCode::NotAuthenticated);
        }
        let (image, failure) = match converted {
            Ok(image) => (Some(image), None),
            Err(failure) => (None, Some(failure)),
        };
        reply(&PreviewResponse { image, failure })
    }

    fn convert(
        &mut self,
        vault: &CaseVault<'_>,
        source: &ParseSource,
        received: Instant,
    ) -> Result<PreviewImage, PreviewFailure> {
        let left = || PATIENCE.saturating_sub(received.elapsed());
        let open = self.open.take().filter(|(case, _)| *case == vault.case_id);
        let again = open.is_some();
        let result = self.once(vault, source, open.map(|(_, worker)| worker), left());
        // O que estava aberto pode ter morrido entretanto, sem culpa desta imagem.
        if again && result == Err(PreviewFailure::Failed) {
            return self.once(vault, source, None, left());
        }
        result
    }

    fn once(
        &mut self,
        vault: &CaseVault<'_>,
        source: &ParseSource,
        worker: Option<Worker>,
        patience: Duration,
    ) -> Result<PreviewImage, PreviewFailure> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(PreviewFailure::Failed);
        }
        let mut input = vault.open(source)?;
        let sizes = [Some(input.size())];
        let mut worker = match worker {
            Some(worker) => worker,
            None => Worker::start("parse").map_err(|_| PreviewFailure::Failed)?,
        };
        let mut pixels = Vec::new();
        let stop = parse::supervise(
            &mut worker,
            Parser::Image,
            &sizes,
            patience,
            &self.cancelled,
            &mut |_, part| {
                pixels.extend_from_slice(part);
                Some(())
            },
            &mut |source, index| match source {
                0 => input.segment(index).map_err(parse::lost),
                _ => Err(ParseStop::WorkerFailed),
            },
        );
        // Depois de uma falha já não serve: larga-se, e morre.
        if let Some(stop) = stop {
            return Err(stop.into());
        }
        let image = encode(&pixels)?;
        self.open = Some((vault.case_id, worker));
        image
    }
}

/// O que o conversor disse. `Err` por fora se não é o que ele pode dizer; por dentro, se não há imagem.
fn encode(output: &[u8]) -> Result<Result<PreviewImage, PreviewFailure>, PreviewFailure> {
    let failed = PreviewFailure::Failed;
    match output {
        [1] => return Ok(Err(PreviewFailure::UnknownFormat)),
        [2] => return Ok(Err(PreviewFailure::Damaged)),
        [3] => return Ok(Err(PreviewFailure::TooLarge)),
        _ => {}
    }
    let (sizes, pixels) = output.split_first_chunk::<16>().ok_or(failed)?;
    let (sizes, _) = sizes.as_chunks::<4>();
    let &[width, height, across, down] = sizes else {
        return Err(failed);
    };
    let [width, height, across, down] = [width, height, across, down].map(u32::from_le_bytes);
    // Primeiro os lados: com outros, a conta não cabia num inteiro, e o broker caía.
    let sides = 1..=SIDE;
    if !sides.contains(&across) || !sides.contains(&down) {
        return Err(failed);
    }
    if pixels.len() as u64 != u64::from(across) * u64::from(down) * 3 {
        return Err(failed);
    }
    for quality in QUALITIES {
        let mut jpeg = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut jpeg, quality);
        let encoded = encoder.encode(pixels, across, down, ExtendedColorType::Rgb8);
        encoded.map_err(|_| failed)?;
        if jpeg.len() <= PreviewImage::MAX_JPEG {
            return Ok(Ok(PreviewImage::new(width, height, &jpeg)));
        }
    }
    Ok(Err(PreviewFailure::TooLarge))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(sizes: [u32; 4], pixels: &[u8]) -> Vec<u8> {
        let mut block: Vec<u8> = sizes.into_iter().flat_map(u32::to_le_bytes).collect();
        block.extend(pixels);
        block
    }

    /// O conversor leu um ficheiro hostil: só passa o que tem as medidas que diz.
    #[test]
    fn a_converter_outside_the_contract_is_not_believed() {
        for (name, output) in [
            ("silence", vec![]),
            ("another refusal", vec![9]),
            ("short", block([2, 1, 2, 1], &[0; 5])),
            ("long", block([2, 1, 2, 1], &[0; 7])),
            ("empty", block([2, 1, 0, 0], &[])),
            (
                "wide",
                block([1, 1, SIDE + 1, 1], &vec![0; (SIDE as usize + 1) * 3]),
            ),
            ("overflow", block([1, 1, u32::MAX, u32::MAX], &[0; 3])),
            (
                "a page",
                b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec(),
            ),
        ] {
            assert_eq!(encode(&output), Err(PreviewFailure::Failed), "{name}");
        }
        assert_eq!(encode(&[2]), Ok(Err(PreviewFailure::Damaged)));
    }

    /// Nem ruído do maior tamanho, que quase não se comprime, passa do que cabe numa mensagem.
    #[test]
    fn the_worst_image_still_fits() {
        let mut state = 1_u32;
        let noise: Vec<u8> = std::iter::repeat_with(|| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state.to_be_bytes()[0]
        })
        .take((SIDE * SIDE * 3) as usize)
        .collect();
        let image = encode(&block([9000, 8000, SIDE, SIDE], &noise));
        let image = image.unwrap().unwrap();
        assert_eq!((image.width, image.height), (9000, 8000));
        assert!(image.jpeg.starts_with("/9j/"));
    }
}
