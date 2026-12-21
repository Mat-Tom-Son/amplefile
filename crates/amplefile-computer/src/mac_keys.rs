//! Pure validation shared by the Engine and its signed Mac helper.
use core_graphics::event::{CGEventFlags as Flags, KeyCode as Key};
use serde_json::Value;
use std::io;

pub fn modifier(name: &str) -> Option<(u16, Flags)> {
    Some(match name.to_ascii_lowercase().as_str() {
        "cmd" | "command" | "meta" | "⌘" => (Key::COMMAND, Flags::CGEventFlagCommand),
        "shift" | "⇧" => (Key::SHIFT, Flags::CGEventFlagShift),
        "ctrl" | "control" | "⌃" => (Key::CONTROL, Flags::CGEventFlagControl),
        "option" | "alt" | "opt" | "⌥" => (Key::OPTION, Flags::CGEventFlagAlternate),
        "fn" => (Key::FUNCTION, Flags::CGEventFlagSecondaryFn),
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug)]
pub enum NamedKey {
    Code(u16),
    Character(char),
}

fn named(key: &str) -> io::Result<NamedKey> {
    let code = match key.to_ascii_lowercase().as_str() {
        "return" | "enter" | "↩" => Key::RETURN,
        "esc" | "escape" => Key::ESCAPE,
        "delete" | "backspace" => Key::DELETE,
        "forwarddelete" | "forward_delete" | "del" => Key::FORWARD_DELETE,
        "tab" => Key::TAB,
        "space" | " " => Key::SPACE,
        "left" | "arrowleft" | "←" => Key::LEFT_ARROW,
        "right" | "arrowright" | "→" => Key::RIGHT_ARROW,
        "up" | "arrowup" | "↑" => Key::UP_ARROW,
        "down" | "arrowdown" | "↓" => Key::DOWN_ARROW,
        "pageup" | "page_up" => Key::PAGE_UP,
        "pagedown" | "page_down" => Key::PAGE_DOWN,
        "home" => Key::HOME,
        "end" => Key::END,
        k if k.chars().count() == 1 && !k.chars().any(char::is_control) => {
            return Ok(NamedKey::Character(k.chars().next().unwrap()))
        }
        k => {
            let f = [
                Key::F1,
                Key::F2,
                Key::F3,
                Key::F4,
                Key::F5,
                Key::F6,
                Key::F7,
                Key::F8,
                Key::F9,
                Key::F10,
                Key::F11,
                Key::F12,
                Key::F13,
                Key::F14,
                Key::F15,
                Key::F16,
                Key::F17,
                Key::F18,
                Key::F19,
                Key::F20,
            ];
            *k.strip_prefix('f')
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(|n| n.checked_sub(1))
                .and_then(|i| f.get(i))
                .ok_or_else(|| io::Error::other("Unknown key. Use typeText for literal text."))?
        }
    };
    Ok(NamedKey::Code(code))
}

pub fn chord(keys: &Value) -> io::Result<(Vec<(u16, Flags)>, NamedKey)> {
    let (key, modifiers) = keys
        .as_array()
        .and_then(|a| a.split_last())
        .ok_or_else(|| io::Error::other("Specify a key or a chord with the main key last."))?;
    let mut held = vec![];
    for m in modifiers {
        let item = m.as_str().and_then(modifier).ok_or_else(|| {
            io::Error::other(
                "Only modifiers may precede the key. Send separate actions for a sequence.",
            )
        })?;
        if held.contains(&item) {
            return Err(io::Error::other("Duplicate chord modifier."));
        }
        held.push(item);
    }
    Ok((
        held,
        named(
            key.as_str()
                .ok_or_else(|| io::Error::other("Invalid key."))?,
        )?,
    ))
}

pub fn pointer_flags(modifiers: &Value) -> io::Result<Flags> {
    let mut flags = Flags::empty();
    if !modifiers.is_null() {
        for entry in modifiers
            .as_array()
            .ok_or_else(|| io::Error::other("Expected an array of modifiers."))?
        {
            flags |= entry
                .as_str()
                .and_then(modifier)
                .ok_or_else(|| io::Error::other("Unknown pointer modifier."))?
                .1;
        }
    }
    Ok(flags)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn chord_is_one_key_with_distinct_modifiers() {
        let (mods, k) = chord(&json!(["⌘", "shift", "X"])).unwrap();
        assert_eq!(mods.len(), 2);
        assert!(matches!(k, NamedKey::Character('x')));
        assert!(chord(&json!(["ctrl", "a", "b"])).is_err());
        assert!(chord(&json!(["cmd", "command", "x"])).is_err());
        assert!(chord(&json!(["shift"])).is_err());
        assert!(chord(&json!(["option", "ArrowLeft"])).is_ok());
        assert!(pointer_flags(&json!(["oops"])).is_err());
    }
}
