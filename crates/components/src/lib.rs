//! O manifesto de componentes: que ficheiros são os desta versão, assinado por quem a publicou.
//!
//! Apanha um ficheiro trocado, estragado ou de outra versão. Não protege de quem possa trocar também
//! a aplicação, que é quem tem a chave pública: disso só protege a assinatura do sistema operativo.
//!
//! A licença ([`licence`]) assina-se da mesma maneira, com outra chave.

#![forbid(unsafe_code)]

pub mod licence;

use std::{
    fmt,
    fs::{File, OpenOptions},
    io::{self, Read as _},
    path::Path,
};

use domain_custody::canonical;
use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest as _, Sha256};

/// O nome do manifesto, nos recursos da aplicação.
pub const COMPONENTS: &str = "components.json";
/// Separa esta assinatura de qualquer outro uso da mesma chave.
const DOMAIN: &str = "forensight/components/v1";
/// Tem uma linha por ficheiro, e são poucos.
const MAX_MANIFEST: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Components {
    pub components_version: ComponentsVersion,
    pub product_version: String,
    pub files: Vec<Component>,
    /// Ed25519, em hexadecimal.
    pub signature: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ComponentsVersion {
    #[serde(rename = "1.0")]
    V1,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Component {
    pub name: String,
    /// Em hexadecimal minúsculo.
    pub sha256: String,
    pub size_bytes: u64,
}

/// Porque um ficheiro não é de confiança.
#[derive(Debug)]
pub enum Refusal {
    /// Não se conseguiu ler agora, por exemplo porque um antivírus o tem aberto.
    Io(io::Error),
    /// O manifesto ou o ficheiro não está lá.
    Missing,
    /// O manifesto não tem a forma de um, ou não foi assinado com esta chave.
    Manifest,
    /// O manifesto é de outra versão do produto.
    Version,
    /// O manifesto não fala deste ficheiro.
    Unlisted,
    /// O ficheiro não é o que o manifesto diz.
    Altered,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "component could not be read: {error}"),
            Self::Missing => f.write_str("component or its manifest is missing"),
            Self::Manifest => f.write_str("component manifest is not authentic"),
            Self::Version => f.write_str("component manifest is of another version"),
            Self::Unlisted => f.write_str("component is not in the manifest"),
            Self::Altered => f.write_str("component is not the one that was signed"),
        }
    }
}

impl std::error::Error for Refusal {}

impl From<io::Error> for Refusal {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::Missing,
            // O manifesto não é texto.
            io::ErrorKind::InvalidData => Self::Manifest,
            _ => Self::Io(error),
        }
    }
}

impl Components {
    /// Assina os ficheiros `names` de `folder`.
    ///
    /// # Errors
    /// Se algum não se conseguir ler.
    pub fn sign(
        seed: &[u8; 32],
        product_version: &str,
        folder: &Path,
        names: &[String],
    ) -> Result<Self, Refusal> {
        let files = names.iter().map(|name| {
            let (sha256, size_bytes) = hash(&mut File::open(folder.join(name))?)?;
            Ok(Component {
                name: name.clone(),
                sha256,
                size_bytes,
            })
        });
        let mut components = Self {
            components_version: ComponentsVersion::V1,
            product_version: product_version.to_owned(),
            files: files.collect::<Result<_, Refusal>>()?,
            signature: String::new(),
        };
        let message = components.message().ok_or(Refusal::Manifest)?;
        components.signature = hex(&SigningKey::from_bytes(seed).sign(&message).to_bytes());
        Ok(components)
    }

    fn is_authentic(&self, public_key: &str) -> bool {
        let signed = || {
            let key = VerifyingKey::from_bytes(&unhex(public_key)?).ok()?;
            let signature = Signature::from_bytes(&unhex(&self.signature)?);
            key.verify_strict(&self.message()?, &signature).ok()
        };
        signed().is_some()
    }

    /// `domínio || "\0" || JCS([productVersion, files])`.
    fn message(&self) -> Option<Vec<u8>> {
        let content = canonical(&json!([self.product_version, self.files])).ok()?;
        Some([DOMAIN.as_bytes(), b"\0", content.as_bytes()].concat())
    }
}

