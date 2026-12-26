//! Acesso USB. `unsafe` permitido, com `SAFETY` em cada bloco.
//!
//! Só conhece a interface de depuração (ADB) de um telefone: dois canais de bytes, um em cada
//! sentido. Quem fala o protocolo é `provider-android`.

use std::{
    io::{self, ErrorKind},
    time::Duration,
};

use nusb::{
    DeviceInfo, Endpoint, MaybeFuture,
    descriptors::TransferType,
    transfer::{Buffer, Bulk, Direction, In, Out, TransferError},
};

/// Classe, subclasse e protocolo da interface ADB.
const ADB: (u8, u8, u8) = (0xff, 0x42, 0x01);
/// Quanto se espera por uma escrita. Só vão pedidos pequenos.
const WRITE: Duration = Duration::from_secs(10);

/// Um telefone ligado com a depuração USB ativa.
pub struct Phone {
    info: DeviceInfo,
    interface: u8,
}

/// Porque um telefone não se conseguiu abrir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
    /// Outro programa está a usá-lo, como o servidor `adb`.
    Busy,
    /// Falta a permissão ou o controlador.
    NoAccess,
    Gone,
}

impl From<nusb::Error> for OpenError {
    fn from(error: nusb::Error) -> Self {
        match error.kind() {
            nusb::ErrorKind::Busy => Self::Busy,
            nusb::ErrorKind::Disconnected | nusb::ErrorKind::NotFound => Self::Gone,
            _ => Self::NoAccess,
        }
    }
}

/// Os telefones ligados que aceitam depuração.
///
/// # Errors
/// Se o sistema não deixar listar os dispositivos.
pub fn phones() -> io::Result<Vec<Phone>> {
    let devices = nusb::list_devices().wait().map_err(io::Error::other)?;
    let phones = devices.filter_map(|info| {
        let interface = info
            .interfaces()
            .find(|of| (of.class(), of.subclass(), of.protocol()) == ADB)?
            .interface_number();
        Some(Phone { info, interface })
    });
    Ok(phones.collect())
}

impl Phone {
    /// Abre os dois canais. O telefone só fala depois de lhe falarem.
    ///
    /// # Errors
    /// Ver [`OpenError`].
    pub fn open(&self) -> Result<Link, OpenError> {
        let device = self.info.open().wait()?;
        let interface = device.claim_interface(self.interface).wait()?;
        let mut addresses = (None, None);
        for endpoint in interface
            .descriptor()
            .into_iter()
            .flat_map(|descriptor| descriptor.endpoints().collect::<Vec<_>>())
        {
            if endpoint.transfer_type() == TransferType::Bulk {
                match endpoint.direction() {
                    Direction::In => addresses.0 = Some(endpoint.address()),
                    Direction::Out => addresses.1 = Some(endpoint.address()),
                }
            }
        }
        let (Some(input), Some(output)) = addresses else {
            return Err(OpenError::NoAccess);
        };
        let mut input = interface.endpoint::<Bulk, In>(input)?;
        let mut output = interface.endpoint::<Bulk, Out>(output)?;
        // Quem usou antes o telefone pode ter saído a meio. Se não der, vê-se ao falar.
        let _ = input.clear_halt().wait();
        let _ = output.clear_halt().wait();
        Ok(Link { input, output })
    }
}

/// Os dois canais abertos. Fecham-se ao largar.
pub struct Link {
    input: Endpoint<Bulk, In>,
    output: Endpoint<Bulk, Out>,
}

impl Link {
    /// O que chegar, à volta de `want` bytes. Vazio se não chegou nada em `wait`: a leitura
    /// continua pedida, e nada se perde.
    ///
    /// # Errors
    /// Se o telefone se desligou.
    pub fn read(&mut self, want: usize, wait: Duration) -> io::Result<Vec<u8>> {
        if self.input.pending() == 0 {
            // O telefone não avisa quando um bloco acaba num pacote cheio: só se pede o que falta.
            let packet = self.input.max_packet_size().max(1);
            let length = want.max(1).next_multiple_of(packet);
            self.input.submit(Buffer::new(length));
        }
        let Some(done) = self.input.wait_next_complete(wait) else {
            return Ok(Vec::new());
        };
        done.status.map_err(lost)?;
        Ok(done.buffer.into_vec())
    }

    /// Envia estes bytes de uma vez.
    ///
    /// # Errors
    /// Se o telefone se desligou ou não os aceitou a tempo.
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.send(bytes)?;
        // Um bloco que acaba num pacote cheio precisa de um vazio a dizer que acabou.
        if bytes.len().is_multiple_of(self.output.max_packet_size()) {
            self.send(&[])?;
        }
        Ok(())
    }

    fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        let done = self.output.transfer_blocking(bytes.to_vec().into(), WRITE);
        done.status.map_err(lost)?;
        if done.actual_len == bytes.len() {
            Ok(())
        } else {
            Err(ErrorKind::WriteZero.into())
        }
    }
}

fn lost(error: TransferError) -> io::Error {
    let kind = match error {
        TransferError::Disconnected => ErrorKind::NotConnected,
        TransferError::Cancelled => ErrorKind::TimedOut,
        _ => ErrorKind::Other,
    };
    io::Error::new(kind, error)
}
