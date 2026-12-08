#![cfg(target_os = "linux")]
use amplefile_platform::linux_file_manager::{
    self as fm, DESKTOP_ID, FILE_REVEAL_BUS, LinuxFileManager, PICKER_BUS, Setting,
    picker::{self, Event, Selection},
};
use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc,
    time::Duration,
};
use zbus::{
    blocking::{Connection, Proxy},
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};
#[test]
fn private_session() {
    let scratch = tempfile::tempdir().unwrap();
    for dir in [
        "home",
        "data/applications",
        "config",
        "cache",
        "sysdata",
        "sysconfig",
        "runtime",
        "state",
    ] {
        fs::create_dir_all(scratch.path().join(dir)).unwrap();
    }
    let mut command = Command::new("dbus-run-session");
    command
        .arg("--")
        .arg(env::current_exe().unwrap())
        .args(["--exact", "private_session_child", "--nocapture"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("AMPLEFILE_TEST_BUS_ROOT", scratch.path())
        .env("HOME", scratch.path().join("home"))
        .env("XDG_DATA_HOME", scratch.path().join("data"))
        .env("XDG_CONFIG_HOME", scratch.path().join("config"))
        .env("XDG_CACHE_HOME", scratch.path().join("cache"))
        .env("XDG_RUNTIME_DIR", scratch.path().join("runtime"))
        .env("XDG_DATA_DIRS", scratch.path().join("sysdata"))
        .env("XDG_CONFIG_DIRS", scratch.path().join("sysconfig"))
        .env("XDG_CURRENT_DESKTOP", "TEST");
    if let Some(script) = env::var_os("AMPLEFILE_RELEASE_PICKER_CONFIGURE") {
        command.env("AMPLEFILE_RELEASE_PICKER_CONFIGURE", script);
    }
    let out = command.output().unwrap();
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
fn put(p: &Path, b: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, b).unwrap();
}
type Dict = HashMap<String, OwnedValue>;
fn value<T: Into<Value<'static>>>(v: T) -> OwnedValue {
    OwnedValue::try_from(v.into()).unwrap()
}
#[test]
fn private_session_child() {
    let Some(root) = env::var_os("AMPLEFILE_TEST_BUS_ROOT").map(PathBuf::from) else {
        return;
    };
    assert_eq!(env::var_os("HOME").unwrap(), root.join("home"));
    assert_eq!(env::var_os("XDG_CONFIG_HOME").unwrap(), root.join("config"));
    assert!(
        !env::var_os("DBUS_SESSION_BUS_ADDRESS")
            .unwrap()
            .to_string_lossy()
            .contains("/run/user/")
    );
    let launcher = env::current_exe().unwrap();
    let state = root.join("state");
    let (tx, rx) = mpsc::channel();
    let service = LinuxFileManager::open(&launcher, &state, move |v| tx.send(v).unwrap()).unwrap();
    let activation = root.join("data/dbus-1/services/org.freedesktop.FileManager1.service");
    let previous = "# A hand-written file\n[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=/bin/false\n";
    put(&activation, previous);
    assert!(!service.status().unwrap().show_files);
    let released = Connection::session().unwrap();
    released
        .request_name("org.freedesktop.FileManager1")
        .unwrap();
    let status = service.set(Setting::ShowFiles, true).unwrap();
    assert_eq!(fs::read_to_string(&activation).unwrap(), previous);
    assert!(
        root.join(format!("data/dbus-1/services/{FILE_REVEAL_BUS}.service"))
            .is_file()
    );
    assert!(
        zbus::blocking::fdo::DBusProxy::new(&released)
            .unwrap()
            .get_name_owner("org.freedesktop.FileManager1".try_into().unwrap())
            .is_ok_and(
                |owner| Some(owner.as_str()) == released.unique_name().map(|name| name.as_str())
            )
    );
    assert_eq!(status.show_files_state, "Ready");
    let conn = Connection::session().unwrap();
    let proxy = Proxy::new(
        &conn,
        FILE_REVEAL_BUS,
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1",
    )
    .unwrap();
    let one = root.join("one");
    let two = root.join("two");
    let hidden = two.join(".pi");
    fs::create_dir_all(&one).unwrap();
    fs::create_dir_all(&hidden).unwrap();
    fs::write(one.join("a b"), b"first item").unwrap();
    fs::write(one.join("c"), b"same folder").unwrap();
    fs::write(two.join("c"), b"second folder").unwrap();
    fs::write(hidden.join("hidden"), b"hidden item").unwrap();
    std::os::unix::fs::symlink(&one, root.join("alias")).unwrap();
    let uri = |path: &Path| url::Url::from_file_path(path).unwrap().to_string();
    let uris = vec![
        "https://example.org/".to_owned(),
        "file://elsewhere/x".to_owned(),
        "file:///x%ZZ".to_owned(),
        uri(&hidden.join("hidden")),
        uri(&root.join("alias/a b")),
        uri(&one.join("c")),
        uri(&two.join("c")),
    ];
    proxy.call::<_, _, ()>("ShowItems", &(uris, "")).unwrap();
    let got = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(got.len(), 2);
    assert_eq!(
        got[0],
        fm::OpenTarget {
            folder: one.clone(),
            selected: Some(one.join("a b")),
        }
    );
    let local = uri(&two).replacen("file://", "file://localhost", 1);
    proxy
        .call::<_, _, ()>("ShowFolders", &(vec![local], ""))
        .unwrap();
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2)).unwrap()[0].folder,
        two
    );
    for _ in 0..8 {
        proxy
            .call::<_, _, ()>("ShowFolders", &(vec![uri(&one)], ""))
            .unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap()[0].selected,
            None
        );
    }
    let rate_error = proxy
        .call::<_, _, ()>("ShowItems", &(vec![uri(&one.join("c"))], ""))
        .unwrap_err();
    assert!(
        matches!(rate_error, zbus::Error::MethodError(name, ..) if name.as_str() == "org.freedesktop.DBus.Error.LimitsExceeded")
    );
    assert!(rx.try_recv().is_err());
    service.set(Setting::ShowFiles, false).unwrap();
    assert_eq!(fs::read_to_string(&activation).unwrap(), previous);
    let applications = root.join("data/applications");
    let app = |name: &str| {
        format!(
            "[Desktop Entry]\nType=Application\nName={name}\nExec=/bin/true %U\nMimeType=inode/directory;\n\n[Desktop Action Other]\nName=Other action\n"
        )
    };
    put(
        &applications.join(DESKTOP_ID),
        &app("AmpleFile Rust Development"),
    );
    put(
        &root.join("sysdata/applications/original.desktop"),
        &app("System file manager"),
    );
    put(&applications.join("original.desktop"), &app("My Files"));
    let mime = root.join("config/mimeapps.list");
    let prior =
        "[Default Applications]\ninode/directory=original.desktop;\ntext/plain=old.desktop;\n";
    put(
        &applications.join("amplefile-desktop.desktop"),
        &app("Released AmpleFile"),
    );
    let release_default = "[Default Applications]\ninode/directory=amplefile-desktop.desktop;\ntext/plain=old.desktop;\n";
    put(&mime, release_default);
    assert!(!service.status().unwrap().open_folders_available);
    assert!(service.set(Setting::OpenFolders, true).is_err());
    assert_eq!(fs::read_to_string(&mime).unwrap(), release_default);
    put(&mime, prior);
    let before = service.status().unwrap();
    assert_eq!(before.folder_handler.as_deref(), Some("original.desktop"));
    assert_eq!(before.folder_handler_name.as_deref(), Some("My Files"));
    assert!(before.previous_folder_handler_name.is_none());
    let enabled = service.set(Setting::OpenFolders, true).unwrap();
    assert!(enabled.open_folders);
    assert_eq!(
        enabled.folder_handler_name.as_deref(),
        Some("AmpleFile Rust Development")
    );
    assert_eq!(
        enabled.previous_folder_handler_name.as_deref(),
        Some("My Files")
    );
    fs::remove_file(applications.join("original.desktop")).unwrap();
    let restored = service.set(Setting::OpenFolders, false).unwrap();
    assert!(!restored.open_folders);
    assert_eq!(
        restored.folder_handler_name.as_deref(),
        Some("System file manager")
    );
    assert!(restored.previous_folder_handler_name.is_none());
    assert_eq!(fs::read_to_string(&mime).unwrap(), prior);
    legacy_cleanup(&root, &launcher, &state, &service);
    picker_coexistence(&root, &service);
    let (_backend, requests) = picker::start().unwrap();
    let frontend = Connection::session().unwrap();
    frontend
        .request_name("org.freedesktop.portal.Desktop")
        .unwrap();
    let path =
        OwnedObjectPath::try_from("/org/freedesktop/portal/desktop/request/test/pick").unwrap();
    let submit = |bus: &Connection, op: &str, options: Dict| {
        Proxy::new(
            bus,
            PICKER_BUS,
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.impl.portal.FileChooser",
        )
        .unwrap()
        .call::<_, _, (u32, Dict)>(op, &(&path, "example.app", "", "Select a file", options))
    };
    assert!(submit(&conn, "OpenFile", Dict::new()).is_err());
    let data = root.join("content");
    fs::create_dir(&data).unwrap();
    fs::write(data.join("one.txt"), "one").unwrap();
    let mut folder = data.as_os_str().as_encoded_bytes().to_vec();
    folder.push(0);
    std::thread::scope(|scope| {
        let mut opts = Dict::new();
        opts.insert("current_folder".into(), value(folder.clone()));
        opts.insert(
            "filters".into(),
            value(vec![(
                "Text".to_string(),
                vec![(0u32, "*.txt".to_string())],
            )]),
        );
        let current = ("Markdown".to_owned(), vec![(0_u32, "*.md".to_owned())]);
        opts.insert("current_filter".into(), value(current.clone()));
        opts.insert(
            "choices".into(),
            value(vec![(
                "mode".to_owned(),
                "Open as".to_owned(),
                vec![
                    ("view".to_owned(), "View".to_owned()),
                    ("edit".to_owned(), "Edit".to_owned()),
                ],
                "view".to_owned(),
            )]),
        );
        let request = scope.spawn(|| submit(&frontend, "OpenFile", opts));
        let Event::Open(r) = requests.recv_blocking().unwrap() else {
            panic!()
        };
        assert!(r.matches("one.txt", 0));
        assert!(!r.matches("image.png", 0));
        assert_eq!(r.filter, 1);
        assert_eq!(r.filters[r.filter], current);
        // The frontend may pass an existing selection after changing a filter.
        // The backend preserves the released chooser's file-type validation.
        assert!(!r.matches("one.txt", r.filter));
        assert_eq!(r.choices[0].3, "view");
        let selection = || Selection {
            folder: r.folder.clone(),
            names: vec!["one.txt".into()],
            save_name: String::new(),
            filter: r.filter,
            choices: vec![("mode".into(), "edit".into())],
        };
        r.accept(selection()).unwrap();
        let (code, opts) = request.join().unwrap().unwrap();
        assert_eq!(code, 0);
        let choices =
            Vec::<(String, String)>::try_from(opts["choices"].try_clone().unwrap()).unwrap();
        assert_eq!(choices, [("mode".into(), "edit".into())]);
        assert!(r.accept(selection()).is_err());
        assert_eq!(
            <(String, Vec<(u32, String)>)>::try_from(opts["current_filter"].try_clone().unwrap())
                .unwrap(),
            current,
        );
        let uris = Vec::<String>::try_from(opts["uris"].try_clone().unwrap()).unwrap();
        assert_eq!(
            uris,
            vec![
                url::Url::from_file_path(data.join("one.txt"))
                    .unwrap()
                    .to_string()
            ]
        );
        assert!(matches!(requests.recv_blocking().unwrap(), Event::Close(_)));
        let mut opts = Dict::new();
        opts.insert(
            "files".into(),
            value(vec![b"one.txt\0".to_vec(), b"one.txt\0".to_vec()]),
        );
        let request = scope.spawn(|| submit(&frontend, "SaveFiles", opts));
        let Event::Open(r) = requests.recv_blocking().unwrap() else {
            panic!()
        };
        r.accept(Selection {
            folder: data.clone(),
            names: vec![],
            save_name: String::new(),
            filter: 0,
            choices: vec![],
        })
        .unwrap();
        let (code, opts) = request.join().unwrap().unwrap();
        assert_eq!(code, 0);
        let uris = Vec::<String>::try_from(opts["uris"].try_clone().unwrap()).unwrap();
        assert!(
            uris[0].ends_with("one%20(1).txt") && uris[1].ends_with("one%20(2).txt"),
            "{uris:?}"
        );
        assert!(!data.join("one (1).txt").exists());
        assert!(matches!(requests.recv_blocking().unwrap(), Event::Close(_)));
        let request = scope.spawn(|| {
            submit(
                &frontend,
                "SaveFile",
                Dict::from([
                    ("directory".into(), value(true)),
                    ("modal".into(), value(false)),
                ]),
            )
        });
        let Event::Open(r) = requests.recv_blocking().unwrap() else {
            panic!()
        };
        assert!(!r.directory, "SaveFile lists both files and folders");
        assert!(!r.modal);
        let cancel = |bus: &Connection| {
            Proxy::new(
                bus,
                PICKER_BUS,
                &*path,
                "org.freedesktop.impl.portal.Request",
            )
            .unwrap()
            .call::<_, _, ()>("Close", &())
        };
        assert!(cancel(&conn).is_err());
        cancel(&frontend).unwrap();
        assert_eq!(request.join().unwrap().unwrap().0, 1);
        assert!(matches!(requests.recv_blocking().unwrap(), Event::Close(_)));
        let request = scope.spawn(|| submit(&frontend, "OpenFile", Dict::new()));
        let Event::Open(r) = requests.recv_blocking().unwrap() else {
            panic!()
        };
        r.fail();
        let (status, result) = request.join().unwrap().unwrap();
        assert_eq!(status, 2);
        assert!(result.is_empty());
    });
}

