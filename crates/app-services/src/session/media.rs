//! Ver no ecrã um ficheiro selado (ADR-025).
//!
//! De uma imagem só passa a cópia que o broker fez. Um vídeo ou um áudio passa tal como veio, aos pedaços, e
//! só depois de a pessoa o abrir. Ver não fica na custódia, como abrir uma conversa também não: a evidência
//! não muda, nem sai do cofre.

use std::sync::MutexGuard;

use protocol::{
    MEDIA_PREVIEW, MEDIA_READ, MediaReadRequest, MediaReadResponse, PreviewFailure, PreviewRequest,
    PreviewResponse,
};

use super::{Core, Work, analyses::parse_source, cases::change_error, imports::parse_id};
use crate::{
    command::{
        CommandError, CommandErrorCode, MediaInput, MediaPart, OpenedMedia, PreviewPicture,
        PreviewView, SessionState,
    },
    keys::ask,
};

/// Os formatos que se deixa a janela tentar tocar. Nenhum deles é uma página nem uma imagem.
const FORMATS: [(&str, &str); 11] = [
    ("3gp", "video/3gpp"),
    ("aac", "audio/aac"),
    ("amr", "audio/amr"),
    ("caf", "audio/x-caf"),
    ("flac", "audio/flac"),
    ("mov", "video/quicktime"),
    ("mp3", "audio/mpeg"),
    ("mp4", "video/mp4"),
    ("ogg", "audio/ogg"),
    ("wav", "audio/wav"),
    ("webm", "video/webm"),
];

/// O tipo com que se entrega à janela um ficheiro deste formato.
#[must_use]
pub fn media_type(format: &str) -> Option<&'static str> {
    let mut formats = FORMATS.iter();
    formats
        .find(|(name, _)| *name == format)
        .map(|(_, mime)| *mime)
}

/// O formato pelo princípio do ficheiro. O nome e o que a mensagem diz podem mentir.
fn format(head: &[u8]) -> Option<&'static str> {
    let brand = head.get(8..12).unwrap_or_default();
    Some(match head {
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => match brand {
            [b'3', b'g', ..] => "3gp",
            b"qt  " => "mov",
            // Imagens, que têm outro caminho.
            b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx" | b"mif1" | b"msf1"
            | b"avif" | b"avis" => return None,
            _ => "mp4",
        },
        // Um QuickTime antigo não diz a marca.
        [_, _, _, _, b'm', b'o', b'o', b'v', ..]
        | [_, _, _, _, b'm', b'd', b'a', b't', ..]
        | [_, _, _, _, b'w', b'i', b'd', b'e', ..] => "mov",
        [0x1a, 0x45, 0xdf, 0xa3, ..] => "webm",
        [b'O', b'g', b'g', b'S', ..] => "ogg",
        [b'R', b'I', b'F', b'F', ..] if brand == b"WAVE" => "wav",
        [b'#', b'!', b'A', b'M', b'R', ..] => "amr",
        [b'f', b'L', b'a', b'C', ..] => "flac",
        [b'c', b'a', b'f', b'f', ..] => "caf",
        [b'I', b'D', b'3', ..] => "mp3",
        [0xff, second, ..] if second & 0xf6 == 0xf0 => "aac",
        // Só a camada III: `ff fe` é também o princípio de um texto em UTF-16.
        [0xff, second, ..] if second & 0xe6 == 0xe2 => "mp3",
        _ => return None,
    })
}

impl Core {
    /// Pede ao broker o conteúdo de um ficheiro, sem prender os outros comandos, e só o dá a quem o pediu.
    pub(super) fn media<T>(
        &self,
        mut work: MutexGuard<'_, Work>,
        input: &MediaInput,
        ask: impl FnOnce(&PreviewRequest) -> Result<T, CommandError>,
    ) -> Result<T, CommandError> {
        let user_id = self.session()?.user_id;
        let request = self.media_request(&mut work, input)?;
        drop(work);
        let answer = ask(&request);
        // Entretanto pode ter-se bloqueado, ou ter entrado outra pessoa.
        if !matches!(self.session_state(), SessionState::Active(_))
            || self.session()?.user_id != user_id
        {
            return Err(CommandErrorCode::SessionLocked.into());
        }
        answer
    }

