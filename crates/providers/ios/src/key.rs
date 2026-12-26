//! A chave com que o iPhone reconhece este computador.
//!
//! Sai sempre a mesma do mesmo segredo, e os certificados também: assim quem tocou em «Confiar» não tem de o
//! voltar a fazer, e não há mais nada a guardar. Não abre nada do cofre.

use chacha20::{ChaCha20Rng, rand_core::SeedableRng};
use idevice::pairing_file::PairingFile;
use openssl::{
    asn1::Asn1Time,
    bn::{BigNum, BigNumContext, BigNumRef},
    error::ErrorStack,
    hash::MessageDigest,
    pkey::{HasPublic, PKey, PKeyRef, Private},
    rsa::Rsa,
    x509::{
        X509, X509NameBuilder,
        extension::{BasicConstraints, KeyUsage, SubjectKeyIdentifier},
    },
};
use rsa::{
    PrivateKey,
    traits::{PrivateKeyParts, PublicKeyParts},
};
use sha2::{Digest as _, Sha256};

const BITS: usize = 2048;
/// De 2000 a 2049: o relógio do telefone pode estar errado, e estas datas não mudam de uma vez para a outra.
const VALID: [&str; 2] = ["20000101000000Z", "20491231235959Z"];

pub struct PairingKey {
    key: PKey<Private>,
    certificate: X509,
    host_id: String,
    system_id: String,
}

impl PairingKey {
    /// A semente pode ser a de outras chaves: esta não se parece com elas. `None` só se a geração falhar, o que não se
    /// espera.
    #[must_use]
    pub fn from_seed(seed: [u8; 32]) -> Option<Self> {
        let name = |what: &str| {
            let digest = Sha256::new().chain_update("forensight iphone ");
            digest.chain_update(what).chain_update(seed).finalize()
        };
        let mut random = ChaCha20Rng::from_seed(name("key").into());
        let made = PrivateKey::new(&mut random, BITS).ok()?;
        let key = into_openssl(&made)?;
        Some(Self {
            certificate: certificate(&key, "", &key).ok()?,
            host_id: identifier(&name("host"))?,
            system_id: identifier(&name("system"))?,
            key,
        })
    }

    /// O que a sessão com um telefone precisa. `device_key` é a chave pública que ele diz ter.
    pub(crate) fn record(&self, device_key: &[u8]) -> Result<PairingFile, ErrorStack> {
        let device_key = Rsa::public_key_from_pem_pkcs1(device_key)
            .or_else(|_| Rsa::public_key_from_pem(device_key))?;
        let device_key = PKey::from_rsa(device_key)?;
        Ok(PairingFile {
            device_certificate: certificate(&device_key, "Device", &self.key)?,
            host_private_key: self.key.clone(),
            host_certificate: self.certificate.clone(),
            root_private_key: self.key.clone(),
            root_certificate: self.certificate.clone(),
            system_buid: self.system_id.clone(),
            host_id: self.host_id.clone(),
            escrow_bag: None,
            wifi_mac_address: String::new(),
            udid: None,
        })
    }
}

fn into_openssl(key: &PrivateKey) -> Option<PKey<Private>> {
    let number = |bytes: &[u8]| BigNum::from_slice(bytes).ok();
    let [p, q] = key.primes() else {
        return None;
    };
    let (n, e) = (number(&key.n_bytes())?, number(&key.e_bytes())?);
    let d = number(&key.d().to_be_bytes())?;
    let (p, q) = (number(&p.to_be_bytes())?, number(&q.to_be_bytes())?);
    let mut context = BigNumContext::new().ok()?;
    let mut exponent = |prime: &BigNumRef| {
        let mut less = prime.to_owned().ok()?;
        less.sub_word(1).ok()?;
        let mut exponent = BigNum::new().ok()?;
        exponent.nnmod(&d, &less, &mut context).ok()?;
        Some(exponent)
    };
    let (dp, dq) = (exponent(&p)?, exponent(&q)?);
    let mut inverse = BigNum::new().ok()?;
    inverse.mod_inverse(&q, &p, &mut context).ok()?;
    let key = Rsa::from_private_components(n, e, d, p, q, dp, dq, inverse).ok()?;
    key.check_key().ok()?.then(|| PKey::from_rsa(key).ok())?
}

/// Assinado por `signer`, que é sempre este computador. Tem a forma dos que a `idevice` faz, que os iPhones aceitam.
fn certificate(
    public: &PKeyRef<impl HasPublic>,
    name: &str,
    signer: &PKeyRef<Private>,
) -> Result<X509, ErrorStack> {
    let subject = |name: &str| {
        let mut subject = X509NameBuilder::new()?;
        if !name.is_empty() {
            subject.append_entry_by_text("CN", name)?;
        }
        Ok::<_, ErrorStack>(subject.build())
    };
    let mut made = X509::builder()?;
    made.set_version(2)?;
    let serial = BigNum::from_u32(1)?.to_asn1_integer()?;
    made.set_serial_number(&serial)?;
    let subject = subject(name)?;
    made.set_subject_name(&subject)?;
    made.set_issuer_name(&subject)?;
    let [from, until] = VALID.map(Asn1Time::from_str);
    let (from, until) = (from?, until?);
    made.set_not_before(&from)?;
    made.set_not_after(&until)?;
    made.set_pubkey(public)?;
    let usage = KeyUsage::new()
        .critical()
        .key_cert_sign()
        .crl_sign()
        .build()?;
    made.append_extension(BasicConstraints::new().critical().ca().build()?)?;
    made.append_extension(usage)?;
    let identifier = SubjectKeyIdentifier::new().build(&made.x509v3_context(None, None))?;
    made.append_extension(identifier)?;
    made.sign(signer, MessageDigest::sha256())?;
    Ok(made.build())
}

/// Os primeiros 16 bytes, escritos como um UUID em maiúsculas.
fn identifier(digest: &[u8]) -> Option<String> {
    let mut text = String::with_capacity(36);
    for (position, byte) in digest.get(..16)?.iter().enumerate() {
        if matches!(position, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        text += &format!("{byte:02X}");
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O telefone compara o certificado com o que guardou: tem de ser igual, byte por byte.
    #[test]
    fn a_seed_always_gives_the_same_certificates() {
        let phone = Rsa::generate(2048).unwrap();
        let phone = phone.public_key_to_pem_pkcs1().unwrap();
        let record = |seed: u8| {
            let key = PairingKey::from_seed([seed; 32]).unwrap();
            let record = key.record(&phone).unwrap();
            assert_eq!(record.host_id.len(), 36);
            assert_ne!(record.host_id, record.system_buid);
            let made = [record.host_certificate, record.device_certificate];
            for certificate in &made {
                assert!(certificate.verify(&key.key).unwrap());
            }
            (made.map(|one| one.to_der().unwrap()), record.host_id)
        };
        assert_eq!(record(7), record(7));
        assert_ne!(record(7).1, record(8).1);
        let key = PairingKey::from_seed([7; 32]).unwrap();
        assert!(key.record(b"not a key").is_err());
    }
}
