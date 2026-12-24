//! Cadeia de custódia, canonicalização e checkpoints: regras puras.

#![forbid(unsafe_code)]

mod canonical;
mod chain;
mod checkpoint;

pub use canonical::{NotCanonical, canonical};
pub use chain::{Break, BreakKind, Chain, GENESIS, Link};
pub use checkpoint::{Checkpoint, CheckpointVersion, Comparison};
