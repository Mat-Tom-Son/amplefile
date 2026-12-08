use crate::atspi;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, io, path::Path};
use zbus::blocking::Connection;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn prepare(base: &Path, case: &str) -> Result<()> {
    let home = base.join("home");
    for (name, marker) in [
        ("Desktop", "desktop.txt"),
        ("Documents", "documents.txt"),
        ("Pictures", "picture.txt"),
        ("Downloads", "download.txt"),
    ] {
        fs::create_dir(home.join(name))?;
        fs::write(home.join(name).join(marker), name)?;
    }
    match case {
        "default" => {}
        "moved" => {
            let documents = base.join("other volume/Dossiers déplacés");
            fs::create_dir_all(&documents)?;
            fs::write(documents.join("moved-doc.txt"), b"outside the home")?;
            fs::create_dir(home.join("Bureau"))?;
            fs::write(home.join("Bureau/local-desktop.txt"), b"inside the home")?;
            fs::write(
                base.join("config/user-dirs.dirs"),
                format!(
                    "XDG_DESKTOP_DIR=\"$HOME/Bureau\"\nXDG_DOCUMENTS_DIR=\"{}\" # relocated\nXDG_DOWNLOAD_DIR=\"$HOME/\"\n",
                    documents.display()
                ),
            )?;
        }
        _ => return Err("Choose default or moved Standard Folders.".into()),
    }
    Ok(())
}

pub fn check(
    bus: &Connection,
    exe: &Path,
    receipt: &Path,
    case: &str,
    activate: impl Fn(&Connection, &str) -> Result<()>,
) -> Result<()> {
    let destinations: &[(&str, &str)] = match case {
        "default" => &[
            ("Desktop", "desktop.txt"),
            ("Documents", "documents.txt"),
            ("Downloads", "download.txt"),
            ("Pictures", "picture.txt"),
        ],
        "moved" => &[
            ("Bureau", "local-desktop.txt"),
            ("Dossiers déplacés", "moved-doc.txt"),
            ("Pictures", "picture.txt"),
        ],
        _ => unreachable!(),
    };
    if case == "moved" {
        let tree = atspi::flat(bus)?;
        for absent in ["Desktop", "Documents", "Downloads"] {
            if tree.iter().any(|item| item.name == absent) {
                return Err(format!("Obsolete Standard Folder is visible: {absent}").into());
            }
        }
    }
    for &(name, marker) in destinations {
        activate(bus, name)?;
        atspi::wait_for(bus, marker)?;
    }
    activate(bus, "Recents")?;
    let recent = destinations
        .iter()
        .filter(|(name, _)| *name != "Pictures")
        .map(|(_, marker)| *marker)
        .collect::<Vec<_>>();
    for marker in &recent {
        atspi::wait_for(bus, marker)?;
    }
    let tree = atspi::flat(bus)?;
    for omitted in if case == "moved" {
        &[
            "desktop.txt",
            "documents.txt",
            "download.txt",
            "picture.txt",
        ][..]
    } else {
        &["picture.txt"][..]
    } {
        if tree.iter().any(|item| item.name == *omitted) {
            return Err(format!(
                "Recents included an item outside its Standard Folders: {omitted}"
            )
            .into());
        }
    }
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(exe)?, &mut hash)?;
    let summary = json!({"desktopSha256":format!("{:x}",hash.finalize()),"case":case,"navigatedByAccessibleNameToFile":destinations,"expectedRecents":recent,"omissionsVerified":true});
    serde_json::to_writer_pretty(fs::File::create_new(receipt)?, &summary)?;
    println!("PASS Standard Folders {case}");
    Ok(())
}
