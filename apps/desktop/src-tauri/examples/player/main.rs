//! VIEW-002: um vídeo e um áudio tocam numa janela verdadeira, com a CSP do produto, servidos aos pedaços.
//!
//! `cargo run -p forensight-desktop --example player --features tauri/custom-protocol`, depois de
//! `npm run build`. Não usa o broker nem as chaves de ninguém: os ficheiros são estes, e a pasta de dados é
//! outra.

#![forbid(unsafe_code)]

#[path = "../../src/media.rs"]
mod media;

use std::{fs, path::Path, process::ExitCode, thread, time::Duration};

use app_services::MediaPart;
use tauri::{Manager, WebviewWindowBuilder};

/// Vai dentro do vídeo: se aparecer no disco, a janela guardou-o.
const MARK: &[u8] = b"FORENSIGHT-VIEW-002-MARCA";
const PART: usize = 512 * 1024;

/// O mesmo vídeo, com o índice depois de 3 MiB: quem o toca tem de saltar para lá.
fn video() -> Vec<u8> {
    let small = include_bytes!("video.mp4");
    let index = small.windows(4).rposition(|name| name == b"moov");
    let (start, index) = small.split_at(index.unwrap_or(4) - 4);
    let padding = MARK.repeat((3 << 20) / MARK.len());
    let length = u32::try_from(padding.len() + 8).unwrap_or(8).to_be_bytes();
    [start, &length, b"free", &padding, index].concat()
}

/// Um tom de dez segundos, sem compressão: perto de 1 MiB.
fn sound() -> Vec<u8> {
    const RATE: u32 = 48_000;
    let samples: Vec<u8> = (0..RATE * 10)
        .flat_map(|at| (if at / 60 % 2 == 0 { 4000_i16 } else { -4000 }).to_le_bytes())
        .collect();
    let length = u32::try_from(samples.len()).unwrap_or(0);
    let mut file = b"RIFF".to_vec();
    file.extend((length + 36).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 2).to_le_bytes());
    file.extend(b"\x02\0\x10\0data");
    file.extend(length.to_le_bytes());
    file.extend(samples);
    file
}

/// Os ficheiros da pasta que têm a marca, e quantos não se conseguiram ler.
fn marked(folder: &Path, found: &mut Vec<String>, unread: &mut u32) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            marked(&path, found, unread);
            continue;
        }
        match fs::read(&path) {
            Ok(content) if content.windows(MARK.len()).any(|part| part == MARK) => {
                found.push(path.display().to_string());
            }
            Ok(_) => {}
            Err(_) => *unread += 1,
        }
    }
}

fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let (video, sound) = (video(), sound());
    let mut context = tauri::generate_context!();
    context.config_mut().identifier = "mz.forensight.player".to_owned();
    let windows = std::mem::take(&mut context.config_mut().app.windows);
    let window = windows.into_iter().next().ok_or("no window")?;

    let app = tauri::Builder::default()
        .register_uri_scheme_protocol(media::SCHEME, move |_, request| {
            println!("{} {:?}", request.uri(), request.headers().get("range"));
            media::answer(&request, |input, offset| {
                let content = match &*input.object_id {
                    "video" => &video[..],
                    "som" => &sound,
                    _ => include_bytes!("voz.ogg"),
                };
                let rest = content
                    .get(usize::try_from(offset).ok()?..)
                    .unwrap_or_default();
                Some(MediaPart {
                    size: content.len() as u64,
                    bytes: rest.get(..PART).unwrap_or(rest).to_vec(),
                })
            })
        })
        .setup(move |app| {
            WebviewWindowBuilder::from_config(app, &window)?
                .initialization_script(include_str!("check.js"))
                .on_document_title_changed(|window, title| {
                    let Some(results) = title.strip_prefix("RESULTADO|") else {
                        return;
                    };
                    println!("{}", results.replace('|', "\n"));
                    let (mut found, mut unread) = (Vec::new(), 0);
                    let paths = window.path();
                    for folder in [paths.app_local_data_dir(), paths.app_cache_dir()] {
                        marked(&folder.unwrap_or_default(), &mut found, &mut unread);
                    }
                    println!("no disco: {found:?}; por ler: {unread}");
                    // O macOS só lê Ogg a partir do 15.4; as mensagens de voz do WhatsApp são Ogg.
                    let expected = |line: &str| cfg!(windows) || !line.contains(".ogg:");
                    let mut lines = results.split('|').filter(|line| expected(line));
                    let good = lines.all(|line| line.ends_with(": sim"));
                    window
                        .app_handle()
                        .exit(i32::from(!good || !found.is_empty()));
                })
                .build()?;
            let handle = app.handle().clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(90));
                eprintln!("a janela não respondeu");
                handle.exit(2);
            });
            Ok(())
        })
        .build(context)?;
    let code = app.run_return(|_, _| ());
    Ok(ExitCode::from(u8::try_from(code).unwrap_or(1)))
}