/// Confirma o ficheiro `name` de `folder` contra o manifesto que está em `resources`, que só no Windows é a mesma
/// pasta. Devolve-o aberto: no Windows, ninguém o consegue trocar enquanto assim estiver.
///
/// # Errors
/// O motivo por que não é de confiança.
pub fn confirm(
    resources: &Path,
    folder: &Path,
    name: &str,
    public_key: &str,
    product_version: &str,
) -> Result<File, Refusal> {
    let mut text = String::new();
    File::open(resources.join(COMPONENTS))?
        .take(MAX_MANIFEST)
        .read_to_string(&mut text)?;
    let components: Components = serde_json::from_str(&text).map_err(|_| Refusal::Manifest)?;
    if !components.is_authentic(public_key) {
        return Err(Refusal::Manifest);
    }
    if components.product_version != product_version {
        return Err(Refusal::Version);
    }
    let listed = components.files.iter().find(|file| file.name == name);
    let listed = listed.ok_or(Refusal::Unlisted)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_SHARE_READ: u32 = 1;
        options.share_mode(FILE_SHARE_READ);
    }
    let mut file = options.open(folder.join(name))?;
    if hash(&mut file)? == (listed.sha256.clone(), listed.size_bytes) {
        Ok(file)
    } else {
        Err(Refusal::Altered)
    }
}

/// A chave pública de `seed`, tal como vai na aplicação.
#[must_use]
pub fn public_key(seed: &[u8; 32]) -> String {
    hex(SigningKey::from_bytes(seed).verifying_key().as_bytes())
}

#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// O contrário de [`hex`], para um tamanho certo.
#[must_use]
pub fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N * 2 || !text.is_ascii() {
        return None;
    }
    let mut bytes = [0; N];
    for (index, byte) in bytes.iter_mut().enumerate() {
        let digits = text.get(index * 2..index * 2 + 2)?;
        *byte = u8::from_str_radix(digits, 16).ok()?;
    }
    Some(bytes)
}

fn hash(file: &mut File) -> io::Result<(String, u64)> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut size = 0;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok((hex(&hasher.finalize()), size));
        }
        hasher.update(buffer.get(..read).unwrap_or_default());
        size += read as u64;
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    const SEED: [u8; 32] = [7; 32];

    /// INST-001: só o ficheiro que se assinou, desta versão e com esta chave.
    #[test]
    fn only_the_signed_file_of_this_version_is_confirmed() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        fs::write(path("runtime"), "broker").unwrap();
        fs::write(path("outro"), "x").unwrap();
        let names = ["runtime".to_owned()];
        let good = Components::sign(&SEED, "1.2.3", folder.path(), &names).unwrap();
        let write = |components: &Components| {
            let text = serde_json::to_string_pretty(components).unwrap();
            fs::write(path(COMPONENTS), text).unwrap();
        };
        let key = public_key(&SEED);
        let check = |name: &str, key: &str, version: &str| {
            confirm(folder.path(), folder.path(), name, key, version).map(|_| ())
        };
        assert!(matches!(
            check("runtime", &key, "1.2.3"),
            Err(Refusal::Missing)
        ));
        write(&good);
        check("runtime", &key, "1.2.3").unwrap();

        let other = public_key(&[8; 32]);
        let longer = format!("{key}00");
        for key in [&*other, "", "zz", &key[2..], &longer] {
            assert!(matches!(
                check("runtime", key, "1.2.3"),
                Err(Refusal::Manifest)
            ));
        }
        assert!(matches!(
            check("runtime", &key, "1.2.4"),
            Err(Refusal::Version)
        ));
        assert!(matches!(
            check("outro", &key, "1.2.3"),
            Err(Refusal::Unlisted)
        ));

        // Mexer no manifesto sem o assinar.
        let changes: [fn(&mut Components); 5] = [
            |changed| changed.product_version = "1.2.4".to_owned(),
            |changed| changed.files[0].sha256 = "0".repeat(64),
            |changed| changed.files[0].size_bytes += 1,
            |changed| changed.files[0].name = "outro".to_owned(),
            |changed| changed.signature.replace_range(..2, "00"),
        ];
        for change in changes {
            let mut changed = good.clone();
            change(&mut changed);
            write(&changed);
            assert!(matches!(
                check("runtime", &key, "1.2.3"),
                Err(Refusal::Manifest)
            ));
        }
        for content in [&b"{}"[..], b"\xff"] {
            fs::write(path(COMPONENTS), content).unwrap();
            assert!(matches!(
                check("runtime", &key, "1.2.3"),
                Err(Refusal::Manifest)
            ));
        }

        write(&good);
        for content in ["Broker", "broker ", ""] {
            fs::write(path("runtime"), content).unwrap();
            assert!(matches!(
                check("runtime", &key, "1.2.3"),
                Err(Refusal::Altered)
            ));
        }
        fs::remove_file(path("runtime")).unwrap();
        assert!(matches!(
            check("runtime", &key, "1.2.3"),
            Err(Refusal::Missing)
        ));

        // Ocupado não é o mesmo que trocado.
        fs::write(path("runtime"), "broker").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(path("runtime"), fs::Permissions::from_mode(0o000)).unwrap();
        }
        #[cfg(windows)]
        let _busy = OpenOptions::new()
            .append(true)
            .open(path("runtime"))
            .unwrap();
        assert!(matches!(
            check("runtime", &key, "1.2.3"),
            Err(Refusal::Io(_))
        ));
    }
}
