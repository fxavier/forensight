//! Quando duas imagens se dizem parecidas, pelo resumo de 64 bits de cada uma.
//!
//! «Parecida» nunca é «a mesma»: só o SHA-256 diz que dois ficheiros são iguais. O limite e o que ele deixa passar
//! estão medidos em `docs/12-NATIVE-ANALYSIS.md`, secção 4.

/// O nome do algoritmo, com a sua versão. Muda se a mesma imagem passar a dar outro resumo: só se comparam os que têm
/// o mesmo. O `VERSION` do programa muda com ele: é o que diz se as linhas de uma análise interrompida se aproveitam.
pub const ALGORITHM: &str = "DHASH64-2";

/// Bits diferentes, no máximo, entre duas imagens que se dizem parecidas.
pub const LIMIT: u32 = 10;
