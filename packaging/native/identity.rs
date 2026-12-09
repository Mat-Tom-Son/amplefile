//! Generate the preview identities exported by Core.
use std::{env, fs, io, path::PathBuf};

#[path = "reader-models.rs"]
mod reader_models;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../..");
    if env::var_os("CARGO_FEATURE_DOCUMENT_READER").is_some() {
        reader_models::verify(&root)?;
    }
    let read = |relative: &str| -> Result<serde_json::Value, Box<dyn std::error::Error>> {
        let file = root.join(relative);
        println!("cargo:rerun-if-changed={}", file.display());
        Ok(serde_json::from_slice(&fs::read(file)?)?)
    };
    let preview = read("packaging/native/product-identity.json")?;
    let release = read("src/shared/product-identity.json")?;
    let field = |key: &str| -> io::Result<&str> {
        preview[key]
            .as_str()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| io::Error::other(format!("Missing preview identity field {key}.")))
    };
    let profile = field("profileName")?;
    let package = field("packageName")?;
    let id = field("appId")?;
    let cli = field("cliCommand")?;
    let protocol = field("internalProtocol")?;
    if preview["productName"] != release["productName"]
        || preview["profileName"] == release["productName"]
        || preview["packageName"] == release["packageName"]
        || ["productionAppId", "macSmokeAppId", "localSmokeAppId"]
            .iter()
            .any(|key| preview["appId"] == release[*key])
        || release["internalProtocol"]
            .as_str()
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case(protocol))
        || preview["cliCommand"] == release["cliCommand"]
    {
        return Err(
            "The preview identity must share the product name and use separate registrations."
                .into(),
        );
    }
    let prefix = format!("/opt/{package}");
    let values = [
        ("PRODUCT", field("productName")?),
        ("PROFILE", profile),
        ("PACKAGE", package),
        ("APP_ID", id),
        ("INTERNAL_PROTOCOL", protocol),
        (
            "PICKER_BUS",
            &format!(
                "org.freedesktop.impl.portal.desktop.{}",
                cli.replace('-', "_")
            ),
        ),
        ("PICKER_OWN", &format!("# Installed by {id}\n")),
        ("PICKER_COPIED", &format!("# Copied by {id}\n")),
        ("LEGACY_FILE_REVEAL_BUS", &format!("{id}.FileManager1")),
        ("LEGACY_FILE_REVEAL_MARK", &format!("# {id} FileManager1\n")),
        ("DESKTOP_ENTRY", &format!("{id}.desktop")),
        ("CLI_COMMAND", cli),
        ("CLI_PATH", &format!("/usr/bin/{cli}")),
        ("INSTALL_PREFIX", &prefix),
        ("INSTALLED_DESKTOP", &format!("{prefix}/amplefile-desktop")),
        ("INSTALLED_CLI", &format!("{prefix}/amplefile")),
        ("MAC_BUNDLE", &format!("{profile}.app")),
        ("ENGINE_APP_ID", &format!("{id}.engine")),
        ("USAGE_HINT", &format!("\nRun '{cli} help' for usage.")),
    ];
    let rust = values
        .iter()
        .map(|(name, value)| format!("pub const {name}: &str = {value:?};\n"))
        .collect::<String>();
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("product_identity.rs"),
        rust,
    )?;
    Ok(())
}