    /// O que o broker precisa para abrir um ficheiro selado, se quem pede é membro do caso e a importação não
    /// foi anulada.
    fn media_request(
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

    /// Vê pelo princípio do ficheiro se é um dos que a janela pode tentar tocar.
    pub(super) fn open_media(&self, file: &PreviewRequest) -> Result<OpenedMedia, CommandError> {
        let (format, failure) = match self.read(file, 0)? {
            Ok(part) => match format(&part.bytes) {
                Some(format) => (Some(format.to_owned()), None),
                None => (None, Some(PreviewFailure::UnknownFormat)),
            },
            Err(failure) => (None, Some(failure)),
        };
        Ok(OpenedMedia {
            format,
            failure: failure.map(PreviewFailure::as_str).map(str::to_owned),
        })
    }

    pub(super) fn read_media(
        &self,
        file: &PreviewRequest,
        offset: u64,
    ) -> Result<MediaPart, CommandError> {
        // Já se tinha aberto: a janela só diz que deixou de o conseguir ler.
        self.read(file, offset)?
            .map_err(|_| CommandErrorCode::NothingToAnalyse.into())
    }

    fn read(
        &self,
        file: &PreviewRequest,
        offset: u64,
    ) -> Result<Result<MediaPart, PreviewFailure>, CommandError> {
        let request = MediaReadRequest {
            file: file.clone(),
            offset,
        };
        let MediaReadResponse { part, failure } = ask(&*self.broker, MEDIA_READ, &request)?;
        let Some(part) = part else {
            return Ok(Err(failure.unwrap_or(PreviewFailure::Failed)));
        };
        let bytes = part.decode().ok_or(CommandErrorCode::InternalError)?;
        Ok(Ok(MediaPart {
            size: part.size,
            bytes,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_content_says_the_format() {
        let cases: [(&[u8], Option<&str>); 18] = [
            (b"\0\0\0\x18ftypmp42\0\0\0\0", Some("mp4")),
            (b"\0\0\0\x18ftypM4A \0\0\0\0", Some("mp4")),
            (b"\0\0\0\x18ftyp3gp4\0\0\0\0", Some("3gp")),
            (b"\0\0\0\x14ftypqt  \0\0\0\0", Some("mov")),
            (b"\0\0\0\x18ftypheic\0\0\0\0", None),
            (b"\0\0\0\x08wide\0\0\0\0mdat", Some("mov")),
            (b"\x1a\x45\xdf\xa3\0", Some("webm")),
            (b"OggS\0\x02", Some("ogg")),
            (b"RIFF\0\0\0\0WAVEfmt ", Some("wav")),
            (b"RIFF\0\0\0\0WEBPVP8 ", None),
            (b"#!AMR\n", Some("amr")),
            (b"ID3\x04", Some("mp3")),
            (b"\xff\xfb\x90\x64", Some("mp3")),
            (b"\xff\xf1\x50\x80", Some("aac")),
            (b"\xff\xd8\xff\xe0", None),
            (b"\xff\xfeO\0l\0", None),
            (b"\xff\xff\xff\xff", None),
            (b"<html><script>", None),
        ];
        for (head, expected) in cases {
            assert_eq!(format(head), expected, "{head:?}");
            if let Some(name) = expected {
                let mime = media_type(name).unwrap();
                assert!(mime.starts_with("audio/") || mime.starts_with("video/"));
            }
        }
        assert_eq!((format(b""), format(b"RIFF")), (None, None));
        assert_eq!(media_type("html"), None);
    }
}
