use std::{
    thread::sleep,
    time::{Duration, Instant},
};
use zbus::{
    blocking::{Connection, Proxy},
    zvariant::OwnedObjectPath,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub(crate) bus: String,
    pub(crate) path: OwnedObjectPath,
    pub(crate) name: String,
}
pub(crate) fn flat(bus: &Connection) -> Result<Vec<Item>> {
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
pub(crate) fn wait_for(bus: &Connection, label: &str) -> Result<Item> {
    let end = Instant::now() + Duration::from_secs(25);
    let mut last = vec![];
    while Instant::now() < end {
        match flat(bus) {
            Ok(tree) => {
                if let Some(it) = tree.iter().find(|n| n.name == label) {
                    return Ok(it.clone());
                }
                last = tree.into_iter().map(|i| i.name).collect();
            }
            Err(e) => last = vec![e.to_string()],
        }
        sleep(Duration::from_millis(80));
    }
    Err(format!("Missing {label:?} in the real accessibility tree: {last:?}").into())
}
