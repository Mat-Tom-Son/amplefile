//! Launch Services receives two absolute paths. The chosen application
//! never receives a replacement for the file that opened the picker.
use crate::{Entry, PlatformResult};
use std::{io, path::Path, process::Command};

pub struct Document(Entry);

impl Document {
    pub fn open(path: &Path) -> PlatformResult<Self> {
        let file = Entry::open(path)?;
        if !file.path.symlink_metadata()?.is_file() {
            return Err(io::Error::other("Choose a file to open.").into());
        }
        file.check()?;
        Ok(Self(file))
    }

    fn command(&self, app: &Path) -> PlatformResult<Command> {
        if !app.is_absolute()
            || !app
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
            || !app.is_dir()
        {
            return Err(io::Error::other("Choose an application.").into());
        }
        self.0.check()?;
        let mut launch = Command::new("/usr/bin/open");
        launch.arg("-a").arg(app).arg(&self.0.path);
        Ok(launch)
    }

    pub fn open_with(self, app: &Path) -> PlatformResult<()> {
        if !self.command(app)?.output()?.status.success() {
            return Err(io::Error::other("Could not open the file with that application.").into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn rejects_a_different_item_after_choosing_an_app() -> PlatformResult<()> {
        let dir = tempfile::tempdir()?;
        let app = dir.path().join("Test Viewer.app");
        fs::create_dir(&app)?;
        let path = dir.path().join(" price & #1 🦊.txt ");
        fs::write(&path, "original")?;
        let file = Document::open(&path)?;
        assert!(file.command(dir.path()).is_err());
        let cmd = file.command(&app)?;
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            [
                std::ffi::OsStr::new("-a"),
                app.as_os_str(),
                path.canonicalize()?.as_os_str()
            ]
        );
        fs::rename(&path, dir.path().join("previous"))?;
        fs::write(&path, "replacement")?;
        assert!(file.command(&app).is_err());
        let link = dir.path().join("alias");
        symlink(&path, &link)?;
        assert!(Document::open(&link).is_err());
        Ok(())
    }
}
