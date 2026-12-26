//! O telefone ligado por USB: ver o que há nele, e escolher o que se extrai.
//!
//! O resto é uma importação como as outras. Um telefone é só outra origem.

use std::{collections::BTreeMap, thread, time::Duration};

use protocol::{
    DEVICE_PART, DEVICE_SCAN, DeviceArea, DeviceFailure, DeviceInfo, DevicePlan, FoundItem, Id,
    MAX_SCAN, OmittedArea, Payload, PlanItem, ScanPart, ScanPartRequest, ScanRequest,
};

use super::{
    Core,
    imports::new_id,
    scan::{Source, group},
};
use crate::{
    command::{Command, CommandError, CommandErrorCode, DeviceAreaView, DeviceView, IphoneView},
    keys::ask,
};

/// De quanto em quanto se pergunta por mais.
const POLL: Duration = Duration::from_millis(200);

#[derive(Clone)]
pub(super) struct Device {
    pub info: DeviceInfo,
    /// O relógio deste computador, quando se viu o do telefone.
    pub workstation_clock_ms: Option<i64>,
}

impl Core {
    /// Vê o que há no telefone ligado. Demora, e pode esperar por quem tem de aceitar no ecrã dele: não
    /// ocupa a vez dos outros comandos.
    pub(super) fn scan_device(&self) -> Result<(String, Source), CommandError> {
        self.check(&Command::SelectDevice)?;
        let user_id = self.session()?.user_id;
        let scan_id = Id::random();
        let _: Payload = ask(&*self.broker, DEVICE_SCAN, &ScanRequest { scan_id })?;
        let mut text = String::new();
        let mut workstation_clock_ms = None;
        loop {
            // Quem pediu pode ter saído ou bloqueado a sessão.
            self.check(&Command::SelectDevice)?;
            if self.session()?.user_id != user_id {
                return Err(CommandErrorCode::NotAuthenticated.into());
            }
            let offset = text.len();
            let request = ScanPartRequest { scan_id, offset };
            let part: ScanPart = ask(&*self.broker, DEVICE_PART, &request)?;
            if let Some(failure) = part.failure {
                return Err(refusal(failure).into());
            }
            if text.is_empty() && !part.text.is_empty() {
                workstation_clock_ms = protocol::unix_ms(self.clock.now().wall.into());
            }
            text.push_str(&part.text);
            if text.len() > MAX_SCAN {
                return Err(CommandErrorCode::TooManyFiles.into());
            }
            if part.done {
                break;
            }
            if part.text.is_empty() {
                thread::sleep(POLL);
            }
        }
        Ok((user_id, source(&text, workstation_clock_ms)?))
    }
}

const fn refusal(failure: DeviceFailure) -> CommandErrorCode {
    match failure {
        DeviceFailure::NotFound => CommandErrorCode::DeviceNotFound,
        DeviceFailure::AppleServiceMissing => CommandErrorCode::AppleServiceMissing,
        DeviceFailure::SeveralDevices => CommandErrorCode::SeveralDevices,
        DeviceFailure::NotAuthorised => CommandErrorCode::DeviceNotAuthorised,
        DeviceFailure::Busy => CommandErrorCode::DeviceBusy,
        DeviceFailure::NoAccess => CommandErrorCode::DeviceNoAccess,
        DeviceFailure::TooManyFiles => CommandErrorCode::TooManyFiles,
        DeviceFailure::Lost | DeviceFailure::OtherDevice | DeviceFailure::WorkerFailed => {
            CommandErrorCode::DeviceLost
        }
    }
}