#[test]
fn picker_enable_failures_restore_previous_files() {
    let scratch = tempfile::tempdir().unwrap();
    let child = Command::new(env::current_exe().unwrap())
        .args(["--exact", "picker_reload_failure_child", "--nocapture"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", scratch.path().join("home"))
        .env("XDG_DATA_HOME", scratch.path().join("data"))
        .env("XDG_CONFIG_HOME", scratch.path().join("config"))
        .env("XDG_CACHE_HOME", scratch.path().join("cache"))
        .env("XDG_RUNTIME_DIR", scratch.path().join("runtime"))
        .env("XDG_CONFIG_DIRS", scratch.path().join("sysconfig"))
        .env("XDG_DATA_DIRS", scratch.path().join("sysdata"))
        .env("XDG_CURRENT_DESKTOP", "TEST")
        .env("AMPLEFILE_TEST_PICKER_FAILURE", scratch.path())
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}", scratch.path().join("absent-bus").display()),
        )
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
}

#[test]
fn picker_reload_failure_child() {
    let Some(root) = env::var_os("AMPLEFILE_TEST_PICKER_FAILURE").map(PathBuf::from) else {
        return;
    };
    let service =
        LinuxFileManager::open(&env::current_exe().unwrap(), &root.join("state"), |_| {}).unwrap();
    let (preference, _, _) = picker_paths(&root);
    let previous = "[preferred]\norg.freedesktop.impl.portal.FileChooser=gtk;\n";
    put(&preference, previous);
    let error = service.set(Setting::FilePicker, true).unwrap_err();
    assert!(
        error.to_string().contains("Could not reload D-Bus"),
        "{error}"
    );
    assert_eq!(fs::read_to_string(&preference).unwrap(), previous);
    assert!(!service.status().unwrap().file_picker);
    assert!(
        !root
            .join(format!("data/dbus-1/services/{PICKER_BUS}.service"))
            .exists()
    );
    assert!(
        !root
            .join("data/xdg-desktop-portal/portals/amplefile-native.portal")
            .exists()
    );

    // Reading the dangling preference gives no existing override. Writing it
    // fails after both backend files have been written, before any bus call.
    let missing = root.join("missing-preference");
    fs::remove_file(&preference).unwrap();
    std::os::unix::fs::symlink(&missing, &preference).unwrap();
    let backend = root.join(format!("data/dbus-1/services/{PICKER_BUS}.service"));
    let previous_backend = "# Installed by com.amplefile.desktop.rust-development\nprevious\n";
    put(&backend, previous_backend);
    let error = service.set(Setting::FilePicker, true).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert_eq!(fs::read_link(&preference).unwrap(), missing);
    assert_eq!(fs::read_to_string(backend).unwrap(), previous_backend);
    assert!(
        !root
            .join("data/xdg-desktop-portal/portals/amplefile-native.portal")
            .exists()
    );
}

