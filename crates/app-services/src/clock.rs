//! Relógios do sistema, substituídos nos testes.

use std::time::{Duration, Instant};

use time::{OffsetDateTime, format_description::well_known::Rfc3339};

/// O mesmo instante em dois relógios.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Moment {
    /// Nunca recua, mas pode parar enquanto o computador está suspenso.
    pub monotonic: Duration,
    /// Continua durante a suspensão, mas pode ser acertado.
    pub wall: OffsetDateTime,
}

impl Moment {
    /// Tempo decorrido, pelo relógio que mais avançou: nem suspender o computador nem atrasar as
    /// horas prolonga uma sessão.
    pub fn since(self, earlier: Self) -> Duration {
        let wall = Duration::try_from(self.wall - earlier.wall).unwrap_or(Duration::ZERO);
        self.monotonic.saturating_sub(earlier.monotonic).max(wall)
    }

    /// Milissegundos desde 1970.
    pub fn unix_ms(self) -> i64 {
        i64::try_from(self.wall.unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX)
    }

    /// RFC 3339. `None` se o relógio estiver fora do que o formato representa.
    pub fn text(self) -> Option<String> {
        self.wall.format(&Rfc3339).ok()
    }
}

pub(crate) trait Clock: Send + Sync {
    fn now(&self) -> Moment;
}

pub(crate) struct SystemClock(Instant);

impl SystemClock {
    pub fn start() -> Self {
        Self(Instant::now())
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Moment {
        Moment {
            monotonic: self.0.elapsed(),
            wall: OffsetDateTime::now_utc(),
        }
    }
}