pub(super) fn source(
    text: &str,
    workstation_clock_ms: Option<i64>,
) -> Result<Source, CommandError> {
    let lost = CommandErrorCode::DeviceLost;
    let mut lines = text.lines();
    let info = lines.next().ok_or(lost)?;
    let info: DeviceInfo = serde_json::from_str(info).map_err(|_| lost)?;
    let mut items = Vec::new();
    for line in lines {
        let found: FoundItem = serde_json::from_str(line).map_err(|_| lost)?;
        items.push(PlanItem {
            plan_item_id: new_id()?,
            path: found.path,
            size_bytes: found.size_bytes,
            modified_at_ms: found.modified_at_ms,
            group_id: None,
            rejected: found.rejected,
        });
    }
    group(&mut items)?;
    let name = format!("{} {}", info.manufacturer, info.model);
    let path = match &info.iphone {
        Some(iphone) => iphone.path(""),
        None => format!("android://{}", info.serial),
    };
    Ok(Source {
        path,
        name: name.trim().to_owned(),
        items,
        device: Some(Device {
            info,
            workstation_clock_ms,
        }),
    })
}

/// Se entra no plano. Uma pasta que não se conseguiu abrir podia ter de tudo: entra sempre que se escolhe
/// alguma parte com ficheiros.
fn is_chosen(item: &PlanItem, areas: &[DeviceArea]) -> bool {
    areas.contains(&DeviceArea::of(&item.path))
        || item.rejected.is_some()
            && item.path.ends_with('/')
            && areas.iter().any(|area| *area != DeviceArea::Records)
}

/// O que se escolheu, e o que fica no telefone.
pub(super) fn choose(
    device: &Device,
    items: &[PlanItem],
    areas: &[DeviceArea],
) -> (Vec<PlanItem>, DevicePlan) {
    // De um iPhone vai tudo, ou nada.
    let whole = device.info.iphone.is_some();
    let (chosen, left): (Vec<_>, Vec<_>) = items
        .iter()
        .partition(|item| whole || is_chosen(item, areas));
    let omitted = totals(left)
        .into_iter()
        .filter(|(_, found)| found.files + found.rejected > 0)
        .map(|(area, found)| OmittedArea {
            area,
            files: found.files,
            size_bytes: found.size_bytes,
            rejected: found.rejected,
        });
    let plan = DevicePlan {
        device: device.info.clone(),
        workstation_clock_ms: device.workstation_clock_ms,
        omitted: omitted.collect(),
        temporary_password: false,
    };
    (chosen.into_iter().cloned().collect(), plan)
}

#[derive(Default)]
struct Total {
    /// Os que se podem ler, e quantos bytes têm.
    files: u64,
    size_bytes: u64,
    rejected: u64,
}

/// O que há em cada parte.
fn totals<'a>(items: impl IntoIterator<Item = &'a PlanItem>) -> BTreeMap<DeviceArea, Total> {
    let mut totals: BTreeMap<_, Total> =
        DeviceArea::ALL.map(|area| (area, Total::default())).into();
    for item in items {
        let total = totals.entry(DeviceArea::of(&item.path)).or_default();
        if item.rejected.is_some() {
            total.rejected += 1;
        } else {
            total.files += 1;
            total.size_bytes = total.size_bytes.saturating_add(item.size_bytes);
        }
    }
    totals
}

/// O telefone, para o ecrã. `areas` são as partes escolhidas.
pub(super) fn view(device: &Device, items: &[PlanItem], areas: &[DeviceArea]) -> DeviceView {
    let info = device.info.clone();
    // O que entra no plano com outra parte não fica no telefone.
    let shown = items
        .iter()
        .filter(|item| areas.contains(&DeviceArea::of(&item.path)) || !is_chosen(item, areas));
    let totals = totals(shown).into_iter();
    // Um iPhone não se escolhe por partes.
    let totals = totals.filter(|_| info.iphone.is_none());
    DeviceView {
        manufacturer: info.manufacturer,
        model: info.model,
        android_version: info.android_version,
        security_patch: info.security_patch,
        serial: info.serial,
        clock_ms: info.clock_ms,
        workstation_clock_ms: device.workstation_clock_ms,
        areas: totals
            .map(|(area, found)| DeviceAreaView {
                area,
                files: found.files,
                size_bytes: found.size_bytes,
                rejected: found.rejected,
                chosen: areas.contains(&area),
            })
            .collect(),
        iphone: info.iphone.map(|iphone| IphoneView {
            ios_version: iphone.ios_version,
            encrypts_backup: iphone.encrypts_backup,
            used_bytes: iphone.used_bytes,
        }),
    }
}
