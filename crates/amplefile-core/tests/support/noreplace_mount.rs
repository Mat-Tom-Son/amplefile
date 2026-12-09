//! Real ext4/FUSE fixture shared by the Core and Platform suites.
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

pub struct NoReplaceMount {
    path: PathBuf,
    scratch: Option<tempfile::TempDir>,
}

impl NoReplaceMount {
    pub fn open() -> io::Result<Option<Self>> {
        if let Some(path) = env::var_os("AMPLEFILE_TEST_NOREPLACE_MOUNT") {
            return Ok(Some(Self {
                path: path.into(),
                scratch: None,
            }));
        }
        if let Err(error) = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/fuse")
        {
            return skip(format!("cannot open /dev/fuse ({error})"));
        }
        for program in ["fuse2fs", "fusermount3", "mkfs.ext4"] {
            let available = env::var_os("PATH").is_some_and(|path| {
                env::split_paths(&path).any(|directory| directory.join(program).is_file())
            });
            if !available {
                return skip(format!("{program} is unavailable"));
            }
        }
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        fs::create_dir_all(&target)?;
        let target = target.canonicalize()?;
        let scratch = tempfile::Builder::new()
            .prefix("noreplace-suite.")
            .tempdir_in(target)?;
        let path = scratch.path().join("volume");
        let image = scratch.path().join("ext4.img");
        fs::create_dir(&path)?;
        fs::File::create(&image)?.set_len(48 * 1024 * 1024)?;
        let formatted = Command::new("mkfs.ext4")
            .args(["-q", "-F"])
            .arg(&image)
            .output()?;
        if !formatted.status.success() {
            return Err(io::Error::other(
                String::from_utf8_lossy(&formatted.stderr).into_owned(),
            ));
        }
        let mounted = Command::new("fuse2fs")
            .args(["-o", "fakeroot"])
            .arg(&image)
            .arg(&path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()?;
        if !mounted.success() {
            return skip(format!("unprivileged fuse2fs mount failed ({mounted})"));
        }
        use std::os::unix::fs::MetadataExt;
        if fs::metadata(&path)?.dev() == fs::metadata(scratch.path())?.dev() {
            return skip("fuse2fs did not mount the image");
        }
        Ok(Some(Self {
            path,
            scratch: Some(scratch),
        }))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn skip(reason: impl std::fmt::Display) -> io::Result<Option<NoReplaceMount>> {
    writeln!(
        io::stderr(),
        "SKIP exclusive rename mount qualification: {reason}"
    )?;
    Ok(None)
}

impl Drop for NoReplaceMount {
    fn drop(&mut self) {
        if let Some(scratch) = self.scratch.take() {
            // A just-closed handle can keep the volume busy for a moment; retry, then
            // detach lazily so a failed test never leaves a live mount behind.
            let unmount = |lazy: bool| {
                let mut command = Command::new("fusermount3");
                command.arg("-u");
                if lazy {
                    command.arg("-z");
                }
                command
                    .arg(&self.path)
                    .status()
                    .is_ok_and(|status| status.success())
            };
            let unmounted = (0..20).any(|_| {
                unmount(false) || {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    false
                }
            }) || unmount(true);
            if !unmounted {
                let path = scratch.keep();
                panic!(
                    "Could not unmount the rename qualification image under {}",
                    path.display()
                );
            }
        }
    }
}
