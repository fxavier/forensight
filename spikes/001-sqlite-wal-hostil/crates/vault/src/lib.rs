//! Objeto cifrado por segmentos com a construção STREAM (crate `aead-stream`) sobre AES-256-GCM.
//!
//! Cabeçalho e identidade do objeto entram na derivação da chave e no AAD: qualquer
//! alteração, troca ou truncagem faz falhar a autenticação antes de devolver bytes.
#![forbid(unsafe_code)]

use aead_stream::{NewStream, Nonce, StreamBE32, StreamPrimitive};
use aes_gcm::aead::Payload;
use aes_gcm::{Aes256Gcm, KeyInit};
use sha2::{Digest, Sha256};
use sqlite_evidence::{ReadAt, ReadError};
use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read, Write};
use zeroize::{Zeroize, Zeroizing};

pub const SEGMENT: usize = 1 << 20;
const TAG: usize = 16;
const HEADER: usize = 40;
const CACHE: usize = 8;

fn bad(m: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, m)
}

fn cipher(case_key: &[u8; 32], aad: &[u8], nonce: &[u8]) -> io::Result<StreamBE32<Aes256Gcm>> {
    let mut k = Zeroizing::new([0u8; 32]);
    hkdf::Hkdf::<Sha256>::new(Some(b"forensight/vault/v1"), case_key).expand(aad, k.as_mut()).map_err(|_| bad("hkdf"))?;
    let aead = Aes256Gcm::new_from_slice(k.as_ref()).map_err(|_| bad("chave"))?;
    let n = Nonce::<Aes256Gcm, StreamBE32<Aes256Gcm>>::try_from(nonce).map_err(|_| bad("nonce"))?;
    Ok(StreamBE32::from_aead(aead, &n))
}

fn segments(len: u64) -> u64 {
    len.div_ceil(SEGMENT as u64).max(1)
}

/// Cifra `src` com tamanho conhecido e devolve o SHA-256 do conteúdo em claro.
pub fn seal(src: &mut impl Read, len: u64, dst: &mut impl Write, case_key: &[u8; 32], object: &[u8; 16]) -> io::Result<[u8; 32]> {
    let mut h = [0u8; HEADER];
    h[..4].copy_from_slice(b"FSV1");
    h[8..16].copy_from_slice(&len.to_le_bytes());
    // 7 bytes de nonce STREAM + 16 de salt para a derivação da chave por objeto.
    getrandom::fill(&mut h[16..39]).map_err(|_| bad("rng"))?;
    let aad = [&h[..], object].concat();
    let c = cipher(case_key, &aad, &h[16..23])?;
    dst.write_all(&h)?;
    let (mut sha, mut buf) = (Sha256::new(), Zeroizing::new(vec![0u8; SEGMENT]));
    let n = segments(len);
    for i in 0..n {
        let want = (len - i * SEGMENT as u64).min(SEGMENT as u64) as usize;
        src.read_exact(&mut buf[..want])?;
        sha.update(&buf[..want]);
        let pos = u32::try_from(i).map_err(|_| bad("objeto demasiado grande"))?;
        let ct = c.encrypt(pos, i + 1 == n, Payload { msg: &buf[..want], aad: &aad }).map_err(|_| bad("cifra"))?;
        dst.write_all(&ct)?;
    }
    if src.read(&mut [0u8; 1])? != 0 {
        return Err(bad("a origem cresceu durante a leitura"));
    }
    Ok(sha.finalize().into())
}

pub trait Source {
    fn size(&self) -> io::Result<u64>;
    fn read_exact_at(&self, off: u64, buf: &mut [u8]) -> io::Result<()>;
}
impl Source for File {
    fn size(&self) -> io::Result<u64> {
        Ok(self.metadata()?.len())
    }
    #[cfg(unix)]
    fn read_exact_at(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        std::os::unix::fs::FileExt::read_exact_at(self, buf, off)
    }
    #[cfg(windows)]
    fn read_exact_at(&self, mut off: u64, mut buf: &mut [u8]) -> io::Result<()> {
        while !buf.is_empty() {
            let n = std::os::windows::fs::FileExt::seek_read(self, buf, off)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            off += n as u64;
            buf = &mut buf[n..];
        }
        Ok(())
    }
}
impl Source for Vec<u8> {
    fn size(&self) -> io::Result<u64> {
        Ok(self.len() as u64)
    }
    fn read_exact_at(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        ReadAt::read_at(self.as_slice(), off, buf).map_err(|_| io::ErrorKind::UnexpectedEof.into())
    }
}

