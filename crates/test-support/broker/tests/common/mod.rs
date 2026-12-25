//! O que os testes com o broker verdadeiro partilham.

#![forbid(unsafe_code)]

use std::path::Path;

/// Copia o broker de testes para `to`.
///
/// Em Unix, por outro processo. Os testes correm em paralelo: se um copiasse aqui enquanto outro
/// arranca um processo, este herdava o ficheiro aberto para escrita e o Linux recusava executá-lo
/// («Text file busy»).
pub fn copy_program(to: &Path) {
    let from = env!("CARGO_BIN_EXE_test-broker");
    #[cfg(unix)]
    assert!(
        std::process::Command::new("cp")
            .arg(from)
            .arg(to)
            .status()
            .unwrap()
            .success()
    );
    #[cfg(not(unix))]
    std::fs::copy(from, to).unwrap();
}
