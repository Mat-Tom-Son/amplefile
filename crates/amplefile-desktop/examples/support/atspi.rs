use std::{
    process::{Child, Command},
    thread::sleep,
    time::{Duration, Instant},
};
use zbus::{
    blocking::{Connection, Proxy, connection::Builder},
    zvariant::OwnedObjectPath,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

// Numeric roles from the AT-SPI Accessible.GetRole interface.
#[derive(Clone, Copy)]
#[repr(u32)]
pub(crate) enum Role {
    CheckBox = 7,
    ColumnHeader = 10,
    ComboBox = 11,
    Dialog = 16,
    ListItem = 32,
    MenuItem = 35,
    PageTab = 37,
    ProgressBar = 42,
    Button = 43,
    RadioMenuItem = 45,
    Separator = 50,
    StatusBar = 54,
    Table = 55,
    TableCell = 56,
    ToggleButton = 62,
    Entry = 79,
    Heading = 83,
    TableRow = 90,
    ListBox = 98,
    Notification = 101,
    BlockQuote = 105,
}

struct Service(Child);

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(crate) struct Session {
    pub(crate) bus: Connection,
    _registry: Service,
    _launcher: Option<Service>,
}

impl Session {
    pub(crate) fn start() -> Result<Self> {
        let session = Connection::session()?;
        let dbus = zbus::blocking::fdo::DBusProxy::new(&session)?;
        let name = zbus::names::BusName::try_from("org.a11y.Bus")?;
        let launcher = if dbus.name_has_owner(name.clone())? {
            None
        } else {
            let launcher = Service(
                Command::new("/usr/libexec/at-spi-bus-launcher")
                    // The private session has no systemd user manager for the broker.
                    .env("ATSPI_DBUS_IMPLEMENTATION", "dbus-daemon")
                    .args(["--launch-immediately", "--a11y=1", "--screen-reader=1"])
                    .spawn()?,
            );
            let deadline = Instant::now() + Duration::from_secs(5);
            while !dbus.name_has_owner(name.clone())? {
                if Instant::now() >= deadline {
                    return Err("Timed out starting the private accessibility bus".into());
                }
                sleep(Duration::from_millis(25));
            }
            Some(launcher)
        };
        Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Status")?
            .set_property("IsEnabled", true)?;
        let address: String =
            Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus")?
                .call("GetAddress", &())?;
        let registry = Service(
            Command::new("/usr/libexec/at-spi2-registryd")
                .env("AT_SPI_BUS_ADDRESS", &address)
                .spawn()?,
        );
        let bus = Builder::address(address.as_str())?.build()?;
        let dbus = zbus::blocking::fdo::DBusProxy::new(&bus)?;
        let name = zbus::names::BusName::try_from("org.a11y.atspi.Registry")?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while !dbus.name_has_owner(name.clone())? {
            if Instant::now() >= deadline {
                return Err("Timed out starting the private accessibility registry".into());
            }
            sleep(Duration::from_millis(25));
        }
        Ok(Self {
            bus,
            _registry: registry,
            _launcher: launcher,
        })
    }

    pub(crate) fn activate_toggle(&self, label: &str, pressed: bool) -> Result<()> {
        // AccessKit publishes a Switch as an AT-SPI ToggleButton. In that
        // role the on state is ATSPI_STATE_PRESSED (bit 20).
        const ENABLED: u32 = 1 << 8;
        const PRESSED: u32 = 1 << 20;
        let item = self.find_when(Role::ToggleButton, label, |proxy| {
            let state: Vec<u32> = proxy.call("GetState", &())?;
            Ok(state
                .first()
                .is_some_and(|part| part & ENABLED != 0 && (part & PRESSED != 0) == pressed))
        })?;
        item.activate(&self.bus)
    }

    pub(crate) fn find(&self, role: Role, label: &str) -> Result<Item> {
        self.find_when(role, label, |_| Ok(true))
    }

    pub(crate) fn find_when(
        &self,
        role: Role,
        label: &str,
        mut ready: impl FnMut(&Proxy<'_>) -> Result<bool>,
    ) -> Result<Item> {
        wait_for_matching(&self.bus, &[label], |item| {
            let proxy = item.proxy(&self.bus, "org.a11y.atspi.Accessible")?;
            let actual: u32 = proxy.call("GetRole", &())?;
            Ok(actual == role as u32 && ready(&proxy)?)
        })
    }

    pub(crate) fn activate(&self, role: Role, label: &str) -> Result<()> {
        activate_named_when(&self.bus, &[label], |item| item.has_role(&self.bus, role))
    }

    pub(crate) fn activate_one_of(&self, role: Role, labels: &[&str]) -> Result<()> {
        activate_named_when(&self.bus, labels, |item| {
            Ok(item.has_role(&self.bus, role)? && item.in_active_window(&self.bus)?)
        })
    }

    pub(crate) fn bounds_when(
        &self,
        role: Role,
        label: &str,
        mut ready: impl FnMut(&Proxy<'_>) -> Result<bool>,
    ) -> Result<(i32, i32, i32, i32)> {
        let mut bounds = None;
        self.find_when(role, label, |item| {
            if !ready(item)? {
                return Ok(false);
            }
            let component = Proxy::new(
                item.connection(),
                item.destination().clone(),
                item.path().clone(),
                "org.a11y.atspi.Component",
            )?;
            let (rect @ (_, _, width, height),): ((i32, i32, i32, i32),) =
                component.call("GetExtents", &(0u32,))?;
            bounds = (width > 0 && height > 0).then_some(rect);
            Ok(bounds.is_some())
        })?;
        bounds.ok_or_else(|| format!("No screen bounds for {label:?}").into())
    }

    pub(crate) fn select_menu_option(&self, menu: &str, option: &str) -> Result<()> {
        self.activate(Role::Button, menu)?;
        self.activate(Role::RadioMenuItem, option)
    }

    pub(crate) fn visible(&self, role: Role, label: &str) -> Result<bool> {
        for item in flat(&self.bus)?
            .into_iter()
            .filter(|item| item.name == label)
        {
            let actual: u32 = item
                .proxy(&self.bus, "org.a11y.atspi.Accessible")?
                .call("GetRole", &())?;
            if actual == role as u32 {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub(crate) bus: String,
    pub(crate) path: OwnedObjectPath,
    pub(crate) name: String,
}

impl Item {
    fn proxy<'a>(&'a self, bus: &Connection, interface: &'a str) -> Result<Proxy<'a>> {
        Ok(Proxy::new(
            bus,
            self.bus.as_str(),
            self.path.as_str(),
            interface,
        )?)
    }

    pub(crate) fn activate(&self, bus: &Connection) -> Result<()> {
        let action = self.proxy(bus, "org.a11y.atspi.Action")?;
        let accepted: bool = action.call("DoAction", &(0i32,))?;
        if !accepted {
            return Err(format!("AT-SPI rejected activation of {:?}", self.name).into());
        }
        Ok(())
    }

    pub(crate) fn has_role(&self, bus: &Connection, role: Role) -> Result<bool> {
        let actual: u32 = self
            .proxy(bus, "org.a11y.atspi.Accessible")?
            .call("GetRole", &())?;
        Ok(actual == role as u32)
    }

    pub(crate) fn is_selected(&self, bus: &Connection) -> Result<bool> {
        is_selected(&self.proxy(bus, "org.a11y.atspi.Accessible")?)
    }

    pub(crate) fn is_focused(&self, bus: &Connection) -> Result<bool> {
        is_focused(&self.proxy(bus, "org.a11y.atspi.Accessible")?)
    }

    pub(crate) fn in_active_window(&self, bus: &Connection) -> Result<bool> {
        in_active_window(&self.proxy(bus, "org.a11y.atspi.Accessible")?)
    }

    pub(crate) fn screen_bounds(&self, bus: &Connection) -> Result<(i32, i32, i32, i32)> {
        let (bounds,): ((i32, i32, i32, i32),) = self
            .proxy(bus, "org.a11y.atspi.Component")?
            .call("GetExtents", &(0u32,))?;
        Ok(bounds)
    }

    pub(crate) fn text(&self, bus: &Connection) -> Result<String> {
        Ok(self
            .proxy(bus, "org.a11y.atspi.Text")?
            .call("GetText", &(0_i32, -1_i32))?)
    }

    pub(crate) fn set_text(&self, bus: &Connection, text: &str) -> Result<()> {
        let editable = self.proxy(bus, "org.a11y.atspi.EditableText")?;
        let accepted: bool = editable.call("SetTextContents", &(text,))?;
        if !accepted {
            return Err(format!("AT-SPI rejected text entry for {:?}", self.name).into());
        }
        Ok(())
    }

    pub(crate) fn grab_focus(&self, bus: &Connection) -> Result<()> {
        if !self
            .proxy(bus, "org.a11y.atspi.Component")?
            .call::<_, _, bool>("GrabFocus", &())?
        {
            return Err(format!("AT-SPI rejected focus for {:?}", self.name).into());
        }
        Ok(())
    }
}
pub(crate) fn flat(bus: &Connection) -> Result<Vec<Item>> {
    // A live Chat can replace nodes between GetChildren and the next lookup.
    // Restart the walk if a node disappeared so assertions see a complete tree.
    for _ in 0..3 {
        match walk(bus) {
            Err(error)
                if matches!(
                    error.downcast_ref::<zbus::Error>(),
                    Some(zbus::Error::MethodError(name, _, _))
                        if name.as_str() == "org.freedesktop.DBus.Error.UnknownObject"
                ) =>
            {
                sleep(Duration::from_millis(25))
            }
            result => return result,
        }
    }
    walk(bus)
}

fn walk(bus: &Connection) -> Result<Vec<Item>> {
    let mut rows = Vec::new();
    let mut todo = vec![(
        "org.a11y.atspi.Registry".to_owned(),
        OwnedObjectPath::try_from("/org/a11y/atspi/accessible/root")?,
    )];
    while let Some((name, path)) = todo.pop() {
        if rows.len() > 2000 {
            return Err("Unexpected number of nodes on private accessibility bus".into());
        }
        let p = Proxy::new(
            bus,
            name.as_str(),
            path.as_str(),
            "org.a11y.atspi.Accessible",
        )?;
        let children: Vec<(String, OwnedObjectPath)> = p.call("GetChildren", &())?;
        let value: zbus::zvariant::OwnedValue = bus
            .call_method(
                Some(name.as_str()),
                path.as_str(),
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &("org.a11y.atspi.Accessible", "Name"),
            )?
            .body()
            .deserialize()?;
        let title = String::try_from(value)?;
        rows.push(Item {
            bus: name.clone(),
            path: path.clone(),
            name: title,
        });
        todo.extend(children);
    }
    Ok(rows)
}

pub(crate) fn inside(item: &Proxy<'_>, ancestor: &str) -> Result<bool> {
    ancestor_matches(item, |parent| {
        Ok(parent.get_property::<String>("Name")? == ancestor)
    })
}

pub(crate) fn is_selected(item: &Proxy<'_>) -> Result<bool> {
    const SELECTED: u32 = 1 << 23;
    let state: Vec<u32> = item.call("GetState", &())?;
    Ok(state.first().is_some_and(|part| part & SELECTED != 0))
}

pub(crate) fn is_focused(item: &Proxy<'_>) -> Result<bool> {
    const FOCUSED: u32 = 1 << 12;
    let state: Vec<u32> = item.call("GetState", &())?;
    Ok(state.first().is_some_and(|part| part & FOCUSED != 0))
}

pub(crate) fn in_active_window(item: &Proxy<'_>) -> Result<bool> {
    const FRAME: u32 = 23;
    const ACTIVE: u32 = 1 << 1;
    ancestor_matches(item, |parent| {
        if parent.call::<_, _, u32>("GetRole", &())? != FRAME {
            return Ok(false);
        }
        let state: Vec<u32> = parent.call("GetState", &())?;
        Ok(state.first().is_some_and(|part| part & ACTIVE != 0))
    })
}

fn ancestor_matches(
    item: &Proxy<'_>,
    mut test: impl FnMut(&Proxy<'_>) -> Result<bool>,
) -> Result<bool> {
    let mut parent: (String, OwnedObjectPath) = item.get_property("Parent")?;
    while parent.1.as_str() != "/org/a11y/atspi/null" && !parent.0.is_empty() {
        let proxy = Proxy::new(
            item.connection(),
            parent.0.as_str(),
            parent.1.as_str(),
            "org.a11y.atspi.Accessible",
        )?;
        if test(&proxy)? {
            return Ok(true);
        }
        let next = proxy.get_property("Parent")?;
        drop(proxy);
        parent = next;
    }
    Ok(false)
}

pub(crate) fn wait_for(bus: &Connection, label: &str) -> Result<Item> {
    wait_for_matching(bus, &[label], |_| Ok(true))
}

pub(crate) fn activate_named(bus: &Connection, label: &str) -> Result<()> {
    activate_named_when(bus, &[label], |_| Ok(true))
}

fn activate_named_when(
    bus: &Connection,
    labels: &[&str],
    mut ready: impl FnMut(&Item) -> Result<bool>,
) -> Result<()> {
    let mut outcome = None;
    wait_for_matching(bus, labels, |item| {
        if !ready(item)? {
            return Ok(false);
        }
        let result = item.activate(bus);
        // The control can be replaced between reading the tree and calling
        // it. UnknownObject proves this action was never dispatched.
        if result.as_ref().is_err_and(|error| {
            matches!(error.downcast_ref::<zbus::Error>(),
                Some(zbus::Error::MethodError(name, _, _))
                    if name.as_str() == "org.freedesktop.DBus.Error.UnknownObject")
        }) {
            return Ok(false);
        }
        outcome = Some(result);
        Ok(true)
    })?;
    outcome
        .ok_or("Missing AT-SPI action result")?
        .map_err(|error| format!("AT-SPI could not activate {labels:?}: {error}").into())
}

fn wait_for_matching(
    bus: &Connection,
    labels: &[&str],
    mut matches: impl FnMut(&Item) -> Result<bool>,
) -> Result<Item> {
    let end = Instant::now() + Duration::from_secs(25);
    let mut last = vec![];
    while Instant::now() < end {
        match flat(bus) {
            Ok(tree) => {
                for item in tree
                    .iter()
                    .filter(|item| labels.contains(&item.name.as_str()))
                {
                    if matches(item).unwrap_or(false) {
                        return Ok(item.clone());
                    }
                }
                last = tree.into_iter().map(|i| i.name).collect();
            }
            Err(e) => last = vec![e.to_string()],
        }
        sleep(Duration::from_millis(80));
    }
    Err(format!("Missing {labels:?} in the real accessibility tree: {last:?}").into())
}
