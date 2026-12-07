//! The released application-appearance v2 format. External files can select
//! local choices only. The parser never loads CSS, resources or remote fonts.
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use std::io;
fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
macro_rules! choice {
    ($name:ident { $($variant:ident => $tag:literal),+ $(,)? }) => {
        #[derive(Clone,Copy,Debug,Eq,PartialEq,Hash,Serialize,Deserialize)]
        pub enum $name {$(#[serde(rename=$tag)] $variant),+}
        impl $name {pub fn tag(self)->&'static str{match self{$(Self::$variant=>$tag),+}}}
    }
}
choice!(Mode{System=>"system",Light=>"light",Dark=>"dark"});
choice!(Palette{Original=>"original",Paper=>"paper",Neutral=>"neutral",Slate=>"slate",Ink=>"ink"});
choice!(UiFont{Default=>"default",Stable=>"stable",Verdana=>"verdana",Aptos=>"aptos"});
choice!(TextSize{Compact=>"compact",Standard=>"standard",Comfortable=>"comfortable",Large=>"large"});
choice!(ReadingFont{App=>"app",Serif=>"serif",System=>"system"});
choice!(CodeFont{System=>"system",Menlo=>"menlo",Consolas=>"consolas"});
choice!(Density{Compact=>"compact",Standard=>"standard",Spacious=>"spacious"});
choice!(Measure{Focused=>"focused",Standard=>"standard",Wide=>"wide"});
choice!(Spacing{Tight=>"tight",Standard=>"standard",Relaxed=>"relaxed"});
choice!(Messages{Tinted=>"tinted",Quiet=>"quiet"});
choice!(Contrast{System=>"system",More=>"more"});
choice!(Motion{System=>"system",Reduce=>"reduce"});
choice!(Transparency{System=>"system",Opaque=>"opaque"});
choice!(ChatSteps{Every=>"every",Current=>"current"});
#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub enum Accent {
    System,
    Hex(u32),
}
impl Accent {
    pub fn parse(s: &str) -> io::Result<Self> {
        if s == "system" {
            return Ok(Self::System);
        }
        if s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(Self::Hex(
                u32::from_str_radix(&s[1..], 16).map_err(io::Error::other)?,
            ));
        }
        Err(invalid("Choose an accent in #RRGGBB format."))
    }
}
impl Serialize for Accent {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::System => s.serialize_str("system"),
            Self::Hex(hex) => s.serialize_str(&format!("#{hex:06x}")),
        }
    }
}
impl<'de> Deserialize<'de> for Accent {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::parse(&String::deserialize(d)?).map_err(D::Error::custom)
    }
}
fn version<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    match u8::deserialize(d)? {
        2 => Ok(2),
        _ => Err(D::Error::custom(
            "This appearance version needs another build.",
        )),
    }
}
fn reading_size<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let n = u8::deserialize(d)?;
    if (14..=22).contains(&n) {
        Ok(n)
    } else {
        Err(D::Error::custom(
            "Conversation text must be between 14 and 22 px.",
        ))
    }
}
#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Appearance {
    #[serde(deserialize_with = "version")]
    pub version: u8,
    pub mode: Mode,
    pub palette: Palette,
    pub accent: Accent,
    pub font: UiFont,
    #[serde(rename = "textSize")]
    pub text: TextSize,
    pub reading_font: ReadingFont,
    #[serde(deserialize_with = "reading_size")]
    pub reading_size: u8,
    pub code_font: CodeFont,
    pub density: Density,
    pub measure: Measure,
    pub spacing: Spacing,
    pub messages: Messages,
    pub contrast: Contrast,
    pub motion: Motion,
    pub transparency: Transparency,
    pub chat_steps: ChatSteps,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            version: 2,
            mode: Mode::Dark,
            palette: Palette::Original,
            accent: Accent::System,
            font: UiFont::Default,
            text: TextSize::Standard,
            reading_font: ReadingFont::App,
            reading_size: 15,
            code_font: CodeFont::System,
            density: Density::Standard,
            measure: Measure::Standard,
            spacing: Spacing::Standard,
            messages: Messages::Tinted,
            contrast: Contrast::System,
            motion: Motion::System,
            transparency: Transparency::System,
            chat_steps: ChatSteps::Every,
        }
    }
}
impl Appearance {
    pub fn choice(self, key: &str) -> String {
        match key {
            "mode" => self.mode.tag(),
            "palette" => self.palette.tag(),
            "font" => self.font.tag(),
            "textSize" => self.text.tag(),
            "readingFont" => self.reading_font.tag(),
            "codeFont" => self.code_font.tag(),
            "density" => self.density.tag(),
            "measure" => self.measure.tag(),
            "spacing" => self.spacing.tag(),
            "messages" => self.messages.tag(),
            "contrast" => self.contrast.tag(),
            "motion" => self.motion.tag(),
            "transparency" => self.transparency.tag(),
            "chatSteps" => self.chat_steps.tag(),
            "readingSize" => return self.reading_size.to_string(),
            _ => "",
        }
        .to_owned()
    }
    pub fn patch(self, key: &str, value: &str) -> io::Result<Self> {
        let mut data = serde_json::to_value(self)?;
        data[key] = if key == "readingSize" {
            serde_json::Value::from(value.parse::<u8>().map_err(io::Error::other)?)
        } else {
            value.into()
        };
        Ok(serde_json::from_value(data)?)
    }
    pub fn preset(self, base: Palette) -> Self {
        let (accent, reading_font, density) = match base {
            Palette::Original => (Accent::System, ReadingFont::App, Density::Standard),
            Palette::Paper => (Accent::Hex(0x397451), ReadingFont::Serif, Density::Standard),
            Palette::Neutral => (Accent::Hex(0x6662bb), ReadingFont::App, Density::Compact),
            Palette::Slate => (
                Accent::Hex(0x267994),
                ReadingFont::System,
                Density::Standard,
            ),
            Palette::Ink => (Accent::Hex(0x7772c3), ReadingFont::App, Density::Standard),
        };
        Self {
            palette: base,
            accent,
            reading_font,
            density,
            ..self
        }
    }
    pub fn apply_preset(self, p: Self) -> Self {
        Self {
            contrast: if self.contrast == Contrast::More {
                self.contrast
            } else {
                p.contrast
            },
            motion: if self.motion == Motion::Reduce {
                self.motion
            } else {
                p.motion
            },
            transparency: if self.transparency == Transparency::Opaque {
                self.transparency
            } else {
                p.transparency
            },
            ..p
        }
    }
}
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    kind: String,
    version: u8,
    pub name: String,
    pub preferences: Appearance,
}
impl Preset {
    pub fn new(name: &str, preferences: Appearance) -> io::Result<Self> {
        if name.trim().is_empty()
            || name.trim().encode_utf16().count() > 60
            || name.chars().any(|c| c < ' ')
        {
            return Err(invalid("Give the preset a name of 1–60 characters."));
        }
        Ok(Self {
            kind: "amplefile.appearance-preset".into(),
            version: 1,
            name: name.trim().into(),
            preferences,
        })
    }
    pub fn validate(self) -> io::Result<Self> {
        if self.kind != "amplefile.appearance-preset" || self.version != 1 {
            return Err(invalid(
                "Choose a supported AmpleFile appearance preset file.",
            ));
        }
        Self::new(&self.name, self.preferences)
    }
    pub fn import(data: &[u8]) -> io::Result<Self> {
        if data.len() > 16384 {
            return Err(invalid("Choose an appearance preset smaller than 16 KB."));
        }
        serde_json::from_slice::<Self>(data)?.validate()
    }
    pub fn export(&self) -> io::Result<Vec<u8>> {
        let mut data = serde_json::to_vec_pretty(self)?;
        data.push(b'\n');
        Ok(data)
    }
}
pub const PRESETS: [(Palette, &str); 5] = [
    (Palette::Original, "Original"),
    (Palette::Paper, "Paper"),
    (Palette::Neutral, "Neutral"),
    (Palette::Slate, "Slate"),
    (Palette::Ink, "Ink"),
];
pub struct Choice {
    pub section: &'static str,
    pub key: &'static str,
    pub label: &'static str,
    pub options: &'static [(&'static str, &'static str)],
}
macro_rules! setting{($cat:literal,$key:literal,$label:literal,[$($tag:literal=>$name:literal),+])=>{Choice{section:$cat,key:$key,label:$label,options:&[$(($tag,$name)),+]}}}
pub const CHOICES: &[Choice] = &[
    setting!("Color","mode","Color Mode",["system"=>"Device Setting","light"=>"Light","dark"=>"Dark"]),
    setting!("Color","palette","Palette",["original"=>"Original","paper"=>"Paper","neutral"=>"Neutral","slate"=>"Slate","ink"=>"Ink"]),
    setting!("Interface","font","Interface Font",["default"=>"Default","stable"=>"Segoe UI","verdana"=>"Verdana","aptos"=>"Aptos"]),
    setting!("Interface","textSize","Text Size",["compact"=>"Compact","standard"=>"Standard","comfortable"=>"Comfortable","large"=>"Large"]),
    setting!("Interface","density","List Density",["compact"=>"Compact","standard"=>"Standard","spacious"=>"Spacious"]),
    setting!("Conversations","readingFont","Reading Font",["app"=>"App Font","serif"=>"Serif","system"=>"System Font"]),
    setting!("Conversations","readingSize","Reading Size",["14"=>"14 px","15"=>"15 px","16"=>"16 px","17"=>"17 px","18"=>"18 px","19"=>"19 px","20"=>"20 px","21"=>"21 px","22"=>"22 px"]),
    setting!("Conversations","measure","Reading Width",["focused"=>"Focused","standard"=>"Standard","wide"=>"Wide"]),
    setting!("Conversations","spacing","Line Spacing",["tight"=>"Tight","standard"=>"Standard","relaxed"=>"Relaxed"]),
    setting!("Conversations","messages","Your Messages",["tinted"=>"Tinted","quiet"=>"Quiet"]),
    setting!("Conversations","chatSteps","Worker Steps",["every"=>"Show Every Step","current"=>"Show the Current Step Only"]),
    setting!("Conversations","codeFont","Code Font",["system"=>"System Monospace","menlo"=>"Menlo","consolas"=>"Consolas"]),
    setting!("Accessibility","contrast","Contrast",["system"=>"Device Setting","more"=>"Higher Contrast"]),
    setting!("Accessibility","motion","Motion",["system"=>"Device Setting","reduce"=>"Reduce Motion"]),
    setting!("Accessibility","transparency","Transparency",["system"=>"Device Setting","opaque"=>"Opaque Surfaces"]),
];
