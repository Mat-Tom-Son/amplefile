//! The Linux desktop owns the placement and order of window controls.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowButton {
    Minimize,
    Maximize,
    Close,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WindowButtons {
    pub left: [Option<WindowButton>; 3],
    pub right: [Option<WindowButton>; 3],
}

impl WindowButtons {
    fn from_sides(
        left: impl Iterator<Item = WindowButton>,
        right: impl Iterator<Item = WindowButton>,
    ) -> Self {
        let mut seen = [false; 3];
        let mut seen_once =
            |button: &WindowButton| !std::mem::replace(&mut seen[*button as usize], true);
        let mut left = left.filter(&mut seen_once);
        let left = std::array::from_fn(|_| left.next());
        let mut right = right.filter(&mut seen_once);
        let right = std::array::from_fn(|_| right.next());
        Self { left, right }
    }

    pub fn gnome(value: &str) -> Option<Self> {
        if value.len() > 512 {
            return None;
        }
        let names = |name: &str| match name.trim() {
            "minimize" => Some(WindowButton::Minimize),
            "maximize" => Some(WindowButton::Maximize),
            "close" => Some(WindowButton::Close),
            _ => None,
        };
        let (left, right) = value.split_once(':')?;
        Some(Self::from_sides(
            left.split(',').filter_map(names),
            right.split(',').filter_map(names),
        ))
    }

    pub fn kde(config: &str) -> Self {
        let mut left = "MS";
        let mut right = "HIAX";
        let mut in_group = false;
        for line in config.lines().map(str::trim) {
            if line.starts_with('[') {
                in_group = line == "[org.kde.kdecoration2]";
            } else if in_group && let Some((key, value)) = line.split_once('=') {
                match key.split('[').next().map(str::trim) {
                    Some("ButtonsOnLeft") => left = value.trim(),
                    Some("ButtonsOnRight") => right = value.trim(),
                    _ => (),
                }
            }
        }
        let names = |name| match name {
            'I' => Some(WindowButton::Minimize),
            'A' => Some(WindowButton::Maximize),
            'X' => Some(WindowButton::Close),
            _ => None,
        };
        Self::from_sides(
            left.chars().filter_map(names),
            right.chars().filter_map(names),
        )
    }

    pub fn standard() -> Self {
        Self {
            left: [None; 3],
            right: [
                Some(WindowButton::Minimize),
                Some(WindowButton::Maximize),
                Some(WindowButton::Close),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{WindowButton::*, *};

    #[test]
    fn desktop_order_preserves_side_and_first_occurrence_and_allows_hidden_buttons() {
        for (value, left, right) in [
            (
                "close,minimize:maximize,close",
                [Some(Close), Some(Minimize), None],
                [Some(Maximize), None, None],
            ),
            ("appmenu:close", [None; 3], [Some(Close), None, None]),
            (":", [None; 3], [None; 3]),
        ] {
            assert_eq!(
                WindowButtons::gnome(value),
                Some(WindowButtons { left, right })
            );
        }
        assert!(WindowButtons::gnome("close").is_none());
        assert_eq!(
            WindowButtons::kde("[org.kde.kdecoration2]\nButtonsOnLeft=X\nButtonsOnRight=AI"),
            WindowButtons {
                left: [Some(Close), None, None],
                right: [Some(Maximize), Some(Minimize), None],
            }
        );
    }
}
