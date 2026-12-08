//! The released catalog shared by the appearance importer and desktop picker.
use serde::Deserialize;
use std::{collections::HashMap, sync::OnceLock};

#[derive(Deserialize)]
pub struct Icon {
    pub name: String,
    pub label: String,
    pub aliases: Vec<String>,
    pub keywords: Vec<String>,
    pub regular: Vec<String>,
    pub filled: Vec<String>,
}

#[derive(Deserialize)]
pub struct Group {
    pub id: String,
    pub label: String,
    pub names: Vec<String>,
}

#[derive(Default, Deserialize)]
struct Catalog {
    groups: Vec<Group>,
    icons: Vec<Icon>,
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../assets/connected-folder-icons.json")).unwrap_or_else(
            |error| {
                eprintln!("Could not load Connected Folder icons: {error}");
                Catalog::default()
            },
        )
    })
}

pub fn groups() -> &'static [Group] {
    &catalog().groups
}

fn names() -> &'static HashMap<&'static str, &'static Icon> {
    static NAMES: OnceLock<HashMap<&'static str, &'static Icon>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names = HashMap::new();
        for icon in &catalog().icons {
            names.insert(icon.name.as_str(), icon);
            for alias in &icon.aliases {
                names.insert(alias.as_str(), icon);
            }
        }
        names
    })
}

pub fn resolve(name: &str) -> Option<&'static str> {
    names()
        .get(name.trim().to_ascii_lowercase().as_str())
        .map(|icon| icon.name.as_str())
}

pub fn icon_by_name(name: &str) -> Option<&'static Icon> {
    catalog().icons.iter().find(|icon| icon.name == name)
}

pub fn icons() -> &'static [Icon] {
    &catalog().icons
}
