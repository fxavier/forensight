//! VIEW-002: um vídeo e um áudio tocam numa janela verdadeira, com a CSP do produto, servidos aos pedaços.
//!
//! `cargo run -p forensight-desktop --example player --features tauri/custom-protocol`, depois de
//! `npm run build`. Não usa o broker nem as chaves de ninguém: os ficheiros são estes, e a pasta de dados é
//! outra.

#![forbid(unsafe_code)]

#[path = "../../src/media.rs"]
mod media;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    thread,
    time::Duration,
};

use app_services::MediaPart;
use tauri::Manager;

/// Vai dentro do vídeo: se aparecer no disco, a janela guardou-o.
const MARK: &[u8] = b"FORENSIGHT-VIEW-002-MARCA";
/// O que a janela diz a quem a abriu.
const FOLDER: &str = "pasta: ";
const DOWNLOAD: &str = "transferência: ";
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

/// O que se viu no disco.
#[derive(Debug, Default)]
struct Disk {
    marked: Vec<PathBuf>,
    read: u32,
    /// Com os nomes, para se saber o que ficou preso.
    unread: Vec<PathBuf>,
}

impl Disk {
    fn look(&mut self, folder: &Path) {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                self.look(&path);
                continue;
            }
            match fs::read(&path) {
                Ok(content) => {
                    self.read += 1;
                    if content.windows(MARK.len()).any(|part| part == MARK) {
                        self.marked.push(path);
                    }
                }
                Err(_) => self.unread.push(path),
            }
        }
    }
}

/// A janela, até a página dizer o que conseguiu.
fn window() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let (video, sound) = (video(), sound());
    let mut context = tauri::generate_context!();
    context.config_mut().identifier = "mz.forensight.player".to_owned();
    let window = context.config().app.windows.first().cloned();
    let window = window.ok_or("no window")?;

    let app = tauri::Builder::default()
        .register_uri_scheme_protocol(media::SCHEME, move |_, request| {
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
            // A mesma janela do produto, com quem a experimenta.
            media::window(app, &window)?
                .initialization_script(include_str!("check.js"))
                .on_document_title_changed(|window, title| {
                    let Some(results) = title.strip_prefix("RESULTADO|") else {
                        return;
                    };
                    println!("{}", results.replace('|', "\n"));
                    // O macOS só lê Ogg a partir do 15.4; as mensagens de voz do WhatsApp são Ogg.
                    let expected = |line: &str| cfg!(windows) || !line.contains(".ogg:");
                    let mut lines = results.split('|').filter(|line| expected(line));
                    let good = lines.all(|line| line.ends_with(": sim"));
                    window.app_handle().exit(i32::from(!good));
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
    // Quem procura é o outro processo, depois de este acabar.
    let paths = app.path();
    let download = paths.download_dir()?.join("forensight-view-002.txt");
    println!("{FOLDER}{}", paths.app_local_data_dir()?.display());
    println!("{FOLDER}{}", paths.app_cache_dir()?.display());
    println!("{DOWNLOAD}{}", download.display());
    // Uma que tenha ficado de outra vez não conta.
    let _ = fs::remove_file(&download);
    let code = app.run_return(|_, _| ());
    Ok(ExitCode::from(u8::try_from(code).unwrap_or(1)))
}

/// Abre a janela noutro processo, e procura no disco quando ele já largou os seus ficheiros.
fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
    if env::args().nth(1).as_deref() == Some("janela") {
        return window();
    }
    let mut child = Command::new(env::current_exe()?);
    let output = child.arg("janela").stderr(Stdio::inherit()).output()?;
    let said = String::from_utf8_lossy(&output.stdout);
    println!("{said}");
    let folders: Vec<_> = said
        .lines()
        .filter_map(|line| line.strip_prefix(FOLDER))
        .collect();
    let download = said.lines().find_map(|line| line.strip_prefix(DOWNLOAD));
    let downloaded = Path::new(download.ok_or("the window did not start")?).exists();

    // Os processos do WebView2 acabam um pouco depois.
    let mut disk = Disk::default();
    for _ in 0..30 {
        disk = Disk::default();
        folders
            .iter()
            .for_each(|folder| disk.look(Path::new(folder)));
        if disk.unread.is_empty() {
            break;
        }
        thread::sleep(Duration::from_secs(1));
    }
    println!("no disco: {disk:?}; descarregado: {downloaded}");
    // No macOS, uma janela privada pode não criar pasta nenhuma. Em Windows, sem ficheiros é porque não se procurou.
    let looked = disk.unread.is_empty() && (disk.read > 0 || !cfg!(windows));
    let good = output.status.success() && looked && !downloaded && disk.marked.is_empty();
    Ok(if good {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
