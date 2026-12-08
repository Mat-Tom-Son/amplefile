//! Directory-list measurement, with a separate process running the released
//! service. Each pair enumerates and stats the same on-disk entries. Hashing
//! validates equivalent names and sizes outside both timed intervals.
use amplefile_core::list_folder;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, BufRead, Write},
    path::Path,
    process::{Command, Stdio},
    time::Instant,
};

const REFERENCE: &str = r#"
import { createHash } from 'node:crypto';
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';
const {scanConnectedFolderTree} = await import(pathToFileURL(process.argv[1]));
for await(const path of createInterface({input:process.stdin})){
  const start=performance.now();
  const scan=await scanConnectedFolderTree(path,0,'',{includeLinks:true,maxEntries:200000});
  const ms=performance.now()-start;
  const hash=createHash('sha256');
  for(const e of scan.entries) hash.update(e.name+'\0'+e.sizeBytes+'\n');
  console.log(JSON.stringify({ms,entries:scan.entries.length,truncated:scan.truncated,digest:hash.digest('hex')}));
}
"#;
fn native(path: &Path) -> io::Result<Value> {
    let start = Instant::now();
    let entries = list_folder(path, false)?;
    let millis = start.elapsed().as_secs_f64() * 1000.;
    let mut h = Sha256::new();
    for e in &entries {
        h.update(e.name.as_bytes());
        h.update([0]);
        h.update(format!("{}\n", e.size_bytes.unwrap()).as_bytes());
    }
    Ok(json!({"ms":millis,"entries":entries.len(),"digest":format!("{:x}",h.finalize())}))
}
#[test]
#[ignore = "Requires the independently compiled release service and 110k real scratch files"]
fn real_directory_service_pairs() -> Result<(), Box<dyn std::error::Error>> {
    let output = env::var("AMPLEFILE_LARGE_FOLDER_EVIDENCE")?;
    let reference = fs::canonicalize(env::var("AMPLEFILE_REFERENCE_FOLDER_SERVICE")?)?;
    let scratch = tempfile::tempdir()?;
    let mut node = Command::new(env::var_os("AMPLEFILE_REFERENCE_NODE").unwrap_or("node".into()))
        .args(["--input-type=module", "-e", REFERENCE])
        .arg(&reference)
        .env("HOME", scratch.path())
        .env("AMPLEFILE_DESKTOP_STATE_DIR", scratch.path().join("state"))
        .env("AMPLEFILE_STATE_DIR", scratch.path().join("state"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = node.stdin.take().unwrap();
    let mut rows = io::BufReader::new(node.stdout.take().unwrap()).lines();
    let mut legacy = |path: &Path| -> Result<Value, Box<dyn std::error::Error>> {
        writeln!(input, "{}", path.display())?;
        input.flush()?;
        Ok(serde_json::from_str(
            &rows.next().ok_or("release process exited")??,
        )?)
    };
    let mut raw = json!({
        "version": 1,
        "releaseServiceSha256": format!("{:x}",Sha256::digest(fs::read(reference)?)),
        "binarySha256": format!("{:x}",Sha256::digest(fs::read(env::current_exe()?)?)),
        "trials": []
    });
    for count in [10_000, 100_000] {
        let folder = scratch.path().join(count.to_string());
        fs::create_dir(&folder)?;
        for i in 1..=count {
            fs::File::create(folder.join(format!("Item-{i:06}.txt")))?;
        }
        for pair in 0..=8 {
            let (old, new) = if pair % 2 == 0 {
                (legacy(&folder)?, native(&folder)?)
            } else {
                let new = native(&folder)?;
                (legacy(&folder)?, new)
            };
            assert_eq!(old["entries"], count);
            assert_eq!(new["entries"], count);
            assert_eq!(old["truncated"], false);
            assert_eq!(new["digest"], old["digest"]);
            if pair > 0 {
                raw["trials"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"entries":count,"pair":pair,"release":old,"rust":new}));
            }
        }
    }
    drop(input);
    assert!(node.wait()?.success());
    fs::write(output, serde_json::to_vec_pretty(&raw)?)?;
    Ok(())
}
