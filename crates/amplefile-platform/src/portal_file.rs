//! Select a JSON file through the desktop portal with a filename filter.
use std::{
    collections::HashMap,
    io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use zbus::{
    MatchRule,
    blocking::{Connection, MessageIterator},
    message::Type,
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};

pub fn choose_json_file(title: &str) -> crate::PlatformResult<Option<PathBuf>> {
    let filter = ("JSON Files", vec![(0_u32, "*.json")]);
    choose(
        title,
        "",
        HashMap::from([("filters", Value::from(vec![filter]))]),
    )
}

pub fn choose_folder(
    title: &str,
    label: &str,
    parent: &str,
    initial: &Path,
) -> crate::PlatformResult<Option<PathBuf>> {
    let mut folder = initial.as_os_str().as_bytes().to_vec();
    folder.push(0);
    choose(
        title,
        parent,
        HashMap::from([
            ("directory", Value::from(true)),
            ("accept_label", Value::from(label)),
            ("current_folder", Value::from(folder)),
        ]),
    )
}

fn choose<'a>(
    title: &str,
    parent: &str,
    mut options: HashMap<&'a str, Value<'a>>,
) -> crate::PlatformResult<Option<PathBuf>> {
    const SERVICE: &str = "org.freedesktop.portal.Desktop";
    const ROOT: &str = "/org/freedesktop/portal/desktop";
    static NEXT_REQUEST: AtomicU64 = AtomicU64::new(0);
    let token = format!(
        "amplefile_chooser_{}_{}",
        std::process::id(),
        NEXT_REQUEST.fetch_add(1, Ordering::Relaxed)
    );
    let connection = Connection::session().map_err(io::Error::other)?;
    let sender = connection
        .unique_name()
        .ok_or_else(|| io::Error::other("No desktop portal connection."))?;
    let sender = sender.as_str().trim_start_matches(':').replace('.', "_");
    let request_path = format!("{ROOT}/request/{sender}/{token}");
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(SERVICE)
        .map_err(io::Error::other)?
        .interface("org.freedesktop.portal.Request")
        .map_err(io::Error::other)?
        .member("Response")
        .map_err(io::Error::other)?
        .path(request_path.as_str())
        .map_err(io::Error::other)?
        .build();
    let mut responses =
        MessageIterator::for_match_rule(rule, &connection, Some(1)).map_err(io::Error::other)?;
    options.insert("modal", Value::from(true));
    let mut options: HashMap<_, _> = options.into_iter().collect();
    options.insert("handle_token", Value::from(token.as_str()));
    let request = connection
        .call_method(
            Some(SERVICE),
            ROOT,
            Some("org.freedesktop.portal.FileChooser"),
            "OpenFile",
            &(parent, title, options),
        )
        .map_err(io::Error::other)?;
    let handle: OwnedObjectPath = request.body().deserialize().map_err(io::Error::other)?;
    if handle.as_str() != request_path {
        return Err(crate::PlatformError::failure(
            "The chooser returned an unexpected request.",
        ));
    }
    let response = responses
        .next()
        .transpose()
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("The chooser closed without a response."))?;
    let (code, mut results): (u32, HashMap<String, OwnedValue>) =
        response.body().deserialize().map_err(io::Error::other)?;
    if code == 1 {
        return Ok(None);
    }
    if code != 0 {
        return Err(crate::PlatformError::failure(
            "The chooser could not open a file.",
        ));
    }
    let paths = results
        .remove("uris")
        .and_then(|value| Vec::<String>::try_from(value).ok());
    let path = paths
        .as_ref()
        .and_then(|paths| paths.first())
        .and_then(|uri| url::Url::parse(uri).ok())
        .and_then(|uri| uri.to_file_path().ok());
    path.map(Some)
        .ok_or_else(|| io::Error::other("Choose a local item."))
        .map_err(Into::into)
}
