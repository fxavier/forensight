//! Mutação consciente do formato. Metade das vezes o WAL é reassinado, para que a mutação
//! passe os checksums e chegue ao parser em vez de ser rejeitada à entrada.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const NASTY: [u32; 14] = [0, 1, 2, 4, 5, 10, 13, 0x7f, 0x80, 0xff, 0x7fff, 0xffff, 0x7fff_ffff, 0xffff_ffff];

pub fn page_size(db: &[u8]) -> usize {
    match db.get(16..18).map_or(0, |b| usize::from(b[0]) << 8 | usize::from(b[1])) {
        1 => 65536,
        n if n >= 512 => n,
        _ => 512,
    }
}

fn blob(b: &mut Vec<u8>, r: &mut Rng, ps: usize, head: usize, stride: usize) {
    for _ in 0..1 + r.below(8) {
        if b.is_empty() {
            return;
        }
        let page = r.below(b.len() / stride + 1) * stride + head;
        // Alvos: qualquer byte, cabeçalho da página, ponteiros de células, zona de conteúdo.
        let at = match r.below(5) {
            0 => r.below(b.len()),
            1 => page + r.below(12),
            2 => page + 8 + r.below(64),
            3 => page + ps.saturating_sub(1 + r.below(200)),
            _ => r.below(100),
        }
        .min(b.len() - 1);
        match r.below(9) {
            0 => b[at] ^= 1 << r.below(8),
            1 => b[at] = r.next() as u8,
            2..=4 => {
                let v = NASTY[r.below(NASTY.len())].wrapping_add(r.below(3) as u32).to_be_bytes();
                let n = [1, 2, 4][r.below(3)];
                for (d, s) in b[at..].iter_mut().zip(&v[4 - n..]) {
                    *d = *s;
                }
            }
            5 => b[at..].iter_mut().take(1 + r.below(12)).for_each(|x| *x = 0xff),
            6 => {
                let (n, src) = (r.below(ps).min(b.len() - at), r.below(b.len()));
                let c = b[src..(src + n).min(b.len())].to_vec();
                b[at..at + c.len().min(n)].copy_from_slice(&c[..c.len().min(n)]);
            }
            7 => {
                // Referência a uma página existente: cria ciclos e partilhas.
                let v = (1 + r.below(b.len() / stride + 1) as u32).to_be_bytes();
                for (d, s) in b[at..].iter_mut().zip(v) {
                    *d = s;
                }
            }
            _ if r.below(8) == 0 => b.truncate(at),
            _ => b[at] = b[at].wrapping_add(1),
        }
    }
}

pub fn resign(w: &mut [u8], ps: usize) {
    if w.len() < 32 {
        return;
    }
    let be = w[3] & 1 == 1;
    let sum = |d: &[u8], mut s: (u32, u32)| {
        for c in d.chunks_exact(8) {
            let f = |x: &[u8]| {
                let a = [x[0], x[1], x[2], x[3]];
                if be { u32::from_be_bytes(a) } else { u32::from_le_bytes(a) }
            };
            s.0 = s.0.wrapping_add(f(&c[..4])).wrapping_add(s.1);
            s.1 = s.1.wrapping_add(f(&c[4..])).wrapping_add(s.0);
        }
        s
    };
    let put = |w: &mut [u8], s: (u32, u32)| {
        w[..4].copy_from_slice(&s.0.to_be_bytes());
        w[4..8].copy_from_slice(&s.1.to_be_bytes());
    };
    let mut s = sum(&w[..24], (0, 0));
    put(&mut w[24..32], s);
    let salts: [u8; 8] = w[16..24].try_into().unwrap_or([0; 8]);
    for f in w[32..].chunks_exact_mut(ps + 24) {
        f[8..16].copy_from_slice(&salts);
        s = sum(&f[24..], sum(&f[..8], s));
        put(&mut f[16..24], s);
    }
}

pub fn mutate(db: &[u8], wal: Option<&[u8]>, r: &mut Rng) -> (Vec<u8>, Option<Vec<u8>>) {
    let ps = page_size(db);
    let (mut d, mut w) = (db.to_vec(), wal.map(<[u8]>::to_vec));
    let on_wal = w.is_some() && r.below(2) == 0;
    if let (true, Some(w)) = (on_wal, w.as_mut()) {
        blob(w, r, ps, 56, ps + 24);
        if r.below(4) != 0 {
            resign(w, ps);
        }
    } else {
        blob(&mut d, r, ps, 0, ps);
    }
    (d, w)
}
