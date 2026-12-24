//! Escrever um pacote, em claro ou cifrado, à medida que o conteúdo chega.

use std::io::{self, Seek, SeekFrom, Write};

use zeroize::Zeroizing;

use crate::{sealed::Sealer, zip::ZipWriter};

enum Output<W> {
    Clear(W),
    Sealed(Box<Sealer<W>>),
}

impl<W: Write> Write for Output<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match self {
            Self::Clear(output) => output.write(data),
            Self::Sealed(sealer) => sealer.write(data),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Clear(output) => output.flush(),
            Self::Sealed(sealer) => sealer.flush(),
        }
    }
}

/// Um pacote por acabar. Sem [`PackageWriter::finish`], não é válido.
pub struct PackageWriter<W>(ZipWriter<Output<W>>);

impl<W: Write + Seek> PackageWriter<W> {
    /// Um ZIP que qualquer programa abre.
    pub fn clear(output: W) -> Self {
        Self(ZipWriter::new(Output::Clear(output)))
    }

    /// Só se abre com o código que devolve, e que não fica em mais lado nenhum.
    ///
    /// # Errors
    /// Se a escrita ou o gerador aleatório do sistema falharem.
    pub fn sealed(output: W) -> io::Result<(Self, Zeroizing<String>)> {
        let (sealer, code) = Sealer::new(output)?;
        let output = Output::Sealed(Box::new(sealer));
        Ok((Self(ZipWriter::new(output)), code))
    }

    /// Começa um ficheiro. O anterior tem de estar completo.
    ///
    /// # Errors
    /// Se não estiver ou se a escrita falhar.
    pub fn start(&mut self, name: &str, size: u64) -> io::Result<()> {
        self.0.start(name, size)
    }

    /// Bytes que faltam ao ficheiro começado.
    #[must_use]
    pub fn missing(&self) -> u64 {
        self.0.missing()
    }

    /// # Errors
    /// Se passar do tamanho declarado ou se a escrita falhar.
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write(bytes)
    }

    /// Acaba o pacote e devolve a saída, por tornar durável.
    ///
    /// # Errors
    /// Se faltar conteúdo ou se a escrita falhar.
    pub fn finish(self) -> io::Result<W> {
        let (output, crcs) = self.0.finish()?;
        match output {
            Output::Clear(mut output) => {
                for (offset, crc) in crcs {
                    output.seek(SeekFrom::Start(offset))?;
                    output.write_all(&crc.to_le_bytes())?;
                }
                output.flush()?;
                Ok(output)
            }
            Output::Sealed(sealer) => sealer.finish(),
        }
    }
}
