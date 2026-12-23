//! O que as duas cadeias de eventos têm em comum na base: a auditoria e a custódia.

use domain_custody::{GENESIS, canonical};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde_json::Value;

use crate::connection::StorageError;

/// Número e `prev_hash` do próximo evento de `table`.
pub(crate) fn next(
    transaction: &Transaction<'_>,
    table: &'static str,
) -> Result<(i64, String), StorageError> {
    let last = transaction
        .query_row(
            &format!("SELECT seq, event_hash FROM {table} ORDER BY seq DESC LIMIT 1"),
            [],
            |row| Ok((row.get::<_, i64>(0)?, row.get(1)?)),
        )
        .optional()?;
    let (seq, prev_hash) = last.unwrap_or((0, GENESIS.to_owned()));
    Ok((seq + 1, prev_hash))
}

/// Conteúdo guardado de um evento. Um texto que já não seja a forma canónica foi alterado: fica
/// como texto, e o hash falha.
pub(crate) fn read_payload(text: String) -> Value {
    serde_json::from_str(&text)
        .ok()
        .filter(|value| canonical(value).as_ref() == Ok(&text))
        .unwrap_or(Value::String(text))
}

/// Uma transação de escrita: ou fica tudo ou nada.
pub(crate) fn write<T>(
    connection: &mut Connection,
    work: impl FnOnce(&Transaction<'_>) -> Result<T, StorageError>,
) -> Result<T, StorageError> {
    // `Immediate`: o que se lê para decidir não muda até ao commit.
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let result = work(&transaction)?;
    transaction.commit()?;
    Ok(result)
}