struct Seg {
    idx: u64,
    used: u64,
    data: Vec<u8>,
}
impl Drop for Seg {
    fn drop(&mut self) {
        self.data.zeroize();
    }
}

pub struct Object<S: Source> {
    src: S,
    len: u64,
    aad: Vec<u8>,
    c: StreamBE32<Aes256Gcm>,
    cache: RefCell<(u64, Vec<Seg>)>,
}

impl<S: Source> Object<S> {
    pub fn open(src: S, case_key: &[u8; 32], object: &[u8; 16]) -> io::Result<Self> {
        let mut h = [0u8; HEADER];
        src.read_exact_at(0, &mut h)?;
        if &h[..4] != b"FSV1" {
            return Err(bad("formato"));
        }
        let mut l = [0u8; 8];
        l.copy_from_slice(&h[8..16]);
        let len = u64::from_le_bytes(l);
        let expect = segments(len).checked_mul(TAG as u64).and_then(|t| t.checked_add(len)).and_then(|t| t.checked_add(HEADER as u64));
        if expect != Some(src.size()?) {
            return Err(bad("tamanho incoerente: objeto truncado ou alterado"));
        }
        let aad = [&h[..], object].concat();
        let c = cipher(case_key, &aad, &h[16..23])?;
        let o = Object { src, len, aad, c, cache: RefCell::new((0, Vec::new())) };
        o.segment(0)?; // autentica cabeçalho e identidade logo na abertura
        Ok(o)
    }

    fn segment(&self, i: u64) -> io::Result<Vec<u8>> {
        let n = segments(self.len);
        let want = (self.len - i * SEGMENT as u64).min(SEGMENT as u64) as usize + TAG;
        let mut ct = vec![0u8; want];
        self.src.read_exact_at(HEADER as u64 + i * (SEGMENT + TAG) as u64, &mut ct)?;
        let pos = u32::try_from(i).map_err(|_| bad("segmento"))?;
        self.c.decrypt(pos, i + 1 == n, Payload { msg: &ct, aad: &self.aad }).map_err(|_| bad("segmento não autenticado"))
    }

    pub fn read(&self, mut off: u64, mut buf: &mut [u8]) -> io::Result<()> {
        if off.checked_add(buf.len() as u64).is_none_or(|e| e > self.len) {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let mut guard = self.cache.borrow_mut();
        let (clock, segs) = &mut *guard;
        while !buf.is_empty() {
            let (i, o) = (off / SEGMENT as u64, (off % SEGMENT as u64) as usize);
            *clock += 1;
            if !segs.iter().any(|s| s.idx == i) {
                if segs.len() >= CACHE
                    && let Some(k) = segs.iter().enumerate().min_by_key(|(_, s)| s.used).map(|(k, _)| k)
                {
                    segs.swap_remove(k);
                }
                segs.push(Seg { idx: i, used: 0, data: self.segment(i)? });
            }
            let Some(s) = segs.iter_mut().find(|s| s.idx == i) else { return Err(bad("cache")) };
            s.used = *clock;
            let n = buf.len().min(s.data.len() - o);
            buf[..n].copy_from_slice(&s.data[o..o + n]);
            off += n as u64;
            buf = &mut buf[n..];
        }
        Ok(())
    }

    /// Relê e autentica o objeto inteiro, devolvendo o SHA-256 do conteúdo.
    pub fn verify(&self) -> io::Result<[u8; 32]> {
        let mut sha = Sha256::new();
        for i in 0..segments(self.len) {
            sha.update(&*Zeroizing::new(self.segment(i)?));
        }
        Ok(sha.finalize().into())
    }
}

impl<S: Source> ReadAt for Object<S> {
    fn size(&self) -> u64 {
        self.len
    }
    fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<(), ReadError> {
        self.read(off, buf).map_err(|_| ReadError)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const K: [u8; 32] = [7; 32];
    const A: [u8; 16] = [1; 16];

    fn sample(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 31 % 251) as u8).collect()
    }
    fn sealed(p: &[u8], id: &[u8; 16]) -> Vec<u8> {
        let mut out = Vec::new();
        seal(&mut &p[..], p.len() as u64, &mut out, &K, id).unwrap();
        out
    }
    /// Lê tudo por leituras aleatórias pequenas; devolve erro ou os bytes.
    fn slurp(ct: Vec<u8>) -> io::Result<Vec<u8>> {
        let o = Object::open(ct, &K, &A)?;
        let mut out = vec![0; o.size() as usize];
        for (i, c) in out.chunks_mut(65_521).enumerate() {
            o.read(i as u64 * 65_521, c)?;
        }
        Ok(out)
    }

