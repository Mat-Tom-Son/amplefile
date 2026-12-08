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
        "sysdata",
        "sysconfig",
        "runtime",
        "state",
    ] {
        fs::create_dir_all(scratch.path().join(dir)).unwrap();
    }
    let out = Command::new("dbus-run-session")
        .arg("--")
        .arg(env::current_exe().unwrap())
        .args(["--exact", "private_session_child", "--nocapture"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("AMPLEFILE_TEST_BUS_ROOT", scratch.path())
        .env("HOME", scratch.path().join("home"))
        .env("XDG_DATA_HOME", scratch.path().join("data"))
        .env("XDG_CONFIG_HOME", scratch.path().join("config"))
        .env("XDG_RUNTIME_DIR", scratch.path().join("runtime"))
        .env("XDG_DATA_DIRS", scratch.path().join("sysdata"))
        .env("XDG_CONFIG_DIRS", scratch.path().join("sysconfig"))
        .env("XDG_CURRENT_DESKTOP", "TEST")
        .output()
        .unwrap();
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
    released.request_name("org.freedesktop.FileManager1").unwrap();
    let status = service.set(Setting::ShowFiles, true).unwrap();
    assert_eq!(fs::read_to_string(&activation).unwrap(), previous);
    assert!(root.join(format!("data/dbus-1/services/{FILE_REVEAL_BUS}.service")).is_file());
    assert!(zbus::blocking::fdo::DBusProxy::new(&released).unwrap()
        .get_name_owner("org.freedesktop.FileManager1".try_into().unwrap())
        .is_ok_and(|owner| Some(owner.as_str()) == released.unique_name().map(|name| name.as_str())));
    assert_eq!(status.show_files_state, "Ready");
    let conn = Connection::session().unwrap();
    let proxy = Proxy::new(
        &conn,
        FILE_REVEAL_BUS,
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1",
    )
    .unwrap();
    let uris = vec![
        "https://example.org/",
        "file://elsewhere/x",
        "file:///x%ZZ",
        "file:///one/a%20b",
        "file:///one/c",
        "file:///two/c",
    ];
    proxy.call::<_, _, ()>("ShowItems", &(uris, "")).unwrap();
    let got = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(got.len(), 2);
    assert_eq!(
        got[0],
        fm::OpenTarget {
            folder: "/one".into(),
            selected: Some("/one/a b".into())
        }
    );
    proxy
        .call::<_, _, ()>("ShowFolders", &(vec!["file://localhost/path"], ""))
        .unwrap();
    assert_eq!(rx.recv().unwrap()[0].selected, None);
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
    put(&applications.join("amplefile-desktop.desktop"), &app("Released AmpleFile"));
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
    let cfg = root.join("sysdata/xdg-desktop-portal/test-portals.conf");
    let inherited = "[preferred]\ndefault=gtk;\norg.freedesktop.impl.portal.FileChooser=gtk;kde;\n";
    put(&cfg, inherited);
    assert!(service.set(Setting::FilePicker, true).unwrap().file_picker);
    let user = root.join("config/xdg-desktop-portal/test-portals.conf");
    assert!(
        fs::read_to_string(&user)
            .unwrap()
            .contains("amplefile-native;gtk;kde;")
    );
    assert!(!service.set(Setting::FilePicker, false).unwrap().file_picker);
    assert!(!user.exists());
    assert_eq!(fs::read_to_string(cfg).unwrap(), inherited);
    let release_picker = "[preferred]\norg.freedesktop.impl.portal.FileChooser=amplefile;gtk;\n";
    put(&user, release_picker);
    assert!(!service.status().unwrap().file_picker_available);
    assert!(service.set(Setting::FilePicker, true).is_err());
    assert_eq!(fs::read_to_string(&user).unwrap(), release_picker);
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
        let request = scope.spawn(|| submit(&frontend, "OpenFile", opts));
        let Event::Open(r) = requests.recv_blocking().unwrap() else {
            panic!()
        };
        assert!(r.matches("one.txt", 0));
        assert!(!r.matches("image.png", 0));
        r.accept(Selection {
            folder: r.folder.clone(),
            names: vec!["one.txt".into()],
            save_name: String::new(),
            filter: 0,
            choices: vec![],
        })
        .unwrap();
        let (code, opts) = request.join().unwrap().unwrap();
        assert_eq!(code, 0);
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
        let request = scope.spawn(|| submit(&frontend, "SaveFile", Dict::new()));
        let Event::Open(_r) = requests.recv_blocking().unwrap() else {
            panic!()
        };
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
    });
}
