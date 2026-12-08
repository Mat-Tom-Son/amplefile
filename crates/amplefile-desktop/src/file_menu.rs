//! File-view menu policy shared by the item and background popups.
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Context {
    Item,
    Background,
    Recents,
    Trash,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Kind {
    File,
    Folder,
    FileLink,
    FolderLink,
    BrokenLink,
}

impl Kind {
    fn link(self) -> bool {
        matches!(self, Self::FileLink | Self::FolderLink | Self::BrokenLink)
    }
}

#[derive(Clone, Copy, serde::Deserialize)]
pub(super) struct Selection {
    pub files: usize,
    pub folders: usize,
}

#[derive(serde::Deserialize)]
pub(super) struct Request<'a> {
    pub context: Context,
    pub kind: Kind,
    pub name: &'a str,
    #[serde(default)]
    pub selection: Option<Selection>,
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub paste: bool,
    #[serde(default)]
    pub connect: bool,
    #[serde(default)]
    pub reveal: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Command {
    Open,
    OpenInNewTab,
    OpenInNewWindow,
    OpenWith,
    OpenTerminal,
    Reveal,
    ShowOriginal,
    GetInfo,
    CopyPath,
    Copy,
    Cut,
    Duplicate,
    Compress,
    Extract,
    VersionHistory,
    NewFolder,
    Paste,
    Refresh,
    GiveWorker,
    Rename,
    Delete,
    NewFolderWithSelection,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub(super) enum Item {
    Separator,
    Item { label: String, command: Command },
}

fn item(label: impl Into<String>, command: Command) -> Item {
    Item::Item {
        label: label.into(),
        command,
    }
}

fn file_open_label(name: &str) -> Option<&'static str> {
    let extension = name.rsplit_once('.')?.1.to_ascii_lowercase();
    match extension.as_str() {
        "docx" | "dotx" => Some("Open in Word"),
        "xlsx" | "csv" => Some("Open in Excel"),
        "pptx" | "potx" => Some("Open in PowerPoint"),
        "pdf" | "txt" | "md" | "markdown" | "rtf" | "json" | "xml" | "png" | "jpg" | "jpeg"
        | "gif" | "webp" | "svg" => Some("Open"),
        _ => None,
    }
}

fn organize_items(named: &str) -> [Item; 5] {
    use Command::*;
    [
        Item::Separator,
        item(format!("Copy {named}"), Copy),
        item(format!("Cut {named}"), Cut),
        item("Duplicate", Duplicate),
        item(format!("Compress {named}"), Compress),
    ]
}

pub(super) fn items(request: &Request<'_>) -> Vec<Item> {
    use Command::*;
    if matches!(request.context, Context::Trash | Context::Recents) {
        return vec![];
    }
    if let Some(selection) = request.selection {
        let mut items = vec![item("Copy Paths", CopyPath)];
        if !request.locked {
            let count = selection.files + selection.folders;
            let named = format!("{count} Items");
            items.extend(organize_items(&named));
            items.push(item(
                format!("New Folder with Selection ({named})"),
                NewFolderWithSelection,
            ));
            let word = if selection.folders == 0 {
                "Files"
            } else if selection.files == 0 {
                "Folders"
            } else {
                "Items"
            };
            items.push(Item::Separator);
            items.push(item(
                if request.connected {
                    format!("Delete {count} {word}")
                } else {
                    "Move to Trash".into()
                },
                Delete,
            ));
        }
        return items;
    }
    let mut items = Vec::new();
    let folder = request.kind == Kind::Folder;
    let link = request.kind.link();
    let background = request.context == Context::Background;
    let word = if link {
        "Link"
    } else if folder {
        "Folder"
    } else {
        "File"
    };
    if !background {
        let label = match request.kind {
            Kind::Folder | Kind::FolderLink => Some("Open Folder"),
            Kind::FileLink => Some("Open"),
            Kind::File => file_open_label(request.name),
            Kind::BrokenLink => None,
        };
        if let Some(label) = label {
            items.push(item(label, Open));
        }
    }
    if folder {
        items.extend([
            item("Open in New Tab", OpenInNewTab),
            item("Open in New Window", OpenInNewWindow),
            item("Open Terminal Here", OpenTerminal),
        ]);
    } else if link {
        if request.kind != Kind::BrokenLink {
            items.push(item("Show Original", ShowOriginal));
        }
    } else {
        items.push(item("Open With", OpenWith));
    }
    if request.reveal {
        items.push(item("Show in Finder", Reveal));
    }
    items.extend([
        item(format!("Copy {word} Path"), CopyPath),
        item("Get Info", GetInfo),
    ]);
    if !background && !request.locked {
        let named = format!("“{}”", request.name);
        items.extend(organize_items(&named));
        if request.kind == Kind::File && is_archive(Path::new(request.name)) {
            items.push(item(format!("Extract {named}"), Extract));
        }
    }
    if request.kind == Kind::File && request.connected {
        items.push(item("Version History", VersionHistory));
    }
    if folder {
        items.extend([Item::Separator, item("New Folder Here…", NewFolder)]);
        if request.paste && !request.locked {
            items.push(item("Paste Here", Paste));
        }
        items.push(item("Refresh", Refresh));
        if request.connect && !request.locked {
            items.extend([Item::Separator, item("Connect This Folder", GiveWorker)]);
        }
    }
    if !background && !request.locked {
        items.extend([
            Item::Separator,
            item("Rename…", Rename),
            item(
                if request.connected {
                    format!("Delete {word}")
                } else {
                    "Move to Trash".into()
                },
                Delete,
            ),
        ]);
    }
    items
}

pub(super) fn is_archive(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            let name = name.to_ascii_lowercase();
            [".zip", ".tar", ".tar.gz", ".tgz"]
                .iter()
                .any(|extension| name.ends_with(extension))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Case<'a> {
        name: String,
        #[serde(borrow)]
        request: Request<'a>,
        expected: serde_json::Value,
    }

    #[test]
    fn matches_the_released_file_menu_contract() -> Result<(), serde_json::Error> {
        let cases: Vec<Case<'_>> = serde_json::from_str(include_str!(
            "../../../benchmarks/native/product-parity/file-window/menu-contract.json"
        ))?;
        for case in cases {
            assert_eq!(
                serde_json::to_value(items(&case.request))?,
                case.expected,
                "{}",
                case.name
            );
        }
        Ok(())
    }
}