const KEY: &str = "org.freedesktop.impl.portal.FileChooser";
const OLD_REVEAL: &str = "org.freedesktop.FileManager1";
const OLD_PICKER: &str = "org.freedesktop.impl.portal.desktop.amplefile";
const OLD_OWN: &str = "# Installed by AmpleFile\n";
const OLD_REVEAL_MARK: &str =
    "# Written by AmpleFile for Settings → File Manager → Show Files from Other Apps.\n";
const OLD_REVEAL_HINT: &str = "# Turning that off restores the previous service.\n";
const RELEASE_REVEAL_HINT: &str =
    "# Turning that off removes this file and puts back any file it replaced.\n";

fn picker_paths(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
    (
        root.join("config/xdg-desktop-portal/test-portals.conf"),
        root.join(format!("data/dbus-1/services/{OLD_PICKER}.service")),
        root.join("data/xdg-desktop-portal/portals/amplefile.portal"),
    )
}

fn install_legacy_picker(root: &Path, exec: &str) -> (String, String) {
    let (_, service, portal) = picker_paths(root);
    let activate = format!("{OLD_OWN}[D-BUS Service]\nName={OLD_PICKER}\nExec={exec}\n");
    let descriptor = format!("{OLD_OWN}[portal]\nDBusName={OLD_PICKER}\nInterfaces={KEY};\n");
    put(&service, &activate);
    put(&portal, &descriptor);
    (activate, descriptor)
}

