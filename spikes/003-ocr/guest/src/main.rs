//! Lê o texto de uma imagem. Código descartável do spike 003.
//!
//! Fontes: 0 imagem, 1 opções, 2 modelo de deteção, 3 modelo de reconhecimento, 4 alfabeto (um por linha).
//! Saída: uma linha por linha de texto, `confiança TAB cantos TAB texto`, por ordem de leitura.

use std::error::Error;

use image::{ImageReader, Limits, RgbImage};
use ocrs::{ImageSource, OcrEngine, OcrEngineParams};
use rten::{Model, ModelOptions};
use rten_imageproc::{PointF, RetrievalMode, RotatedRect, find_contours};
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, NdTensorView};

mod host;

type Res<T> = Result<T, Box<dyn Error>>;

/// Uma linha encontrada: o centro, a direção do texto (com x ≥ 0), o comprimento e a altura.
#[derive(Clone, Copy)]
struct Caixa {
    cx: f32,
    cy: f32,
    dx: f32,
    dy: f32,
    w: f32,
    h: f32,
}

struct Linha {
    caixa: Caixa,
    texto: String,
    conf: f32,
}

struct Opcoes {
    /// `a` ou `b`.
    candidato: String,
    /// `ocrs` ou `pp`.
    detecao: String,
    lado: f32,
    limiar: f32,
    limiar_caixa: f32,
    folga: f32,
    corte: f32,
    /// Largura mínima da entrada do reconhecimento, preenchida com cinzento.
    minimo: usize,
}

impl Opcoes {
    fn ler(texto: &str) -> Res<Self> {
        let campo = |nome: &str| {
            texto
                .split_whitespace()
                .find_map(|p| p.split_once('=').filter(|(n, _)| *n == nome).map(|(_, v)| v.to_owned()))
                .ok_or(format!("falta a opção {nome}"))
        };
        Ok(Self {
            candidato: campo("candidato")?,
            detecao: campo("detecao")?,
            lado: campo("lado")?.parse()?,
            limiar: campo("limiar")?.parse()?,
            limiar_caixa: campo("limiar_caixa")?.parse()?,
            folga: campo("folga")?.parse()?,
            corte: campo("corte")?.parse()?,
            minimo: campo("minimo")?.parse()?,
        })
    }
}

fn main() {
    if let Err(erro) = ler() {
        host::emit(format!("ERRO\t{erro}\n").as_bytes());
        // O anfitrião tem de o ver como falha, e não como «sem texto».
        std::process::abort();
    }
}

fn ler() -> Res<()> {
    let opcoes = Opcoes::ler(std::str::from_utf8(&host::fonte(1)?)?)?;
    let imagem = descodificar(host::fonte(0)?)?;
    let mut linhas = match (opcoes.candidato.as_str(), opcoes.detecao.as_str()) {
        ("a", _) => candidato_a(&imagem)?,
        (_, "ocrs") => reconhecer(&imagem, &detetar_ocrs(&imagem)?, &opcoes)?,
        _ => reconhecer(&imagem, &detetar_pp(&imagem, &opcoes)?, &opcoes)?,
    };
    linhas.retain(|l| l.conf >= opcoes.corte && !l.texto.trim().is_empty());
    let mut saida = String::new();
    for l in ordenar(linhas) {
        let c = l.caixa;
        saida += &format!(
            "{}\t{},{},{},{},{},{}\t{}\n",
            l.conf, c.cx, c.cy, c.dx, c.dy, c.w, c.h, l.texto
        );
    }
    host::emit(saida.as_bytes());
    Ok(())
}

fn descodificar(bytes: Vec<u8>) -> Res<RgbImage> {
    let mut leitor = ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limites = Limits::default();
    limites.max_alloc = Some(200 << 20);
    leitor.limits(limites);
    Ok(leitor.decode()?.into_rgb8())
}

fn modelo(fonte: u32) -> Res<Model> {
    // O mesmo modelo corre em muitas linhas: arrumar os pesos uma vez poupa trabalho em todas.
    let mut opcoes = ModelOptions::with_all_ops();
    Ok(opcoes.prepack_weights(true).load(host::fonte(fonte)?)?)
}

fn motor_ocrs(reconhecer: bool) -> Res<OcrEngine> {
    let detection_model = Some(modelo(2)?);
    let recognition_model = if reconhecer { Some(modelo(3)?) } else { None };
    Ok(OcrEngine::new(OcrEngineParams { detection_model, recognition_model, ..Default::default() })?)
}

