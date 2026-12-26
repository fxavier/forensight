//! Ver no ecrã um ficheiro selado (ADR-025).
//!
//! Aqui só passa a cópia que o broker fez. Ver não fica na custódia, como abrir uma conversa também não: a
//! evidência não muda, nem sai do cofre.

use protocol::{MEDIA_PREVIEW, PreviewFailure, PreviewRequest, PreviewResponse};

use super::{Core, Work, analyses::parse_source, cases::change_error, imports::parse_id};
use crate::{
    command::{CommandError, CommandErrorCode, MediaInput, PreviewPicture, PreviewView},
    keys::ask,
};

impl Core {
    /// O que o broker precisa para abrir um ficheiro selado, se quem pede é membro do caso e a importação não
    /// foi anulada.
    pub(super) fn media_request(
        &self,
        work: &mut Work,
        input: &MediaInput,
    ) -> Result<PreviewRequest, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let source = case.file.analysis_source(&input.object_id);
        let source = source.map_err(change_error)?;
        let source = source.ok_or(CommandErrorCode::NothingToAnalyse)?;
        Ok(PreviewRequest {
            case_id: parse_id(&input.case_id)?,
            case_key_version: case.copy.key_version,
            wrapped_key: case.copy.wrapped_key,
            source: parse_source(&source.object)?,
        })
    }

    pub(super) fn preview_media(
        &self,
        request: &PreviewRequest,
    ) -> Result<PreviewView, CommandError> {
        let PreviewResponse { image, failure } = ask(&*self.broker, MEDIA_PREVIEW, request)?;
        Ok(PreviewView {
            image: image.map(|image| PreviewPicture {
                width: image.width,
                height: image.height,
                jpeg: image.jpeg,
            }),
            failure: failure.map(PreviewFailure::as_str).map(str::to_owned),
        })
    }
}
