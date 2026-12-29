//! A data, o local e a câmara das imagens, tirados das linhas que uma análise acabou de guardar.

use std::collections::BTreeMap;

use domain_processing::images::{Fields, Image};
use parser_sqlite::wire::{Layout, Owned};
use protocol::Parser;
use storage_sqlite::{CaseDb, ImageData, ImageRecord};

use super::{
    Core, Work,
    analyses::Asked,
    artifacts::{borrowed, content, each_batch},
    cases::change_error,
};
use crate::command::{
    CommandError, ImageCountsView, ImageView, ImagesInput, PlaceView, ReadImagesInput,
};

/// Imagens de cada vez no ecrã.
const PAGE: u32 = 50;
/// O que cabe num pedido ao broker, com folga para o resto da mensagem: umas 5 000 imagens.
const REQUEST: usize = 800_000;

/// Junta os campos de cada imagem que o parser deu por lida. As que ele não chegou a ver ficam por ler.
pub(super) fn derive(file: &mut CaseDb, id: &str, layouts: &[Layout]) -> Result<(), CommandError> {
    let table = |name: &str| layouts.iter().position(|layout| layout.name == name);
    let (Some(images), Some(tags)) = (table("images"), table("exif")) else {
        return Ok(());
    };
    let mut fields: BTreeMap<i64, Fields> = BTreeMap::new();
    each_batch(file, id, tags, false, |_, rows| {
        for row in rows {
            let values = content(&row)?;
            if let [
                Owned::Int(image),
                // O da própria imagem. Uma data de um e um sítio de outro dariam o que nenhum diz.
                Owned::Int(1),
                Owned::Text(group),
                Owned::Int(tag),
                _,
                value,
            ] = &*values
            {
                let group = String::from_utf8_lossy(group);
                let [value] = &*borrowed(std::slice::from_ref(value)) else {
                    continue;
                };
                fields.entry(*image).or_default().add(&group, *tag, value);
            }
        }
        Ok(())
    })?;
    each_batch(file, id, images, false, |file, rows| {
        let mut found = Vec::new();
        for row in rows {
            let values = content(&row)?;
            let [
                Owned::Int(image),
                format,
                Owned::Int(tags),
                Owned::Text(state),
            ] = &*values
            else {
                continue;
            };
            // Contam-se a partir de 1.
            let position = image.checked_sub(1).and_then(|at| u32::try_from(at).ok());
            let Some(position) = position else { continue };
            let read = fields.remove(image).unwrap_or_default().image();
            let format = match format {
                Owned::Text(format) => Some(String::from_utf8_lossy(format).into_owned()),
                _ => None,
            };
            let state = String::from_utf8_lossy(state).into_owned();
            let tags = u32::try_from(*tags).unwrap_or(u32::MAX);
            found.push((position, data(read, state, format, tags)));
        }
        file.add_images(id, &found).map_err(change_error)
    })
}

fn data(image: Image, state: String, format: Option<String>, tags: u32) -> ImageData {
    let taken = image.taken;
    ImageData {
        state,
        format,
        tags,
        taken_kind: taken.as_ref().map(|taken| taken.kind.as_str().to_owned()),
        taken_ms: taken.as_ref().and_then(|taken| taken.time_ms),
        taken_offset: taken.as_ref().and_then(|taken| taken.offset.clone()),
        taken_raw: taken.map(|taken| taken.raw),
        gps_ms: image.gps_time_ms,
        place: image.place,
        altitude: image.altitude,
        make: image.make,
        model: image.model,
        software: image.software,
    }
}

/// `None` se não era uma análise de imagens.
pub(super) fn summary(file: &CaseDb, id: &str) -> Result<Option<ImageCountsView>, CommandError> {
    let counts = file.image_counts(id).map_err(change_error)?;
    Ok((counts.total > 0).then_some(ImageCountsView {
        total: counts.total,
        dated: counts.dated,
        placed: counts.placed,
        with_camera: counts.with_camera,
        bare: counts.bare,
        damaged: counts.damaged,
    }))
}

impl Core {
    /// Lê as próximas imagens por ler de uma importação. Se forem muitas, ficam outras para a seguir.
    pub(super) fn read_images(
        &self,
        work: &mut Work,
        input: &ReadImagesInput,
    ) -> Result<(), CommandError> {
        let asked = Asked {
            parser: Some(Parser::Exif),
            ..Asked::default()
        };
        self.start_analysis(work, &input.case_id, &asked, |file| {
            file.image_source(&input.session_id, REQUEST)
        })
    }

    /// Uma página das imagens de uma análise.
    pub(super) fn job_images(
        &self,
        work: &mut Work,
        input: &ImagesInput,
    ) -> Result<Vec<ImageView>, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let found = case.file.images(&input.job_id, input.skip, PAGE);
        Ok(found.map_err(change_error)?.into_iter().map(view).collect())
    }
}

pub(super) fn view(record: ImageRecord) -> ImageView {
    let ImageRecord {
        object_id,
        path,
        original,
        position,
        data,
    } = record;
    ImageView {
        object_id,
        path,
        original,
        number: position.saturating_add(1),
        state: data.state,
        format: data.format,
        tags: data.tags,
        taken_raw: data.taken_raw,
        taken_kind: data.taken_kind,
        taken_offset: data.taken_offset,
        taken_ms: data.taken_ms,
        gps_ms: data.gps_ms,
        // Seis casas decimais são uns dez centímetros. Em texto, para que chegue ao ecrã tal como é aqui.
        place: data.place.map(|(latitude, longitude)| PlaceView {
            latitude: format!("{latitude:.6}"),
            longitude: format!("{longitude:.6}"),
        }),
        altitude: data.altitude.map(|altitude| format!("{altitude:.0}")),
        make: data.make,
        model: data.model,
        software: data.software,
    }
}
