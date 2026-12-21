//! Same-machine paired measurements against the independent compiled release.
use amplefile_core::{prepare_compress, prepare_extract, review_extract};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Instant,
};
const ORACLE: &str = r#"
import {pathToFileURL} from 'node:url';
import {createInterface} from 'node:readline';
const src=process.env.AMPLEFILE_RELEASE_LOCAL_JS;
const {compressInto}=await import(pathToFileURL(src+'/file-transfer.js'));
const {extractArchive,extractClash}=await import(pathToFileURL(src+'/archive-extract.js'));
for await(const line of createInterface({input:process.stdin})){
 const {folder,root}=JSON.parse(line);
 const t0=performance.now();const zip=await compressInto([folder],root);const t1=performance.now();
 await extractClash(zip);const output=await extractArchive(zip);const t2=performance.now();
 console.log(JSON.stringify({compressMs:t1-t0,extractMs:t2-t1,zip,path:output.path}));
}
"#;
fn identity(root: &Path) -> io::Result<String> {
    fn walk(root: &Path, p: &Path, h: &mut Sha256) -> io::Result<()> {
        let mut list = fs::read_dir(p)?.collect::<io::Result<Vec<_>>>()?;
        list.sort_by_key(|e| e.file_name());
        for item in list {
            let path = item.path();
            h.update(
                path.strip_prefix(root)
                    .unwrap()
                    .as_os_str()
                    .as_encoded_bytes(),
            );
            if item.file_type()?.is_dir() {
                walk(root, &path, h)?
            } else {
                h.update(fs::read(path)?);
            }
        }
        Ok(())
    }
    let mut h = Sha256::new();
    walk(root, root, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
}
fn native(state: &Path, folder: &Path) -> io::Result<Value> {
    let never =
        |_: &Path, _: u64, _: u64| -> io::Result<String> { panic!("unexpected replacement") };
    let t = Instant::now();
    let zip = prepare_compress(state, &[folder.into()], Default::default())?
        .publish(state, "compress", never)?;
    let cmp = t.elapsed().as_secs_f64() * 1000.;
    let p = Path::new(zip["path"].as_str().unwrap());
    let start = Instant::now();
    let review = review_extract(state, p)?;
    let out = prepare_extract(
        state,
        p,
        &review.token,
        Default::default(),
        Default::default(),
    )?
    .publish(state, "extract", never)?;
    Ok(
        json!({"compressMs":cmp,"extractMs":start.elapsed().as_secs_f64()*1000.,"zip":p,"path":out["path"]}),
    )
}
#[test]
#[ignore = "release-mode paired benchmark; requires AMPLEFILE_RELEASE_LOCAL_JS and Node 24"]
fn released_and_native_archives() -> io::Result<()> {
    if cfg!(debug_assertions) {
        return Err(io::Error::other(
            "Run the archive benchmark with --release.",
        ));
    }
    let code = std::env::var("AMPLEFILE_RELEASE_LOCAL_JS").expect("released compilation directory");
    let t = tempfile::tempdir()?;
    let state = t.path().join("state");
    fs::create_dir(&state)?;
    let root = t.path().join("working");
    fs::create_dir(&root)?;
    let mut child = Command::new("node")
        .args(["--input-type=module", "-e", ORACLE])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut send = child.stdin.take().unwrap();
    let mut recv = BufReader::new(child.stdout.take().unwrap());
    let mut results = vec![];
    for (label, count, bytes) in [
        ("many-small", 256, 1024),
        ("single-large", 1, 8 * 1024 * 1024),
    ] {
        let input = root.join(label);
        fs::create_dir(&input)?;
        let mut seed = 1337u64;
        for n in 0..count {
            let mut data = vec![0; bytes];
            for chunk in data.as_chunks_mut::<64>().0 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                chunk[..8].copy_from_slice(&seed.to_le_bytes());
                chunk[8..].fill(n as u8);
            }
            fs::write(input.join(format!("document-{n:03}.bin")), data)?;
        }
        let content_hash = identity(&input)?;
        let mut pairs = vec![];
        for run in 0..11 {
            let order = if run % 2 == 0 {
                ["released", "rust"]
            } else {
                ["rust", "released"]
            };
            let mut pair = json!({"round":run,"order":order});
            for lane in order {
                let output = if lane == "rust" {
                    native(&state, &input)?
                } else {
                    writeln!(send, "{}", json!({"root":root,"folder":input}))?;
                    send.flush()?;
                    let mut line = String::new();
                    recv.read_line(&mut line)?;
                    serde_json::from_str(&line)?
                };
                let zip = PathBuf::from(output["zip"].as_str().unwrap());
                let path = PathBuf::from(output["path"].as_str().unwrap());
                assert_eq!(identity(&path)?, content_hash);
                pair[lane] = json!({
                    "compressMs": output["compressMs"],
                    "extractMs": output["extractMs"],
                    "zipBytes": fs::metadata(&zip)?.len()
                });
                fs::remove_dir_all(path)?;
                fs::remove_file(zip)?;
            }
            pairs.push(pair);
        }
        results.push(json!({
            "case": label,
            "files": count,
            "bytes": count as u64*bytes as u64,
            "sha256": content_hash,
            "pairs": pairs
        }));
    }
    drop(send);
    assert!(child.wait()?.success());
    let mut hashes = json!({});
    for p in ["file-transfer.js", "archive-extract.js", "zip-writer.js"] {
        hashes[p] = json!(format!(
            "{:x}",
            Sha256::digest(fs::read(Path::new(&code).join(p))?)
        ));
    }
    // Keep the receipt keys stable and resolve sources when compiling the test,
    // so that a move cannot invalidate a receipt after the timed work finishes.
    const INPUTS: &[(&str, &[u8])] = &[
        (
            "archive.rs",
            include_bytes!("../src/checkpoint/entries/conflicts/archive.rs"),
        ),
        (
            "extract.rs",
            include_bytes!("../src/checkpoint/entries/conflicts/archive/extract.rs"),
        ),
        (
            "zip_directory.rs",
            include_bytes!("../src/checkpoint/entries/conflicts/archive/extract/zip_directory.rs"),
        ),
        (
            "archive_work.rs",
            include_bytes!("../src/checkpoint/entries/conflicts/archive/work.rs"),
        ),
        (
            "conflicts.rs",
            include_bytes!("../src/checkpoint/entries/conflicts.rs"),
        ),
        ("entries.rs", include_bytes!("../src/checkpoint/entries.rs")),
        ("Cargo.toml", include_bytes!("../Cargo.toml")),
    ];
    for &(label, content) in INPUTS {
        hashes[label] = json!(format!("{:x}", Sha256::digest(content)));
    }
    let benchmark = include_bytes!("archive_benchmark.rs");
    let cpu = fs::read_to_string("/proc/cpuinfo").ok().and_then(|s| {
        s.lines().find_map(|line| {
            line.strip_prefix("model name")
                .and_then(|v| v.split_once(':'))
                .map(|(_, v)| v.trim().to_owned())
        })
    });
    let rustc = Command::new("rustc").arg("--version").output()?;
    let fs_type = rustix::fs::statfs(t.path())?.f_type;
    let report = json!({
        "schemaVersion": 1,
        "rustVersion": String::from_utf8_lossy(&rustc.stdout).trim(),
        "capturedAt": chrono::Utc::now().to_rfc3339(),
        "cpu": cpu,
        "workspaceFilesystemId": format!("{fs_type:#x}"),
        "benchmarkSha256": format!("{:x}",Sha256::digest(benchmark)),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "referenceNode": String::from_utf8_lossy(&Command::new("node").arg("--version").output()?.stdout).trim(),
        "warmupRounds": 1,
        "measuredRounds": 10,
        "hashes": hashes,
        "results": results
    });
    if let Some(path) = std::env::var_os("AMPLEFILE_ARCHIVE_RECEIPT") {
        fs::write(path, serde_json::to_vec_pretty(&report)?)?;
    } else {
        println!("{report}")
    };
    Ok(())
}
