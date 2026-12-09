//! A private, standards-speaking panel accepts the native Linux status item.
use super::*;
use amplefile_engine::{Harness, TurnRequest};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use zbus::blocking::{Proxy, connection};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value as BusValue};

type MenuNode = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

fn activate_menu_item(menu: &Proxy<'_>, label: &str) -> Result<()> {
    let (_, (_, _, rows)): (u32, MenuNode) =
        menu.call("GetLayout", &(0_i32, 1_i32, vec!["label"]))?;
    let id = rows
        .into_iter()
        .find_map(|item| {
            let (id, props, _): MenuNode = item.try_into().ok()?;
            let name = props.get("label")?;
            (<&str>::try_from(name).ok() == Some(label)).then_some(id)
        })
        .ok_or_else(|| format!("The private tray has no {label} action"))?;
    menu.call::<_, _, ()>("Event", &(id, "clicked", BusValue::from(0_i32), 0_u32))?;
    Ok(())
}
struct Panel(Arc<Mutex<Option<String>>>);
#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Panel {
    fn register_status_notifier_item(&self, service: &str) {
        *self.0.lock().expect("private panel lock") = Some(service.into());
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.0.lock().unwrap().iter().cloned().collect()
    }
    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}
pub fn scenario(evidence: &Path) -> Result<()> {
    let local = Arc::new(Mutex::new(None::<String>));
    let bus = connection::Builder::session()?
        .name("org.kde.StatusNotifierWatcher")?
        .serve_at("/StatusNotifierWatcher", Panel(local.clone()))?
        .build()?;
    let home = evidence.join("home");
    fs::create_dir_all(&home)?;
    let folder = home.join("Tray Folder");
    fs::create_dir(&folder)?;
    fs::write(folder.join("visible.txt"), "native tray fixture")?;
    let bin = env::current_exe()?
        .parent()
        .and_then(Path::parent)
        .ok_or("Missing desktop executable")?
        .join("amplefile-desktop");
    let state = evidence.join("state");
    for directory in [
        home.join(".config"),
        home.join(".local/share"),
        home.join(".cache"),
        home.join("runtime"),
    ] {
        fs::create_dir_all(directory)?;
    }
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(home.join("runtime"), fs::Permissions::from_mode(0o700))?;
    let programs = home.join("bin");
    fs::create_dir_all(&programs)?;
    let pi = programs.join("pi");
    fs::write(
        &pi,
        include_bytes!("../../../../benchmarks/native/product-parity/worker-chat/pi-fixture.py"),
    )?;
    fs::set_permissions(&pi, fs::Permissions::from_mode(0o700))?;
    previously_onboarded(&state)?;
    let mut app = WindowProcess(
        Command::new(bin)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("XDG_RUNTIME_DIR", home.join("runtime"))
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
            .env("PATH", format!("{}:/usr/bin:/bin", programs.display()))
            .env("PI_CODING_AGENT_DIR", home.join("pi"))
            .arg(&folder)
            .spawn()?,
        state,
    );
    wait_until(
        || local.lock().unwrap().is_some(),
        "StatusNotifierItem registered with the private panel",
    )?;
    let service = local.lock().unwrap().clone().unwrap();
    let item = Proxy::new(
        &bus,
        service,
        "/StatusNotifierItem",
        "org.kde.StatusNotifierItem",
    )?;
    assert_eq!(item.get_property::<String>("Title")?, "AmpleFile");
    assert!(item.get_property::<bool>("ItemIsMenu")?);
    let icons = item.get_property::<Vec<(i32, i32, Vec<u8>)>>("IconPixmap")?;
    assert_eq!(
        icons.iter().map(|row| (row.0, row.1)).collect::<Vec<_>>(),
        [(16, 16), (32, 32)]
    );
    let menu_path = item.get_property::<OwnedObjectPath>("Menu")?;
    let service = item.destination().clone();
    let menu = Proxy::new(&bus, service, menu_path, "com.canonical.dbusmenu")?;
    let mut id = String::new();
    wait_until(
        || {
            id = xd(&["search", "--onlyvisible", "--name", "^AmpleFile$"]).unwrap_or_default();
            !id.is_empty()
        },
        "file manager",
    )?;
    xd(&["windowfocus", &id])?;
    wait_for_first_paint(&id)?;
    let properties = Proxy::new(
        &bus,
        item.destination().clone(),
        "/StatusNotifierItem",
        "org.freedesktop.DBus.Properties",
    )?;
    type StatusNotifierTooltip = (String, Vec<(i32, i32, Vec<u8>)>, String, String);
    let tooltip = || -> Result<String> {
        let value: OwnedValue =
            properties.call("Get", &("org.kde.StatusNotifierItem", "ToolTip"))?;
        let (_, _, title, _): StatusNotifierTooltip = value.try_into()?;
        Ok(title)
    };
    let host = amplefile_host::HostClient::connect(&app.1)?;
    let turn = host.start_agent(TurnRequest {
        id: Uuid::new_v4(),
        chat_id: "conversation-tray-fixture".into(),
        cwd: folder,
        harness: Harness::Pi,
        prompt: "fixture waiting".into(),
        model: Some("chat-fixture".into()),
    })?;
    wait_until(
        || tooltip().is_ok_and(|title| title == "AmpleFile — working on a task"),
        "the StatusNotifier tooltip describing the running Agent turn",
    )?;
    fs::create_dir_all(home.join("peer"))?;
    fs::write(home.join("peer/settle"), "settle")?;
    wait_until(
        || {
            host.get(turn.request.id)
                .is_ok_and(|turn| turn.status.is_terminal())
                && tooltip().is_ok_and(|title| title == "AmpleFile")
        },
        "the Agent turn and tray tooltip settling",
    )?;
    activate_menu_item(&menu, "AmpleFile Agent")?;
    let mut first_agent = String::new();
    wait_until(
        || {
            first_agent =
                xd(&["search", "--onlyvisible", "--name", "^AmpleFile Agent"]).unwrap_or_default();
            !first_agent.is_empty()
        },
        "initial tray activation",
    )?;
    xd(&["windowfocus", &first_agent])?;
    wait_for_first_paint(&first_agent)?;
    capture(&first_agent, evidence, "first-agent.png")?;
    xd(&["key", "ctrl+w"])?;
    wait_until(
        || xd(&["search", "--onlyvisible", "--name", "^AmpleFile Agent"]).is_err(),
        "closed Agent",
    )?;
    xd(&["windowfocus", &id, "key", "ctrl+w"])?;
    wait_until(
        || xd(&["search", "--onlyvisible", "--name", "^AmpleFile$"]).is_err(),
        "closed file manager",
    )?;
    wait_until(
        || app.0.try_wait().ok().flatten().is_some(),
        "released GPU window process",
    )?;
    assert_eq!(item.get_property::<String>("Title")?, "AmpleFile");
    activate_menu_item(&menu, "Open AmpleFile")?;
    wait_until(
        || {
            id = xd(&["search", "--onlyvisible", "--name", "^AmpleFile$"]).unwrap_or_default();
            !id.is_empty()
        },
        "tray menu restored the file manager",
    )?;
    assert!(xd(&["search", "--onlyvisible", "--name", "^AmpleFile Agent"]).is_err());
    activate_menu_item(&menu, "AmpleFile Agent")?;
    wait_until(
        || {
            id = xd(&["search", "--onlyvisible", "--name", "^AmpleFile Agent"]).unwrap_or_default();
            !id.is_empty()
        },
        "Agent reopened from the tray menu",
    )?;
    xd(&["windowfocus", &id])?;
    wait_for_first_paint(&id)?;
    capture(&id, evidence, "tray-agent.png")?;
    xd(&["windowfocus", &id, "key", "ctrl+q"])?;
    wait_until(
        || {
            xd(&["search", "--onlyvisible", "--name", "^AmpleFile Agent"]).is_err()
                && amplefile_host::HostClient::connect(&app.1).is_err()
        },
        "Quit closed the Agent and its background host",
    )?;
    println!(
        "{}",
        json!({"result":"passed","privateStatusNotifierWatcher":true,"lastWindowClosed":true,
            "trayMenuOpenedFileManager":true,"trayMenuOpenedAgent":true,"runningTooltip":true,"evidence":evidence})
    );
    Ok(())
}
