//! Build script shared by Core and Platform.
use std::{env, fs, io, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../..");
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
    if preview["productName"] != release["productName"]
        || preview["profileName"] == release["productName"]
        || preview["packageName"] == release["packageName"]
        || preview["appId"] == release["productionAppId"]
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
