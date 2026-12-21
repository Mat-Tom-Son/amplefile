//! Match an editable text run to the selection the input actually owns.
//! AccessKit indexes selectable units. GPUI's InputState indexes UTF-8 bytes.
use super::*;
use accesskit::{TextPosition, TextSelection};
use unicode_segmentation::UnicodeSegmentation;

pub(super) struct Run {
    pub id: NodeId,
    pub text: Node,
    pub select: Option<Callback>,
}

fn lengths(value: &str) -> Vec<u8> {
    let mut units = Vec::with_capacity(value.len());
    for cluster in value.graphemes(true) {
        if let Ok(bytes) = u8::try_from(cluster.len()) {
            units.push(bytes);
        } else {
            // AccessKit stores one byte for each length. Keep the entire
            // string addressable. InputState still validates both endpoints.
            units.extend(cluster.chars().map(|c| c.len_utf8() as u8));
        }
    }
    units
}

fn selection(run: NodeId, units: &[u8], (anchor, focus): (usize, usize)) -> Option<TextSelection> {
    let position = |offset| {
        let mut bytes = 0;
        let mut character_index = 0;
        while bytes < offset {
            bytes += usize::from(*units.get(character_index)?);
            character_index += 1;
        }
        (bytes == offset).then_some(TextPosition {
            node: run,
            character_index,
        })
    };
    Some(TextSelection {
        anchor: position(anchor)?,
        focus: position(focus)?,
    })
}

fn offsets(run: NodeId, units: &[u8], selection: &TextSelection) -> Option<(usize, usize)> {
    let byte = |p: &TextPosition| {
        if p.node != run {
            return None;
        }
        Some(
            units
                .get(..p.character_index)?
                .iter()
                .map(|&v| usize::from(v))
                .sum(),
        )
    };
    Some((byte(&selection.anchor)?, byte(&selection.focus)?))
}

pub(super) fn describe(
    key: NodeId,
    node: &mut Node,
    input: Option<&gpui::WeakEntity<InputState>>,
    cx: &App,
) -> Option<Run> {
    if !matches!(
        node.role(),
        Role::TextInput
            | Role::SearchInput
            | Role::MultilineTextInput
            | Role::EditableComboBox
            | Role::SpinButton
    ) {
        return None;
    }
    let value = node.value()?;
    let id = accessibility::id(("component-input-text", key));
    let units = lengths(value);
    let mut text = Node::new(Role::TextRun);
    text.set_value(value.to_owned());
    text.set_character_lengths(units);
    let mut run = Run {
        id,
        text,
        select: None,
    };
    let Some(field) = input.and_then(gpui::WeakEntity::upgrade) else {
        return Some(run);
    };
    let state = field.read(cx);
    if state.text() != value {
        return Some(run);
    }
    let units = run.text.character_lengths();
    if let Some(range) = selection(id, units, state.selection_offsets()) {
        node.set_text_selection(range);
    }
    if !node.is_disabled() {
        node.add_action(Action::SetTextSelection);
        let field = field.downgrade();
        let snapshot = state.text().clone();
        run.select = Some(Rc::new(move |req, _, cx| {
            let Some(ActionData::SetTextSelection(selection)) = &req.data else {
                return;
            };
            let Some(field) = field.upgrade() else { return };
            // An action can arrive after the value or the field has changed.
            if field.read(cx).text() != &snapshot {
                return;
            }
            let units = lengths(&snapshot.to_string());
            if let Some((anchor, focus)) = offsets(id, &units, selection) {
                field.update(cx, |state, cx| {
                    state.set_selection_offsets(anchor, focus, cx);
                });
            }
        }));
    }
    Some(run)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_and_backward_selection_use_complete_graphemes() {
        let id = NodeId(3);
        let s = "A👩🏽‍🚀e\u{301}\r\n界";
        let units = lengths(s);
        assert_eq!(units, [1, 15, 3, 2, 3]);
        for range in [(0, 0), (1, 16), (19, 1), (21, 24), (24, 24)] {
            let selection = selection(id, &units, range).unwrap();
            assert_eq!(offsets(id, &units, &selection), Some(range));
        }
        assert_eq!(
            selection(id, &units, (19, 1))
                .unwrap()
                .anchor
                .character_index,
            3
        );
        assert!(selection(id, &units, (5, 5)).is_none());
        assert!(selection(id, &units, (0, 25)).is_none());
        let mut empty = selection(id, &[], (0, 0)).unwrap();
        assert_eq!(offsets(id, &[], &empty), Some((0, 0)));
        empty.focus.character_index = 1;
        assert!(offsets(id, &[], &empty).is_none());
        empty.focus.node = NodeId(4);
        assert!(offsets(id, &units, &empty).is_none());
    }

    #[test]
    fn long_combining_sequences_preserve_every_byte() {
        let value = format!("e{}👩‍🚀", "\u{301}".repeat(200));
        let units = lengths(&value);
        assert_eq!(
            units.iter().map(|&n| usize::from(n)).sum::<usize>(),
            value.len()
        );
        assert_eq!(units.last(), Some(&11));
        assert!(!units.contains(&0));
        assert!(selection(NodeId(2), &units, (value.len(), 0)).is_some());
    }
}
