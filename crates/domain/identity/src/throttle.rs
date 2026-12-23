//! Limite de tentativas (`docs/07-SECURITY.md`, secção 3).

use std::time::Duration;

/// Falhas seguidas de uma conta. As horas são milissegundos desde 1970, em UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Throttle {
    pub failures: u32,
    pub last_failure_at: i64,
}

impl Throttle {
    const FREE_FAILURES: u32 = 5;
    const FIRST_WAIT: Duration = Duration::from_secs(30);
    const LONGEST_WAIT: Duration = Duration::from_secs(15 * 60);

    /// Estado depois de mais uma falha.
    #[must_use]
    pub fn after_failure(self, now: i64) -> Self {
        Self {
            failures: self.failures.saturating_add(1),
            last_failure_at: now,
        }
    }

    /// Se o relógio recuou, a espera recomeça a partir de agora. Assim, recuá-lo não liberta a
    /// conta nem a deixa bloqueada até à hora antiga. O resultado tem de ser guardado.
    #[must_use]
    pub fn at(self, now: i64) -> Self {
        Self {
            last_failure_at: self.last_failure_at.min(now),
            ..self
        }
    }

    /// Quanto falta para aceitar outra tentativa.
    #[must_use]
    pub fn remaining(self, now: i64) -> Duration {
        let elapsed = u64::try_from(now.saturating_sub(self.last_failure_at)).unwrap_or(0);
        self.wait().saturating_sub(Duration::from_millis(elapsed))
    }

    fn wait(self) -> Duration {
        match self.failures.checked_sub(Self::FREE_FAILURES) {
            None => Duration::ZERO,
            Some(extra) => Self::FIRST_WAIT
                .saturating_mul(2_u32.saturating_pow(extra))
                .min(Self::LONGEST_WAIT),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    fn failed(times: u32) -> Throttle {
        (0..times).fold(Throttle::default(), |state, _| state.after_failure(NOW))
    }

    #[test]
    fn waits_double_from_the_fifth_failure() {
        let waits: Vec<_> = (0..=12)
            .map(|times| failed(times).remaining(NOW).as_secs())
            .collect();
        assert_eq!(waits, [0, 0, 0, 0, 0, 30, 60, 120, 240, 480, 900, 900, 900]);
        let many = Throttle {
            failures: u32::MAX,
            last_failure_at: NOW,
        };
        assert_eq!(many.after_failure(NOW).remaining(NOW).as_secs(), 900);
    }

    #[test]
    fn the_wait_ends_on_time() {
        let state = failed(5);
        assert_eq!(state.remaining(NOW + 29_999), Duration::from_millis(1));
        assert_eq!(state.remaining(NOW + 30_000), Duration::ZERO);
    }

    #[test]
    fn a_clock_going_backwards_neither_frees_nor_locks_forever() {
        let year = 365 * 24 * 3_600_000;
        let earlier = NOW - year;
        let state = failed(5).at(earlier);
        assert_eq!(state.remaining(earlier).as_secs(), 30);
        assert_eq!(state.remaining(earlier + 30_000), Duration::ZERO);
        // Com o relógio a andar para a frente, nada muda.
        assert_eq!(failed(5).at(NOW + 1), failed(5));
    }
}
