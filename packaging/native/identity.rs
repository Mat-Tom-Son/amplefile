// Generate the identity shared by the desktop, Engine, CLI and packagers.
use std::{env, fs, io, path::{Path, PathBuf}, process::Command};

#[path = "reader-models.rs"]
mod reader_models;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    const RELEASE_TAG: &str = "AMPLEFILE_LINUX_RELEASE_TAG";
    println!("cargo:rerun-if-env-changed={RELEASE_TAG}");
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../..");
    if env::var_os("CARGO_FEATURE_DOCUMENT_READER").is_some() {
        reader_models::verify(&root)?;
    }
    let read = |relative: &str| -> Result<serde_json::Value, Box<dyn std::error::Error>> {
        let file = root.join(relative);
        println!("cargo:rerun-if-changed={}", file.display());
        Ok(serde_json::from_slice(&fs::read(file)?)?)
    };
    let development = read("packaging/native/product-identity.json")?;
    let release = read("src/shared/product-identity.json")?;
    let field = |identity: &serde_json::Value, key: &str| -> io::Result<String> {
        identity[key]
            .as_str()
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| io::Error::other(format!("Missing identity field {key}.")))
    };
    let product = field(&release, "productName")?;
    let release_package = field(&release, "packageName")?;
    let release_cli = field(&release, "cliCommand")?;
    let release_scheme = field(&release, "internalProtocol")?;
    let release_app_id = field(&release, "productionAppId")?;
    let dev_profile = field(&development, "profileName")?;
    let dev_package = field(&development, "packageName")?;
    let dev_id = field(&development, "appId")?;
    let dev_cli = field(&development, "cliCommand")?;
    let dev_scheme = field(&development, "internalProtocol")?;
    if dev_profile == product
        || dev_package == release_package
        || dev_id == release_package
        || ["productionAppId", "macSmokeAppId", "localSmokeAppId"]
            .iter()
            .any(|key| development["appId"] == release[*key])
        || dev_scheme.eq_ignore_ascii_case(&release_scheme)
        || dev_cli == release_cli
    {
        return Err("The development identity must use separate registrations.".into());
    }
    let out = PathBuf::from(env::var("OUT_DIR")?);
    let (version, rpm_release, release_source) = match env::var(RELEASE_TAG) {
        Err(env::VarError::NotPresent) => (env::var("CARGO_PKG_VERSION")?, None, None),
        Err(error) => return Err(error.into()),
        Ok(tag) => {
            let (version, release) = linux_release(&tag)
                .filter(|_| env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux"))
                .ok_or(format!("{RELEASE_TAG} must be linux-X.Y.Z or linux-X.Y.Z-N (N from 2 to 999999)."))?;
            // A new untracked file or replacement of a tag must invalidate a
            // cached build. Cargo treats this deliberately missing path as stale.
            println!("cargo:rerun-if-changed={}", out.join("recheck-release-source").display());
            (version.to_owned(), Some(release), Some(release_commit(&root, &tag)?))
        }
    };
    let released = rpm_release.is_some();
    let (profile, package, id, desktop_stem, cli, protocol) = if released {
        (
            &product,
            &release_package,
            &release_app_id,
            &release_package,
            &release_cli,
            &release_scheme,
        )
    } else {
        (
            &dev_profile,
            &dev_package,
            &dev_id,
            &dev_id,
            &dev_cli,
            &dev_scheme,
        )
    };
    let repo = field(&release, "linuxPackageRepositoryId")?;
    let repo_url = field(&release, "linuxPackageRepositoryUrl")?;
    let prefix = if released {
        format!("/opt/{product}")
    } else {
        format!("/opt/{package}")
    };
    let values = [
        ("PRODUCT", product.clone()),
        ("PROFILE", profile.clone()),
        ("PACKAGE", package.clone()),
        ("DEVELOPMENT_PACKAGE", dev_package.clone()),
        ("VERSION", version),
        ("APP_ID", id.clone()),
        ("WINDOW_APP_ID", desktop_stem.clone()),
        ("DESKTOP_ENTRY", format!("{desktop_stem}.desktop")),
        ("DESKTOP_ICON", desktop_stem.clone()),
        (
            "RELEASE_DESKTOP_ENTRY",
            format!("{release_package}.desktop"),
        ),
        ("RELEASE_CLI_COMMAND", release_cli.clone()),
        ("INTERNAL_PROTOCOL", protocol.clone()),
        ("RELEASE_INTERNAL_PROTOCOL", release_scheme.clone()),
        ("RELEASE_PICKER_BUS", format!("org.freedesktop.impl.portal.desktop.{release_cli}")),
        (
            "PICKER_BUS",
            format!(
                "org.freedesktop.impl.portal.desktop.{}",
                cli.replace('-', "_")
            ),
        ),
        ("PICKER_OWN", format!("# Installed by {id}\n")),
        ("PICKER_COPIED", format!("# Copied by {id}\n")),
        ("LEGACY_FILE_REVEAL_BUS", format!("{id}.FileManager1")),
        ("LEGACY_FILE_REVEAL_MARK", format!("# {id} FileManager1\n")),
        ("CLI_COMMAND", cli.clone()),
        ("CLI_PATH", format!("/usr/bin/{cli}")),
        ("DESKTOP_PATH", format!("/usr/bin/{release_package}")),
        ("INSTALLED_DESKTOP", format!("{prefix}/amplefile-desktop")),
        ("INSTALLED_CLI", format!("{prefix}/amplefile")),
        (
            "RELEASE_SHIM_TARGET",
            format!("/opt/{product}/bin/{release_cli}"),
        ),
        ("INSTALL_PREFIX", prefix),
        ("MAC_BUNDLE", format!("{profile}.app")),
        ("ENGINE_APP_ID", format!("{id}.engine")),
        ("USAGE_HINT", format!("\nRun '{cli} help' for usage.")),
        ("RPM_REPO_PATH", format!("/etc/yum.repos.d/{repo}.repo")),
        (
            "RPM_KEY_PATH",
            format!("/etc/pki/rpm-gpg/RPM-GPG-KEY-{repo}"),
        ),
        ("RPM_REPO_ID", repo),
        ("RPM_REPO_URL", repo_url),
    ];
    let mut rust = format!("pub const RELEASED_LINUX: bool = {released};\n\
                            pub const LINUX_RPM_RELEASE: Option<u32> = {rpm_release:?};\n\
                            pub const LINUX_RELEASE_SOURCE: Option<&str> = {release_source:?};\n");
    for (name, value) in values {
        rust.push_str(&format!("pub const {name}: &str = {value:?};\n"));
    }
    fs::write(out.join("product_identity.rs"), rust)?;
    Ok(())
}