fn legacy_cleanup(root: &Path, launcher: &Path, state: &Path, running: &LinuxFileManager) {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let reveal = root.join(format!("data/dbus-1/services/{OLD_REVEAL}.service"));
    let (user, picker, portal) = picker_paths(root);
    let release = format!(
        "{OLD_REVEAL_MARK}{RELEASE_REVEAL_HINT}[D-BUS Service]\nName={OLD_REVEAL}\nExec=/opt/AmpleFile/amplefile-desktop\n"
    );
    let legacy = format!(
        "{OLD_REVEAL_MARK}{OLD_REVEAL_HINT}# amplefile-replaced: {}\n[D-BUS Service]\nName={OLD_REVEAL}\nExec='{}'\n",
        STANDARD.encode(&release),
        launcher.display()
    );
    let preference = format!(
        "[preferred]\ndefault=gtk;\n{KEY}=amplefile;gtk;kde\n[another group]\n{KEY}=amplefile;\n"
    );
    let fallback = preference.replacen("amplefile;", "", 1);
    put(&reveal, &legacy);
    put(&user, &preference);
    install_legacy_picker(
        root,
        &format!("'{}' --file-picker-portal", launcher.display()),
    );
    let started = LinuxFileManager::open(launcher, state, |_| {}).unwrap();
    assert!(!started.status().unwrap().show_files);
    assert!(!started.status().unwrap().file_picker);
    assert_eq!(fs::read_to_string(&reveal).unwrap(), release);
    assert_eq!(fs::read_to_string(&user).unwrap(), fallback);
    assert!(!picker.exists());
    assert!(!portal.exists());

    // Edits made by an earlier preview while this one is running are cleaned
    // up by the off switches as well. The package path can already be gone.
    put(
        &reveal,
        &format!(
            "{OLD_REVEAL_MARK}{OLD_REVEAL_HINT}[D-BUS Service]\nName={OLD_REVEAL}\nExec=/opt/amplefile-native-local/amplefile-desktop\n"
        ),
    );
    put(&user, &preference);
    install_legacy_picker(
        root,
        "/opt/amplefile-native-local/amplefile-desktop --file-picker-portal",
    );
    running.set(Setting::ShowFiles, false).unwrap();
    running.set(Setting::FilePicker, false).unwrap();
    assert!(!reveal.exists());
    assert!(!picker.exists());
    assert!(!portal.exists());
    assert_eq!(fs::read_to_string(&user).unwrap(), fallback);

    // The shared marker alone is insufficient. Match the command as well.
    put(
        &reveal,
        &release.replace(RELEASE_REVEAL_HINT, OLD_REVEAL_HINT),
    );
    put(&user, &preference);
    let (release_picker, release_portal) = install_legacy_picker(
        root,
        "/usr/bin/python3 '/opt/AmpleFile/resources/file-picker/portal.py'",
    );
    LinuxFileManager::open(launcher, state, |_| {}).unwrap();
    running.set(Setting::ShowFiles, false).unwrap();
    running.set(Setting::FilePicker, false).unwrap();
    assert_eq!(
        fs::read_to_string(reveal).unwrap(),
        release.replace(RELEASE_REVEAL_HINT, OLD_REVEAL_HINT)
    );
    assert_eq!(fs::read_to_string(&user).unwrap(), preference);
    assert_eq!(fs::read_to_string(&picker).unwrap(), release_picker);
    assert_eq!(fs::read_to_string(&portal).unwrap(), release_portal);
    fs::remove_file(user).unwrap();
    fs::remove_file(picker).unwrap();
    fs::remove_file(portal).unwrap();
}

