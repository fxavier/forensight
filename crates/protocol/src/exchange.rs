//! Regras que abrangem várias mensagens: sequência, contrapressão e idempotência.

use std::{
    collections::{HashMap, VecDeque},
    fmt,
    num::NonZeroU64,
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
};

use sha2::{Digest as _, Sha256};

use crate::{
    envelope::{Event, Request, Response},
    framing::MAX_MESSAGE,
    values::Id,
};

/// Eventos por confirmar que cada correlação pode ter.
pub const WINDOW: u64 = 64;

/// Sequência ou confirmação fora de ordem. É um erro de protocolo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SequenceError;

impl fmt::Display for SequenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("sequence out of order")
    }
}

impl std::error::Error for SequenceError {}

/// Confirma que os eventos de cada correlação chegam a partir de 1 e sem falhas.
// ponytail: nunca esquece uma correlação; retirá-las quando houver eventos que as terminem (DF-007).
#[derive(Debug, Default)]
pub struct InboundSequences(HashMap<Id, u64>);

impl InboundSequences {
    /// Aceita o evento se for o seguinte da sua correlação.
    ///
    /// # Errors
    /// Se houver repetição ou falha; o estado não muda.
    pub fn accept(&mut self, event: &Event) -> Result<(), SequenceError> {
        let last = self.0.get(&event.correlation_id).copied().unwrap_or(0);
        if last.checked_add(1) != Some(event.sequence.get()) {
            return Err(SequenceError);
        }
        self.0.insert(event.correlation_id, event.sequence.get());
        Ok(())
    }
}

#[derive(Debug, Default)]
struct WindowState {
    sent: u64,
    acknowledged: u64,
    closed: bool,
}

/// Numera os eventos de uma correlação e bloqueia o emissor quando há [`WINDOW`] por confirmar.
#[derive(Debug, Default)]
pub struct EventWindow {
    state: Mutex<WindowState>,
    changed: Condvar,
}

impl EventWindow {
    /// Número do próximo evento. Espera por espaço na janela; `None` se ela fechar.
    pub fn reserve(&self) -> Option<NonZeroU64> {
        let mut state = self
            .changed
            .wait_while(self.lock(), |state| {
                !state.closed && state.sent - state.acknowledged >= WINDOW
            })
            .unwrap_or_else(PoisonError::into_inner);
        if state.closed {
            return None;
        }
        state.sent = state.sent.checked_add(1)?;
        NonZeroU64::new(state.sent)
    }

    /// Espera que o evento com este número esteja confirmado, e com ele o que a aplicação fez dele. `None` se a
    /// janela fechar.
    pub fn wait_for(&self, sequence: NonZeroU64) -> Option<()> {
        let state = self
            .changed
            .wait_while(self.lock(), |state| {
                !state.closed && state.acknowledged < sequence.get()
            })
            .unwrap_or_else(PoisonError::into_inner);
        (!state.closed).then_some(())
    }

    /// Se há folga para um evento que se pode perder. Os que contam nunca esperam por ele.
    pub fn has_room(&self) -> bool {
        let state = self.lock();
        state.sent - state.acknowledged < WINDOW / 2
    }

    /// Regista a confirmação de todos os eventos até `sequence`.
    ///
    /// # Errors
    /// Se confirmar um evento não enviado ou recuar; o estado não muda.
    pub fn acknowledge(&self, sequence: NonZeroU64) -> Result<(), SequenceError> {
        let mut state = self.lock();
        if sequence.get() > state.sent || sequence.get() < state.acknowledged {
            return Err(SequenceError);
        }
        state.acknowledged = sequence.get();
        self.changed.notify_all();
        Ok(())
    }

    /// Liberta quem espera: o canal terminou.
    pub fn close(&self) {
        self.lock().closed = true;
        self.changed.notify_all();
    }

    fn lock(&self) -> MutexGuard<'_, WindowState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// O que fazer com um pedido recebido.
#[derive(Debug, Clone, PartialEq)]
pub enum Lookup {
    /// Nunca visto: executar.
    New,
    /// Repetido: devolver a resposta original, sem voltar a executar.
    Repeated(Response),
    /// O mesmo `requestId` com outro conteúdo.
    Conflict,
}

/// Bytes de respostas que a [`ResponseCache`] guarda, no total.
const CACHED_BYTES: usize = 8 * MAX_MESSAGE;

type Digest = [u8; 32];

#[derive(Debug)]
struct Remembered {
    request: Digest,
    response: Response,
    size: usize,
}

/// Últimas respostas dadas, para que repetir um pedido não o execute outra vez.
///
/// Do pedido só fica o hash; a resposta fica por inteiro. **Não usar com segredos:** ver
/// [`carries_secrets`](crate::carries_secrets).
#[derive(Debug)]
pub struct ResponseCache {
    capacity: usize,
    bytes: usize,
    entries: HashMap<Id, Remembered>,
    order: VecDeque<Id>,
}

impl ResponseCache {
    /// Guarda até `capacity` respostas, e nunca mais de 8 MiB.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            bytes: 0,
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    #[must_use]
    pub fn lookup(&self, request: &Request) -> Lookup {
        match self.entries.get(&request.request_id) {
            None => Lookup::New,
            Some(known) if digest(request) == Some(known.request) => {
                Lookup::Repeated(known.response.clone())
            }
            Some(_) => Lookup::Conflict,
        }
    }

    /// Guarda a resposta de um pedido novo e esquece as mais antigas, se não couber.
    pub fn store(&mut self, request: &Request, response: Response) {
        let id = request.request_id;
        let (Some(request), Ok(encoded)) = (digest(request), serde_json::to_vec(&response)) else {
            return;
        };
        if self.entries.contains_key(&id) {
            return;
        }
        let size = encoded.len();
        self.entries.insert(
            id,
            Remembered {
                request,
                response,
                size,
            },
        );
        self.order.push_back(id);
        self.bytes += size;
        while self.order.len() > self.capacity || self.bytes > CACHED_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                return;
            };
            if let Some(forgotten) = self.entries.remove(&oldest) {
                self.bytes -= forgotten.size;
            }
        }
    }
}

/// `None` não acontece: um pedido é sempre representável em JSON.
fn digest(request: &Request) -> Option<Digest> {
    serde_json::to_vec(request)
        .ok()
        .map(|bytes| Sha256::digest(bytes).into())
}