fn release_commit(root: &Path, tag: &str) -> io::Result<String> {
    if env::var("PROFILE").as_deref() != Ok("release") {
        return Err(io::Error::other("Build the Linux release identity with --release."));
    }
    let git = |args: &[&str]| -> io::Result<String> {
        let output = Command::new("git").arg("-C").arg(root).args(args).output()?;
        if !output.status.success() {
            return Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim().to_owned()));
        }
        String::from_utf8(output.stdout).map_err(io::Error::other)
    };
    let head = git(&["rev-parse", "--verify", "HEAD"])?;
    let tagged = git(&["rev-parse", "--verify", &format!("refs/tags/{tag}^{{commit}}")])
        .map_err(|_| io::Error::other(format!("Linux release tag {tag} does not resolve to a commit.")))?;
    if head != tagged {
        return Err(io::Error::other(format!("Linux release tag {tag} must point at HEAD.")));
    }
    if !git(&["status", "--porcelain=v1", "--untracked-files=all"])?.is_empty() {
        return Err(io::Error::other("Build the Linux release from a clean source checkout."));
    }
    Ok(head.trim().to_owned())
}

fn number(value: &str) -> Option<u32> {
    value.parse::<u32>().ok().filter(|n| n.to_string() == value)
}

fn linux_release(tag: &str) -> Option<(&str, u32)> {
    let body = tag.strip_prefix("linux-")?;
    let (version, release) = match body.split_once('-') {
        Some((version, suffix)) => (version, number(suffix).filter(|n| (2..=999_999).contains(n))?),
        None => (body, 1),
    };
    let mut parts = version.split('.');
    for _ in 0..3 {
        number(parts.next()?)?;
    }
    parts.next().is_none().then_some((version, release))
}
