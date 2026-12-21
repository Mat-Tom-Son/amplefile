//! Rust-owned isolated sentence encoder. Only the independently distributed,
//! digest-pinned Granite GGUF is accepted. One bounded JSON request per line.
use llama_cpp_2::{
    context::{LlamaContext, params::LlamaContextParams},
    llama_backend::LlamaBackend,
    llama_batch::LlamaBatch,
    model::{LlamaModel, params::LlamaModelParams},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, BufRead, Read, Write},
    num::NonZeroU32,
    path::Path,
    sync::mpsc::RecvTimeoutError,
    time::{Duration, Instant},
};
#[derive(Deserialize)]
struct ModelSpec {
    sha256: String,
    bytes: u64,
    dimension: usize,
}
#[derive(Deserialize)]
struct Sample {
    text: String,
    vector: Vec<f32>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Calibration {
    ranking_count: usize,
    texts: Vec<String>,
    self_test: Vec<Sample>,
}
#[derive(Deserialize)]
struct Request {
    text: String,
    #[serde(default)]
    query: bool,
    #[serde(default)]
    vector: Option<Vec<f32>>,
}
#[derive(Serialize)]
struct Response {
    vector: Vec<f32>,
    baseline: Option<[(f32, f32); 2]>,
}
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn vector(model: &LlamaModel, ctx: &mut LlamaContext, input: &str) -> Result<Vec<f32>> {
    let text = input.chars().take(8000).collect::<String>();
    let vocab = model.vocab();
    let mut tokens = vocab.tokenize(text.as_bytes(), true, false);
    if tokens.len() > 510 {
        let last = *tokens
            .last()
            .ok_or_else(|| io::Error::other("Tokenization returned no tokens."))?;
        tokens.truncate(509);
        tokens.push(last);
    }
    if tokens.is_empty() {
        return Err("empty embedding input".into());
    }
    let mut batch = LlamaBatch::new(512, 1);
    batch.add_sequence(&tokens, 0, true)?;
    ctx.encode(&mut batch)?;
    let mut values = ctx.embeddings_seq_ith(0)?.to_vec();
    let length = values
        .iter()
        .map(|v| f64::from(*v).powi(2))
        .sum::<f64>()
        .sqrt();
    if values.len() != 384 || !length.is_finite() || length == 0. {
        return Err("invalid model output".into());
    }
    for x in &mut values {
        *x = (f64::from(*x) / length) as f32
    }
    Ok(values)
}
fn baseline(query: &[f32], references: &[Vec<f32>]) -> (f32, f32) {
    let scores: Vec<f64> = references
        .iter()
        .map(|v| {
            query
                .iter()
                .zip(v)
                .map(|(a, b)| f64::from(*a) * f64::from(*b))
                .sum()
        })
        .collect();
    let mean = scores.iter().sum::<f64>() / scores.len() as f64;
    let sd = (scores.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / scores.len() as f64).sqrt();
    (mean as f32, sd.max(0.02) as f32)
}
fn run(model_path: &Path) -> Result<()> {
    let spec: ModelSpec = serde_json::from_str(include_str!(
        "../../../../src/shared/index-embedding-model.json"
    ))?;
    let mut file = File::open(model_path)?;
    if file.metadata()?.len() != spec.bytes {
        return Err("model file has the wrong length".into());
    }
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    if format!("{:x}", hash.finalize()) != spec.sha256 {
        return Err("model checksum mismatch".into());
    }
    let mut backend = LlamaBackend::init()?;
    backend.void_logs();
    use std::os::fd::AsRawFd;
    #[cfg(target_os = "linux")]
    let fd_path = std::path::PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
    #[cfg(target_os = "macos")]
    let fd_path = {
        // Opening /dev/fd on Darwin duplicates the open file description,
        // including the offset left at EOF by the digest check.
        std::io::Seek::rewind(&mut file)?;
        std::path::PathBuf::from(format!("/dev/fd/{}", file.as_raw_fd()))
    };
    let model = LlamaModel::load_from_file(
        &backend,
        &fd_path,
        &LlamaModelParams::default().with_n_gpu_layers(0),
    )?;
    if model.n_embd_out() as usize != spec.dimension {
        return Err("model dimension mismatch".into());
    }
    let params = LlamaContextParams::default()
        .with_n_ctx(NonZeroU32::new(512))
        .with_n_batch(512)
        .with_n_ubatch(512)
        .with_embeddings(true)
        .with_n_threads(2)
        .with_n_threads_batch(2);
    let open_context = || model.new_context(&backend, params.clone());
    let calibration: Calibration =
        serde_json::from_str(include_str!("../embedding_calibration.json"))?;
    let mut ctx = open_context()?;
    // The long references come last in the pinned calibration data.
    // Running them first lets subsequent checks reuse the allocation.
    for s in calibration.self_test.iter().rev() {
        let v = vector(&model, &mut ctx, &s.text)?;
        let cos = v
            .iter()
            .zip(&s.vector)
            .map(|(a, b)| f64::from(*a) * f64::from(*b))
            .sum::<f64>()
            / s.vector
                .iter()
                .map(|v| f64::from(*v).powi(2))
                .sum::<f64>()
                .sqrt();
        if cos <= 0.999 {
            return Err(
                format!("Granite reference cosine {cos:.6} is below its 0.999 minimum").into(),
            );
        }
    }
    let mut refs = Vec::new();
    let (requests, incoming) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        loop {
            let mut line = String::new();
            if !matches!((&mut input).take(65537).read_line(&mut line),Ok(n)if n>0&&n<=65536) {
                break;
            }
            if requests.send(line).is_err() {
                break;
            }
        }
    });
    let mut out = io::stdout().lock();
    // Keep only the verified model and reference vectors between bursts.
    // The startup checks can leave a large per-token buffer. Indexing can
    // reuse it, but a first interactive query should start with a fresh one.
    let mut startup_context = true;
    const CONTEXT_IDLE: Duration = Duration::from_secs(5);
    const WORKER_IDLE: Duration = Duration::from_secs(60);
    loop {
        let idle = Instant::now();
        let line = match incoming.recv_timeout(CONTEXT_IDLE) {
            Ok(line) => line,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                drop(ctx);
                let remaining = WORKER_IDLE.saturating_sub(idle.elapsed());
                let Ok(line) = incoming.recv_timeout(remaining) else {
                    break;
                };
                ctx = open_context()?;
                startup_context = false;
                line
            }
        };
        if line.len() > 65536 {
            return Err("oversized input".into());
        }
        let r: Request = serde_json::from_str(&line)?;
        if startup_context && r.query {
            drop(ctx);
            ctx = open_context()?;
        }
        startup_context = false;
        let v = if let Some(source) = r.vector {
            if !r.query || source.len() != 384 || !source.iter().all(|v| v.is_finite()) {
                return Err("invalid calibration vector".into());
            }
            source
        } else {
            vector(&model, &mut ctx, &r.text)?
        };
        let calibration = if r.query {
            if refs.is_empty() {
                for t in &calibration.texts {
                    refs.push(vector(&model, &mut ctx, t)?);
                }
            }
            Some([
                baseline(&v, &refs[..calibration.ranking_count]),
                baseline(&v, &refs),
            ])
        } else {
            None
        };
        serde_json::to_writer(
            &mut out,
            &Response {
                vector: v,
                baseline: calibration,
            },
        )?;
        out.write_all(b"\n")?;
        out.flush()?;
    }
    Ok(())
}
fn main() {
    let path = std::env::args_os().nth(1).unwrap_or_default();
    if let Err(e) = run(Path::new(&path)) {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