/// O `ocrs` tal como vem. Não diz a confiança: fica 1.
fn candidato_a(imagem: &RgbImage) -> Res<Vec<Linha>> {
    let motor = motor_ocrs(true)?;
    let entrada = motor.prepare_input(ImageSource::from_bytes(imagem.as_raw(), imagem.dimensions())?)?;
    let palavras = motor.detect_words(&entrada)?;
    let grupos = motor.find_text_lines(&entrada, &palavras);
    let textos = motor.recognize_text(&entrada, &grupos)?;
    Ok(grupos
        .iter()
        .zip(textos)
        .filter_map(|(grupo, texto)| {
            Some(Linha { caixa: juntar(grupo)?, texto: texto?.to_string(), conf: 1.0 })
        })
        .collect())
}

fn detetar_ocrs(imagem: &RgbImage) -> Res<Vec<Caixa>> {
    let motor = motor_ocrs(false)?;
    let entrada = motor.prepare_input(ImageSource::from_bytes(imagem.as_raw(), imagem.dimensions())?)?;
    let palavras = motor.detect_words(&entrada)?;
    let grupos = motor.find_text_lines(&entrada, &palavras);
    Ok(grupos.iter().filter_map(|g| juntar(g)).collect())
}

fn juntar(palavras: &[RotatedRect]) -> Option<Caixa> {
    let pontos: Vec<PointF> = palavras.iter().flat_map(|p| p.corners()).collect();
    retangulo(&pontos)
}

/// O retângulo mais pequeno à volta dos pontos. O de `rten_imageproc::min_area_rect` ordena por ângulo
/// em 32 bits e, em linhas compridas, perde pontos: devolvia retângulos minúsculos, e a linha desaparecia.
fn retangulo(pontos: &[PointF]) -> Option<Caixa> {
    let mut p: Vec<(f64, f64)> = pontos.iter().map(|p| (f64::from(p.x), f64::from(p.y))).collect();
    p.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    p.dedup();
    // Invólucro convexo, pela cadeia monótona de Andrew.
    let mut casco: Vec<(f64, f64)> = Vec::new();
    for volta in [p.clone(), p.iter().rev().copied().collect()] {
        let base = casco.len();
        for q in volta {
            while casco.len() >= base + 2 {
                let (a, b) = (casco[casco.len() - 2], casco[casco.len() - 1]);
                if (b.0 - a.0) * (q.1 - a.1) - (b.1 - a.1) * (q.0 - a.0) > 0.0 {
                    break;
                }
                casco.pop();
            }
            casco.push(q);
        }
        casco.pop();
    }
    let mut melhor: Option<(f64, Caixa)> = None;
    for (a, b) in casco.iter().zip(casco.iter().cycle().skip(1)) {
        let n = (b.0 - a.0).hypot(b.1 - a.1);
        if n == 0.0 {
            continue;
        }
        // A direção do texto é a do lado mais perto da horizontal.
        let (mut dx, mut dy) = ((b.0 - a.0) / n, (b.1 - a.1) / n);
        if dx.abs() < dy.abs() {
            (dx, dy) = (-dy, dx);
        }
        if dx < 0.0 {
            (dx, dy) = (-dx, -dy);
        }
        let limites = |f: &dyn Fn(&(f64, f64)) -> f64| {
            casco.iter().map(f).fold((f64::MAX, f64::MIN), |(i, s), v| (i.min(v), s.max(v)))
        };
        let (u0, u1) = limites(&|q| q.0 * dx + q.1 * dy);
        let (v0, v1) = limites(&|q| q.1 * dx - q.0 * dy);
        let area = (u1 - u0) * (v1 - v0);
        if melhor.as_ref().is_none_or(|m| area < m.0) {
            let (u, v) = ((u0 + u1) / 2.0, (v0 + v1) / 2.0);
            let caixa = Caixa {
                cx: (u * dx - v * dy) as f32,
                cy: (u * dy + v * dx) as f32,
                dx: dx as f32,
                dy: dy as f32,
                w: (u1 - u0) as f32,
                h: (v1 - v0) as f32,
            };
            melhor = Some((area, caixa));
        }
    }
    melhor.map(|m| m.1).filter(|c| c.w > 0.0 && c.h > 0.0)
}

impl Caixa {
    /// Da máscara para a imagem: as escalas dos dois lados quase não diferem, e a direção corrige-se.
    fn ampliar(self, ex: f32, ey: f32, folga: f32) -> Self {
        let (dx, dy) = (self.dx * ex, self.dy * ey);
        let n = dx.hypot(dy);
        Caixa {
            cx: self.cx * ex,
            cy: self.cy * ey,
            dx: dx / n,
            dy: dy / n,
            w: (self.w + 2.0 * folga) * n,
            h: (self.h + 2.0 * folga) * (self.dy * ex).hypot(self.dx * ey),
        }
    }
}

