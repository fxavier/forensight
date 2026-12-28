//! A entropia de uma amostra. Só com inteiros: dá sempre o mesmo, em qualquer máquina.

/// Casas binárias do logaritmo.
const BITS: u32 = 32;

/// Milésimos de bit por byte, de 0 a 8000 (Shannon, sobre a frequência de cada byte).
pub(crate) fn entropy(parts: &[&[u8]]) -> u64 {
    let mut counts = [0_u64; 256];
    for byte in parts.iter().copied().flatten() {
        if let Some(count) = counts.get_mut(usize::from(*byte)) {
            *count += 1;
        }
    }
    let total: u64 = counts.iter().sum();
    if total == 0 {
        return 0;
    }
    // A amostra não passa de 2^18 bytes, e o logaritmo de 18: a soma cabe em 2^55.
    let used: u64 = counts.iter().map(|count| count * log2(*count)).sum();
    let bits = log2(total).saturating_sub(used / total);
    (((bits * 1000) + (1 << (BITS - 1))) >> BITS).min(8000)
}

/// O logaritmo de base 2, com [`BITS`] casas binárias: cada quadrado da mantissa dá mais uma.
fn log2(number: u64) -> u64 {
    let Some(whole) = number.checked_ilog2() else {
        return 0;
    };
    // De 1 a 2, com 31 casas. Os números daqui têm menos de 31 bits.
    let mut part = (number << 31) >> whole;
    let mut log = u64::from(whole);
    for _ in 0..BITS {
        part = (part * part) >> 31;
        log <<= 1;
        if part >> 32 != 0 {
            part >>= 1;
            log |= 1;
        }
    }
    log
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entropy_is_the_one_of_shannon() {
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(entropy(&[]), 0);
        assert_eq!(entropy(&[&[7; 1000]]), 0);
        assert_eq!(entropy(&[&[0, 1]]), 1000);
        assert_eq!(entropy(&[&all, &all]), 8000);
        for size in [3_u32, 10, 1000, 65_536, 196_608] {
            let data: Vec<u8> = (0..u64::from(size)).map(|at| (at * at / 7) as u8).collect();
            let share = |byte: u8| {
                let count = data.iter().filter(|other| **other == byte).count();
                count as f64 / f64::from(size)
            };
            let shares = (0..=255).map(share).filter(|share| *share > 0.0);
            let exact: f64 = shares.map(|share| -share * share.log2()).sum();
            let found = entropy(&[&data]) as f64;
            assert!((found - exact * 1000.0).abs() < 0.51, "{found} {exact}");
        }
    }
}
