//! Query the package manager which owns the executable. Its configured release
//! channel, minimum age and installation prefix determine the version offered.
use super::*;
use std::io::Seek;
pub(super) fn output(
    engine: &Engine,
    c: &mut Command,
    op: &Operation,
    allow_one: bool,
) -> crate::EngineResult<String> {
    op.check()?;
    let mut f = tempfile::tempfile()?;
    c.current_dir(&engine.inner.store.root)
        .env("PATH", engine.runtime_path()?)
        .stdin(Stdio::null())
        .stdout(f.try_clone()?)
        .stderr(Stdio::null())
        .process_group(0);
    op.check()?;
    let status = super::super::await_status(&mut c.spawn()?, op, Duration::from_secs(15))?;
    if !status.success() && !(allow_one && status.code() == Some(1)) {
        return Err(invalid("The package or executable version check failed.").into());
    }
    if f.metadata()?.len() > 1024 * 1024 {
        return Err(invalid("The version response is too large.").into());
    }
    f.rewind()?;
    let mut s = String::new();
    f.take(1024 * 1024).read_to_string(&mut s)?;
    Ok(s)
}
fn manager(engine: &Engine, name: &str) -> crate::EngineResult<PathBuf> {
    env::split_paths(&engine.runtime_path()?)
        .find_map(|dir| crate::harness::resolve(dir.join(name).as_os_str()))
        .ok_or_else(|| invalid(format!("The original {name} installer is unavailable.")))
        .map_err(Into::into)
}
pub(super) fn npm_latest(
    engine: &Engine,
    i: &Installation,
    h: Harness,
    current: &Version,
    op: &Operation,
) -> crate::EngineResult<Version> {
    let prefix = i
        .prefix
        .as_ref()
        .ok_or_else(|| invalid("Unknown npm prefix."))?;
    let name = package(h).ok_or_else(|| invalid("Unknown npm package."))?;
    let mut c = Command::new(manager(engine, "npm")?);
    c.args(["outdated", "--global", "--prefix"])
        .arg(prefix)
        .args(["--json", name]);
    let text = output(engine, &mut c, op, true)?;
    let row: Value = serde_json::from_str(&text)?;
    if !row.is_object() || row.get("error").is_some() {
        return Err(invalid("npm could not check this installation.").into());
    }
    match row.get(name) {
        Some(p) => Version::parse(p["latest"].as_str().unwrap_or(""))
            .map_err(|_| invalid("npm reported an invalid version."))
            .map_err(Into::into),
        None => Ok(current.clone()),
    }
}
pub(super) fn npm_upgrade(
    engine: &Engine,
    i: &Installation,
    h: Harness,
    version: &Version,
) -> crate::EngineResult<Command> {
    let prefix = i
        .prefix
        .as_ref()
        .ok_or_else(|| invalid("Unknown npm prefix."))?;
    let name = package(h).ok_or_else(|| invalid("Unknown npm package."))?;
    let mut c = Command::new(manager(engine, "npm")?);
    c.args(["install", "--global", "--prefix"])
        .arg(prefix)
        .args(["--no-audit", "--no-fund"])
        .arg(format!("--allow-scripts={name}"))
        .arg(format!("{name}@{version}"));
    Ok(c)
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Brew {
    prefix: PathBuf,
    name: String,
    cask: bool,
}
impl Brew {
    pub fn from_path(p: &Path) -> Option<Self> {
        p.ancestors().find_map(|base| {
            let cask = match base.file_name()?.to_str()? {
                "Caskroom" => true,
                "Cellar" => false,
                _ => return None,
            };
            let prefix = base.parent()?.to_owned();
            let mut relative = p.strip_prefix(base).ok()?.components();
            let name = relative.next()?.as_os_str().to_str()?;
            if relative.count() < 2
                || !name.starts_with(|c: char| c.is_ascii_alphanumeric())
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'@'))
            {
                return None;
            }
            crate::harness::resolve(prefix.join("bin/brew").as_os_str())?;
            Some(Self {
                prefix,
                name: name.into(),
                cask,
            })
        })
    }
    fn command(&self) -> Command {
        Command::new(self.prefix.join("bin/brew"))
    }
    pub fn latest(&self, engine: &Engine, op: &Operation) -> crate::EngineResult<Version> {
        let query = || {
            let mut command = self.command();
            command.env("HOMEBREW_NO_AUTO_UPDATE", "1");
            command
        };
        let reported = output(engine, query().arg("--prefix"), op, false)?;
        if Path::new(reported.trim()).canonicalize()? != self.prefix {
            return Err(invalid("Homebrew does not own this installation prefix.").into());
        }
        let text = output(
            engine,
            query().args(["info", "--json=v2", &self.name]),
            op,
            false,
        )?;
        let info: Value = serde_json::from_str(&text)?;
        let raw = if self.cask {
            info["casks"][0]["version"]
                .as_str()
                .and_then(|s| s.split(',').next())
        } else {
            info["formulae"][0]["versions"]["stable"].as_str()
        };
        Version::parse(raw.unwrap_or(""))
            .map_err(|_| invalid("Homebrew did not report a stable version."))
            .map_err(Into::into)
    }
    pub fn upgrade(&self) -> Command {
        let mut c = self.command();
        c.arg("upgrade");
        if self.cask {
            c.arg("--cask");
        }
        c.arg(&self.name);
        c
    }
}