/// A cor num ponto, entre os quatro vizinhos.
fn amostra(imagem: &RgbImage, x: f32, y: f32) -> [f32; 3] {
    let (lx, ly) = (imagem.width() as i32 - 1, imagem.height() as i32 - 1);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let ponto = |x: i32, y: i32| imagem.get_pixel(x.clamp(0, lx) as u32, y.clamp(0, ly) as u32).0;
    let (x0, y0) = (x0 as i32, y0 as i32);
    let (a, b, c, d) = (ponto(x0, y0), ponto(x0 + 1, y0), ponto(x0, y0 + 1), ponto(x0 + 1, y0 + 1));
    std::array::from_fn(|i| {
        let cima = f32::from(a[i]) * (1.0 - fx) + f32::from(b[i]) * fx;
        let baixo = f32::from(c[i]) * (1.0 - fx) + f32::from(d[i]) * fx;
        cima * (1.0 - fy) + baixo * fy
    })
}

/// Os modelos do PaddleOCR recebem as cores por ordem azul, verde, vermelho.
const BGR: [usize; 3] = [2, 1, 0];

/// Deteção do PP-OCR: um mapa de probabilidade e as regiões ligadas dele (DB, arXiv:1911.08947).
fn detetar_pp(imagem: &RgbImage, opcoes: &Opcoes) -> Res<Vec<Caixa>> {
    let (w, h) = (imagem.width() as f32, imagem.height() as f32);
    let escala = (opcoes.lado / w.max(h)).min(1.0);
    let lado = |v: f32| ((v * escala / 32.0).round() as usize).max(1) * 32;
    let (lw, lh) = (lado(w), lado(h));
    let (ex, ey) = (w / lw as f32, h / lh as f32);
    // Média das amostras de cada quadrado: sem isso, uma fotografia grande perde os traços finos.
    let n = ex.max(ey).ceil().max(1.0) as usize;
    const MEDIA: [f32; 3] = [0.485, 0.456, 0.406];
    const DESVIO: [f32; 3] = [0.229, 0.224, 0.225];
    let mut entrada = NdTensor::<f32, 4>::zeros([1, 3, lh, lw]);
    for y in 0..lh {
        for x in 0..lw {
            let mut soma = [0.0_f32; 3];
            for j in 0..n {
                for i in 0..n {
                    let px = (x as f32 + (i as f32 + 0.5) / n as f32) * ex - 0.5;
                    let py = (y as f32 + (j as f32 + 0.5) / n as f32) * ey - 0.5;
                    let cor = amostra(imagem, px, py);
                    for c in 0..3 {
                        soma[c] += cor[c];
                    }
                }
            }
            for c in 0..3 {
                let v = soma[BGR[c]] / (n * n) as f32 / 255.0;
                entrada[[0, c, y, x]] = (v - MEDIA[c]) / DESVIO[c];
            }
        }
    }
    let saida: NdTensor<f32, 4> = modelo(2)?.run_one(entrada.into(), None)?.try_into()?;
    let mapa = saida.slice((0, 0));
    let mascara = mapa.map(|p| *p > opcoes.limiar);
    let mut caixas = Vec::new();
    for contorno in find_contours(mascara.view(), RetrievalMode::External).iter() {
        let pontos: Vec<PointF> = contorno.iter().map(|p| p.to_f32()).collect();
        let Some(r) = retangulo(&pontos) else { continue };
        if r.w.min(r.h) < 2.0 || media(mapa.view(), &r) < opcoes.limiar_caixa {
            continue;
        }
        let folga = r.w * r.h * opcoes.folga / (2.0 * (r.w + r.h));
        caixas.push(r.ampliar(ex, ey, folga));
    }
    Ok(caixas)
}

/// Média da probabilidade dentro do retângulo.
fn media(mapa: NdTensorView<f32, 2>, r: &Caixa) -> f32 {
    let (rx, ry) = ((r.w * r.dx.abs() + r.h * r.dy.abs()) / 2.0, (r.w * r.dy.abs() + r.h * r.dx.abs()) / 2.0);
    let (mut soma, mut n) = (0.0, 0_u32);
    for y in (r.cy - ry).max(0.0) as usize..=((r.cy + ry) as usize).min(mapa.size(0) - 1) {
        for x in (r.cx - rx).max(0.0) as usize..=((r.cx + rx) as usize).min(mapa.size(1) - 1) {
            let (x0, y0) = (x as f32 - r.cx, y as f32 - r.cy);
            if (x0 * r.dx + y0 * r.dy).abs() <= r.w / 2.0 && (y0 * r.dx - x0 * r.dy).abs() <= r.h / 2.0 {
                soma += mapa[[y, x]];
                n += 1;
            }
        }
    }
    if n == 0 { 0.0 } else { soma / n as f32 }
}

