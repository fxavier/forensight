//! Entrega à janela, aos pedaços, o vídeo ou o áudio que a pessoa abriu (ADR-025).
//!
//! Cada pedaço é um comando, com a sua verificação de sessão: bloquear pára o que está a tocar. A janela só o
//! pode usar para tocar, porque a CSP só abre este esquema para isso, e o tipo é sempre de vídeo ou de áudio.

use app_services::{MediaInput, MediaPart, media_type};
use tauri::{
    Manager, Runtime, WebviewWindowBuilder,
    http::{Request, Response, StatusCode, header},
    utils::config::WindowConfig,
};

/// Em Windows, o WebView2 chama-lhe `http://forensight-media.localhost`.
pub const SCHEME: &str = "forensight-media";

/// A janela da configuração, que nunca descarrega nada: o menu de quem toca um vídeo guardava-o em claro, sem a
/// permissão de exportar e sem ficar na custódia.
pub fn window<'a, R: Runtime, M: Manager<R>>(
    manager: &'a M,
    config: &WindowConfig,
) -> tauri::Result<WebviewWindowBuilder<'a, R, M>> {
    Ok(WebviewWindowBuilder::from_config(manager, config)?.on_download(|_, _| false))
}

/// Responde a um pedido da janela. `read` dá os bytes a partir de uma posição, ou `None` se não os pode dar.
pub fn answer(
    request: &Request<Vec<u8>>,
    read: impl FnOnce(MediaInput, u64) -> Option<MediaPart>,
) -> Response<Vec<u8>> {
    let refuse = |status| {
        let mut response = Response::new(Vec::new());
        *response.status_mut() = status;
        response
    };
    let Some((input, mime)) = target(request.uri().path()) else {
        return refuse(StatusCode::NOT_FOUND);
    };
    let range = request.headers().get(header::RANGE);
    let Some((start, end)) = range.map_or(Some((0, None)), |range| parse(range.to_str().ok()?))
    else {
        return refuse(StatusCode::RANGE_NOT_SATISFIABLE);
    };
    let Some(MediaPart { size, mut bytes }) = read(input, start) else {
        return refuse(StatusCode::NOT_FOUND);
    };
    if let Some(end) = end {
        let wanted = end.saturating_sub(start).saturating_add(1);
        bytes.truncate(usize::try_from(wanted).unwrap_or(usize::MAX));
    }
    if bytes.is_empty() {
        return refuse(StatusCode::RANGE_NOT_SATISFIABLE);
    }
    let last = start.saturating_add(bytes.len() as u64).saturating_sub(1);
    // Também sem `Range`, e com menos do que se pediu: quem toca pede o resto.
    Response::builder()
        .status(StatusCode::PARTIAL_CONTENT)
        .header(header::CONTENT_TYPE, mime)
        .header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{last}/{size}"),
        )
        .header(header::CONTENT_LENGTH, bytes.len())
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(bytes)
        .unwrap_or_else(|_| refuse(StatusCode::INTERNAL_SERVER_ERROR))
}

/// `/<caso>.<objeto>.<formato>`. Um formato trocado só dá outro tipo de vídeo ou de áudio.
fn target(path: &str) -> Option<(MediaInput, &'static str)> {
    let mut parts = path.strip_prefix('/')?.split('.');
    let (case_id, object_id, format) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let input = MediaInput {
        case_id: case_id.to_owned(),
        object_id: object_id.to_owned(),
    };
    Some((input, media_type(format)?))
}

/// `bytes=<início>-[<fim>]`: a única forma que quem toca usa.
fn parse(range: &str) -> Option<(u64, Option<u64>)> {
    let (start, end) = range.strip_prefix("bytes=")?.split_once('-')?;
    let start = start.parse().ok()?;
    if end.is_empty() {
        return Some((start, None));
    }
    let end = end.parse().ok()?;
    (end >= start).then_some((start, Some(end)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTENT: &[u8] = b"0123456789";

    /// Dá no máximo quatro bytes de cada vez.
    fn ask(path: &str, range: Option<&str>) -> Response<Vec<u8>> {
        let mut request = Request::builder().uri(format!("{SCHEME}://localhost{path}"));
        if let Some(range) = range {
            request = request.header(header::RANGE, range);
        }
        answer(&request.body(Vec::new()).unwrap(), |input, offset| {
            assert_eq!((&*input.case_id, &*input.object_id), ("c", "o"));
            let from = usize::try_from(offset)
                .unwrap_or(usize::MAX)
                .min(CONTENT.len());
            let bytes = CONTENT[from..].iter().take(4).copied().collect();
            Some(MediaPart {
                size: CONTENT.len() as u64,
                bytes,
            })
        })
    }

    #[test]
    fn a_player_gets_the_part_it_asked_for() {
        for (range, content, described) in [
            (None, "0123", "bytes 0-3/10"),
            (Some("bytes=0-1"), "01", "bytes 0-1/10"),
            (Some("bytes=2-"), "2345", "bytes 2-5/10"),
            (Some("bytes=8-9"), "89", "bytes 8-9/10"),
            (Some("bytes=8-99"), "89", "bytes 8-9/10"),
        ] {
            let response = ask("/c.o.mp4", range);
            assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
            assert_eq!(response.body(), content.as_bytes(), "{range:?}");
            let headers = response.headers();
            assert_eq!(headers[header::CONTENT_RANGE], described);
            assert_eq!(headers[header::CONTENT_TYPE], "video/mp4");
            assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
            assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        }
        for range in [
            "bytes=10-",
            "bytes=5-2",
            "bytes=-5",
            "bytes=0-1,4-5",
            "x",
            "bytes=99999999999999999999-",
        ] {
            let response = ask("/c.o.mp4", Some(range));
            assert_eq!(
                response.status(),
                StatusCode::RANGE_NOT_SATISFIABLE,
                "{range}"
            );
            assert!(response.body().is_empty());
        }
    }

    #[test]
    fn nothing_else_is_served() {
        for path in [
            "/",
            "/c.o",
            "/c.o.html",
            "/c.o.svg",
            "/c.o.mp4.html",
            "/c/o.mp4/",
        ] {
            assert_eq!(ask(path, None).status(), StatusCode::NOT_FOUND, "{path}");
        }
        // Sessão bloqueada, caso alheio, importação anulada: para a janela, não há nada.
        let request = Request::builder().uri("x://localhost/c.o.mp4");
        let response = answer(&request.body(Vec::new()).unwrap(), |_, _| None);
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}