fn picker_coexistence(root: &Path, service: &LinuxFileManager) {
    let config = root.join("sysdata/xdg-desktop-portal/test-portals.conf");
    let (user, release_service, release_portal) = picker_paths(root);
    let inherited = format!("[preferred]\ndefault=gtk;\n{KEY}=gtk;kde;\n");
    put(&config, &inherited);
    assert!(service.set(Setting::FilePicker, true).unwrap().file_picker);
    assert_eq!(
        fs::read_to_string(&user).unwrap().lines().last().unwrap(),
        format!("{KEY}=amplefile-native;gtk;kde;")
    );
    assert!(!service.set(Setting::FilePicker, false).unwrap().file_picker);
    assert!(!user.exists());
    assert_eq!(fs::read_to_string(config).unwrap(), inherited);
    let release = format!("[preferred]\n{KEY}=amplefile;gtk;\n");
    let together = format!("[preferred]\n{KEY}=amplefile;amplefile-native;gtk;\n");
    put(&user, &release);
    let (activate, portal) = install_legacy_picker(
        root,
        "/usr/bin/python3 '/opt/AmpleFile/resources/file-picker/portal.py'",
    );

    assert!(!service.status().unwrap().file_picker);
    let status = service.set(Setting::FilePicker, true).unwrap();
    assert!(
        status.file_picker && status.file_picker_available && status.file_picker_behind_release
    );
    let preview_service = root.join(format!("data/dbus-1/services/{PICKER_BUS}.service"));
    let correct = fs::read_to_string(&preview_service).unwrap();
    let stale = correct
        .lines()
        .map(|line| {
            if line.starts_with("Exec=") {
                "Exec=/missing/amplefile --file-picker-portal"
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    put(&preview_service, &stale);
    assert!(!service.status().unwrap().file_picker);
    assert!(service.set(Setting::FilePicker, true).unwrap().file_picker);
    assert_eq!(fs::read_to_string(&preview_service).unwrap(), correct);
    assert_eq!(fs::read_to_string(&user).unwrap(), together);
    assert!(!service.set(Setting::FilePicker, false).unwrap().file_picker);
    assert_eq!(fs::read_to_string(&user).unwrap(), release);
    assert_eq!(fs::read_to_string(&release_service).unwrap(), activate);
    assert_eq!(fs::read_to_string(&release_portal).unwrap(), portal);
    service.set(Setting::FilePicker, true).unwrap();
    assert_eq!(fs::read_to_string(&user).unwrap(), together);

    let after_release = format!("[preferred]\n{KEY}=amplefile-native;gtk;\n");
    release_picker_off(root, Some(&after_release));
    assert_eq!(fs::read_to_string(&user).unwrap(), after_release);
    assert!(!release_service.exists());
    assert!(!release_portal.exists());
    let status = service.status().unwrap();
    assert!(status.file_picker && !status.file_picker_behind_release);
    assert!(!service.set(Setting::FilePicker, false).unwrap().file_picker);
    assert_eq!(
        fs::read_to_string(&user).unwrap(),
        format!("[preferred]\n{KEY}=gtk;\n")
    );

    // If the preview was enabled first, its removal lets the release clean up
    // the copied config after the last picker is turned off.
    fs::remove_file(&user).unwrap();
    assert!(service.set(Setting::FilePicker, true).unwrap().file_picker);
    let preview_config = fs::read_to_string(&user).unwrap();
    put(
        &user,
        &preview_config.replacen(
            &format!("{KEY}=amplefile-native;"),
            &format!("{KEY}=amplefile;amplefile-native;"),
            1,
        ),
    );
    install_legacy_picker(
        root,
        "/usr/bin/python3 '/opt/AmpleFile/resources/file-picker/portal.py'",
    );
    assert!(!service.set(Setting::FilePicker, false).unwrap().file_picker);
    assert!(
        fs::read_to_string(&user)
            .unwrap()
            .contains(&format!("{KEY}=amplefile;gtk;kde;"))
    );
    release_picker_off(root, None);
    assert!(!user.exists());
    assert!(!release_service.exists());
    assert!(!release_portal.exists());
}

fn release_picker_off(root: &Path, remaining_user_config: Option<&str>) {
    if let Some(script) = env::var_os("AMPLEFILE_RELEASE_PICKER_CONFIGURE") {
        let result = Command::new("/usr/bin/python3")
            .arg(script)
            .arg("disable")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    } else {
        // 0.4.1 strips the first ID and removes its resource files. It
        // removes the user copy if the remaining choices match the system.
        let (user, service, portal) = picker_paths(root);
        if let Some(config) = remaining_user_config {
            put(&user, config);
        } else {
            fs::remove_file(user).unwrap();
        }
        fs::remove_file(service).unwrap();
        fs::remove_file(portal).unwrap();
    }
}