fn reconhecer(imagem: &RgbImage, caixas: &[Caixa], opcoes: &Opcoes) -> Res<Vec<Linha>> {
    if caixas.is_empty() {
        return Ok(Vec::new());
    }
    let alfabeto = String::from_utf8(host::fonte(4)?)?;
    let alfabeto: Vec<&str> = alfabeto.lines().chain([" "]).collect();
    let modelo = modelo(3)?;
    let mut linhas = Vec::new();
    for c in caixas {
        const ALTO: usize = 48;
        let passo = c.h / ALTO as f32;
        let largo = ((c.w / passo).ceil() as usize).clamp(8, 3200);
        let n = passo.ceil().max(1.0) as usize;
        let passo_x = c.w / largo as f32;
        let mut entrada = NdTensor::<f32, 4>::zeros([1, 3, ALTO, largo.max(opcoes.minimo)]);
        for y in 0..ALTO {
            for x in 0..largo {
                let mut soma = [0.0_f32; 3];
                for j in 0..n {
                    for i in 0..n {
                        let u = (x as f32 + (i as f32 + 0.5) / n as f32) * passo_x - c.w / 2.0;
                        let v = (y as f32 + (j as f32 + 0.5) / n as f32) * passo - c.h / 2.0;
                        let cor = amostra(imagem, c.cx + u * c.dx - v * c.dy - 0.5, c.cy + u * c.dy + v * c.dx - 0.5);
                        for k in 0..3 {
                            soma[k] += cor[k];
                        }
                    }
                }
                for k in 0..3 {
                    entrada[[0, k, y, x]] = soma[BGR[k]] / (n * n) as f32 / 127.5 - 1.0;
                }
            }
        }
        let saida: NdTensor<f32, 3> = modelo.run_one(entrada.into(), None)?.try_into()?;
        let (mut texto, mut soma, mut quantos, mut anterior) = (String::new(), 0.0, 0_u32, 0);
        for passo in saida.slice(0).axis_iter(0) {
            let (melhor, p) = passo
                .iter()
                .enumerate()
                .fold((0, f32::MIN), |m, (i, p)| if *p > m.1 { (i, *p) } else { m });
            // CTC: 0 é «nada», e um símbolo que se repete é o mesmo.
            if melhor != 0 && melhor != anterior {
                texto += alfabeto.get(melhor - 1).copied().unwrap_or("\u{fffd}");
                soma += p;
                quantos += 1;
            }
            anterior = melhor;
        }
        if quantos > 0 {
            linhas.push(Linha { caixa: *c, texto, conf: soma / quantos as f32 });
        }
    }
    Ok(linhas)
}

/// De cima para baixo e, na mesma linha, da esquerda para a direita, depois de endireitar a página.
fn ordenar(linhas: Vec<Linha>) -> Vec<Linha> {
    // O ângulo da página é o das linhas compridas: a mediana, pesada pelo comprimento.
    let mut angulos: Vec<(f32, f32)> = linhas
        .iter()
        .filter(|l| l.caixa.w > 3.0 * l.caixa.h)
        .map(|l| (l.caixa.dy.atan2(l.caixa.dx), l.caixa.w))
        .collect();
    angulos.sort_by(|a, b| a.0.total_cmp(&b.0));
    let meio: f32 = angulos.iter().map(|a| a.1).sum::<f32>() / 2.0;
    let mut ate = 0.0;
    let angulo = angulos.iter().find(|a| { ate += a.1; ate >= meio }).map_or(0.0, |a| a.0);
    let (s, c) = angulo.sin_cos();
    let mut soltas: Vec<(f32, f32, Linha)> = linhas
        .into_iter()
        .map(|l| (l.caixa.cy * c - l.caixa.cx * s, l.caixa.cx * c + l.caixa.cy * s, l))
        .collect();
    soltas.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut filas: Vec<Vec<(f32, f32, Linha)>> = Vec::new();
    for l in soltas {
        match filas.last_mut() {
            Some(fila) if fila.iter().all(|f| (l.0 - f.0).abs() < 0.5 * l.2.caixa.h.min(f.2.caixa.h)) => fila.push(l),
            _ => filas.push(vec![l]),
        }
    }
    filas
        .into_iter()
        .flat_map(|mut f| {
            f.sort_by(|a, b| a.1.total_cmp(&b.1));
            f
        })
        .map(|l| l.2)
        .collect()
}