    #[test]
    fn roundtrip_all_boundary_sizes() {
        for n in [0, 1, SEGMENT - 1, SEGMENT, SEGMENT + 1, 3 * SEGMENT + 77] {
            let p = sample(n);
            assert_eq!(slurp(sealed(&p, &A)).unwrap(), p);
        }
    }
    #[test]
    fn every_tamper_is_detected() {
        let p = sample(3 * SEGMENT + 77);
        let ct = sealed(&p, &A);
        let mut cases = 0;
        // Todos os bits do cabeçalho.
        for bit in 0..HEADER * 8 {
            let mut c = ct.clone();
            c[bit / 8] ^= 1 << (bit % 8);
            assert!(slurp(c).is_err(), "bit {bit} do cabeçalho");
            cases += 1;
        }
        // Corpo e tags, distribuídos por todos os segmentos.
        for k in 0..400 {
            let mut c = ct.clone();
            let at = HEADER + k * (ct.len() - HEADER) / 400;
            c[at] ^= 1 << (k % 8);
            assert!(slurp(c).is_err(), "byte {at}");
            cases += 1;
        }
        // Truncagem, incluindo no limite exato de segmento.
        for cut in [1, 77 + TAG, 77 + TAG + SEGMENT + TAG, ct.len() - HEADER, ct.len() - 3] {
            assert!(slurp(ct[..ct.len() - cut].to_vec()).is_err());
            cases += 1;
        }
        // Truncagem com o comprimento do cabeçalho reescrito de forma coerente.
        let mut c = ct[..HEADER + SEGMENT + TAG].to_vec();
        c[8..16].copy_from_slice(&(SEGMENT as u64).to_le_bytes());
        assert!(slurp(c).is_err());
        // Troca de segmentos 0<->1.
        let mut c = ct.clone();
        let (x, y) = (HEADER, HEADER + SEGMENT + TAG);
        for i in 0..SEGMENT + TAG {
            c.swap(x + i, y + i);
        }
        assert!(slurp(c).is_err());
        // Segmento de outro objeto, e objeto inteiro com outra identidade ou chave.
        let other = sealed(&p, &[2; 16]);
        let mut c = ct.clone();
        c[y..y + SEGMENT + TAG].copy_from_slice(&other[y..y + SEGMENT + TAG]);
        assert!(slurp(c).is_err());
        assert!(slurp(other).is_err());
        assert!(Object::open(ct, &[8; 32], &A).is_err());
        println!("{} adulterações detetadas", cases + 5);
    }
    #[test]
    fn failed_segment_never_reaches_reader() {
        let mut ct = sealed(&sample(2 * SEGMENT), &A);
        ct[HEADER + SEGMENT + TAG + 5] ^= 1;
        let o = Object::open(ct, &K, &A).unwrap();
        let mut b = [0xEEu8; 64];
        assert!(o.read(SEGMENT as u64 + 10, &mut b).is_err());
        assert_eq!(b, [0xEE; 64]);
    }
}
