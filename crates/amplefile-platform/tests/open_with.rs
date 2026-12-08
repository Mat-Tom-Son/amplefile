#![cfg(target_os = "linux")]

use amplefile_platform::linux_file_manager::open_with::{applications, launch, launch_picked};
use std::{env, fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

fn write(root: &Path, relative: &str, body: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

#[test]
fn pdf_handlers_follow_isolated_xdg_and_launch_the_chosen_entry() {
    let var = "AMPLEFILE_TEST_OPEN_WITH_ROOT";
    if let Some(root) = env::var_os(var) {
        let root = Path::new(&root);
        let files = [root.join("a & b.pdf"), root.join("-second.pdf")];
        if env::var_os("AMPLEFILE_TEST_OPEN_WITH_FALLBACK").is_some() {
            let terminal = root.join("elsewhere/terminal.desktop");
            let failure = launch_picked(&terminal, &files[0]).unwrap_err();
            assert_eq!(
                failure.to_string(),
                "Couldn't open with Terminal Viewer. Terminal Viewer runs in a terminal, and no terminal launcher (gio or xdg-terminal-exec) is available."
            );
            launch_picked(&root.join("elsewhere/picked.desktop"), &files[1]).unwrap();
            let expected = format!("picked\n{}\nclean:GNOME\n", files[1].display());
            let log = root.join("launch.log");
            for _ in 0..100 {
                if fs::read_to_string(&log).is_ok_and(|s| s == expected) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert_eq!(fs::read_to_string(&log).unwrap(), expected);
            return;
        }
        let apps = applications(&files[0]);
        assert_eq!(
            apps.iter()
                .map(|app| app.label.as_str())
                .collect::<Vec<_>>(),
            [
                "Viewer (preferred) (Default)",
                "Viewer (another)",
                "Added Viewer",
                "Parent Viewer"
            ]
        );
        assert_eq!(
            apps[0].icon,
            Some(root.join("data/icons/Inherited/scalable/apps/viewer.svg"))
        );
        launch(&apps[1], &files[0]).unwrap();
        let log = root.join("launch.log");
        let assert_launch = |app: &str, file: &Path| {
            let expect = format!("{app}\n{}\nclean:GNOME\n", file.display());
            for _ in 0..100 {
                if fs::read_to_string(&log).is_ok_and(|s| s == expect) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert_eq!(fs::read_to_string(&log).unwrap(), expect);
        };
        assert_launch("another", &files[0]);
        launch_picked(&root.join("elsewhere/picked.desktop"), &files[1]).unwrap();
        assert_launch("picked", &files[1]);
        launch_picked(&root.join("executable"), &files[0]).unwrap();
        assert_launch("executable", &files[0]);
        assert_eq!(
            applications(&root.join("table.csv"))
                .iter()
                .map(|a| a.label.as_str())
                .collect::<Vec<_>>(),
            ["Plain Editor (Default)"]
        );
        return;
    }

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write(
        root,
        "record",
        "#!/bin/sh\n{ for arg do printf '%s\\n' \"$arg\"; done; printf '%s\\n' \"${GDK_BACKEND:-clean}:$XDG_CURRENT_DESKTOP\"; } > \"$HOME/launch.log\"\n",
    );
    write(
        root,
        "executable",
        "#!/bin/sh\nexec \"$HOME/record\" executable \"$@\"\n",
    );
    for name in ["executable", "record"] {
        fs::set_permissions(root.join(name), fs::Permissions::from_mode(0o700)).unwrap();
    }
    let entry = |name: &str, id: &str, extra: &str| {
        format!(
            "[Desktop Entry]\nType=Application\nName={name}\nExec=\"{}/record\" {id} %F\n{extra}\n",
            root.display()
        )
    };
    for (path, name, id, extra) in [
        (
            "data/applications/preferred.desktop",
            "Viewer",
            "preferred",
            "NoDisplay=true\nIcon=viewer",
        ),
        (
            "system/applications/another.desktop",
            "Viewer",
            "another",
            "MimeType=application/pdf;\nOnlyShowIn=GNOME;\nNotShowIn=KDE;",
        ),
        (
            "system/applications/removed.desktop",
            "Removed",
            "removed",
            "MimeType=application/pdf;",
        ),
        (
            "system/applications/hidden.desktop",
            "Hidden",
            "hidden",
            "MimeType=application/pdf;",
        ),
        (
            "system/applications/wrong-desktop.desktop",
            "Wrong Desktop",
            "wrong",
            "MimeType=application/pdf;\nOnlyShowIn=KDE;\nNotShowIn=GNOME;",
        ),
        (
            "system/applications/plain-editor.desktop",
            "Plain Editor",
            "plain",
            "MimeType=text/plain;",
        ),
        (
            "system/applications/parent.desktop",
            "Parent Viewer",
            "parent",
            "MimeType=application/document;",
        ),
        (
            "data/applications/added.desktop",
            "Added Viewer",
            "added",
            "",
        ),
        ("elsewhere/picked.desktop", "Picked Viewer", "picked", ""),
    ] {
        write(root, path, &entry(name, id, extra));
    }
    write(
        root,
        "data/applications/hidden.desktop",
        "[Desktop Entry]\nHidden=true\n",
    );
    write(
        root,
        "config/gnome-mimeapps.list",
        "[Default Applications]\napplication/pdf=preferred.desktop;\n[Added Associations]\napplication/pdf=another.desktop;added.desktop;\n[Removed Associations]\napplication/pdf=removed.desktop;\n",
    );
    write(
        root,
        "system/mime/subclasses",
        "application/pdf application/document\n",
    );
    write(
        root,
        "system/mime/globs2",
        "50:application/pdf:*.pdf\n50:text/csv:*.csv\n",
    );
    write(
        root,
        "data/icons/Fixture/index.theme",
        "[Icon Theme]\nName=Fixture\nInherits=Inherited\n",
    );
    write(
        root,
        "data/icons/Inherited/index.theme",
        "[Icon Theme]\nName=Inherited\nDirectories=scalable/apps\n[scalable/apps]\nType=Scalable\nSize=16\nMinSize=8\nMaxSize=64\n",
    );
    write(
        root,
        "data/icons/Inherited/scalable/apps/viewer.svg",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\"/>",
    );
    for path in ["a & b.pdf", "-second.pdf"] {
        write(root, path, "%PDF-1.7\n");
    }

    write(root, "table.csv", "one,two\n");
    write(
        root,
        "elsewhere/terminal.desktop",
        &entry("Terminal Viewer", "terminal", "Terminal=true"),
    );
    let status = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "pdf_handlers_follow_isolated_xdg_and_launch_the_chosen_entry",
        ])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", root)
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_DATA_DIRS", root.join("system"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_CONFIG_DIRS", root.join("system-config"))
        .env("XDG_CURRENT_DESKTOP", "GNOME:KDE")
        .env("ORIGINAL_XDG_CURRENT_DESKTOP", "GNOME")
        .env("GDK_BACKEND", "fixture")
        .env("XDG_ICON_THEME", "Fixture")
        .env(var, root)
        .status()
        .unwrap();
    assert!(status.success());
    let fallback = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "pdf_handlers_follow_isolated_xdg_and_launch_the_chosen_entry",
        ])
        .env_clear()
        .env("PATH", root.join("no-programs"))
        .env("HOME", root)
        .env("XDG_CURRENT_DESKTOP", "GNOME")
        .env("AMPLEFILE_TEST_OPEN_WITH_FALLBACK", "1")
        .env(var, root)
        .status()
        .unwrap();
    assert!(fallback.success());
}
