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
    command::{Command, CommandError, CommandErrorCode, DeviceAreaView, DeviceView},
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

fn source(text: &str, workstation_clock_ms: Option<i64>) -> Result<Source, CommandError> {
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
    Ok(Source {
        path: format!("android://{}", info.serial),
        name: name.trim().to_owned(),
        items,
        device: Some(Device {
            info,
            workstation_clock_ms,
        }),
    })
}

/// O que se escolheu, e o que fica no telefone. Uma pasta que não se conseguiu abrir podia ter de tudo:
/// fica sempre que se escolhe alguma parte com ficheiros.
pub(super) fn choose(
    device: &Device,
    items: &[PlanItem],
    areas: &[DeviceArea],
) -> (Vec<PlanItem>, DevicePlan) {
    let files = areas.iter().any(|area| *area != DeviceArea::Records);
    let chosen = |item: &&PlanItem| {
        areas.contains(&DeviceArea::of(&item.path))
            || files && item.rejected.is_some() && item.path.ends_with('/')
    };
    let omitted = totals(items)
        .into_iter()
        .filter(|(area, (files, _))| !areas.contains(area) && *files > 0)
        .map(|(area, (files, size_bytes))| OmittedArea {
            area,
            files,
            size_bytes,
        });
    let plan = DevicePlan {
        device: device.info.clone(),
        workstation_clock_ms: device.workstation_clock_ms,
        omitted: omitted.collect(),
    };
    (items.iter().filter(chosen).cloned().collect(), plan)
}

/// Quantos ficheiros se podem ler em cada parte, e quantos bytes têm.
fn totals(items: &[PlanItem]) -> BTreeMap<DeviceArea, (u64, u64)> {
    let mut totals: BTreeMap<_, (u64, u64)> = DeviceArea::ALL.map(|area| (area, (0, 0))).into();
    for item in items.iter().filter(|item| item.rejected.is_none()) {
        let (files, bytes) = totals.entry(DeviceArea::of(&item.path)).or_default();
        *files += 1;
        *bytes = bytes.saturating_add(item.size_bytes);
    }
    totals
}

/// O telefone, para o ecrã. `areas` são as partes escolhidas.
pub(super) fn view(device: &Device, items: &[PlanItem], areas: &[DeviceArea]) -> DeviceView {
    let info = device.info.clone();
    let totals = totals(items).into_iter();
    DeviceView {
        manufacturer: info.manufacturer,
        model: info.model,
        android_version: info.android_version,
        security_patch: info.security_patch,
        serial: info.serial,
        clock_ms: info.clock_ms,
        workstation_clock_ms: device.workstation_clock_ms,
        areas: totals
            .map(|(area, (files, size_bytes))| DeviceAreaView {
                area,
                files,
                size_bytes,
                chosen: areas.contains(&area),
            })
            .collect(),
    }
}
