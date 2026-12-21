use gpui_component::input::{
    Rope, RopeExt,
    graphemes::{boundary, committed_selection, floor, marked_selection, next, previous},
};
use unicode_segmentation::UnicodeSegmentation;

#[test]
fn marked_text_selection_is_relative_to_the_replacement() {
    assert_eq!(marked_selection("私😀名", 1..3), 3..7);
    assert_eq!(marked_selection("私😀名", 2..2), 3..3);
    assert_eq!(marked_selection("é😀", 3..3), 6..6);
    assert_eq!(marked_selection("", 42..usize::MAX), 0..0);
    assert_eq!(marked_selection("ab", 1..usize::MAX), 1..2);
}

#[test]
fn char_and_cluster_boundaries() {
    let strings = [
        "",
        "Hi",
        "aéæ",
        "e\u{301}",
        "👩‍🚀",
        "a👩🏾‍🍳b",
        "👩‍👩‍👧‍👦",
        "🇨🇦🇺🇸🇬🇧",
        "ab🇺🇸🇨a",
        "👨🏿‍🦯‍➡️",
        "1️⃣",
        "🏳️‍🌈",
        "🌎☀️🌔",
        "a\r\nb\r",
        "a\r",
        "\r\n",
        "\r",
        "\n",
        "ก้",
        "東京",
        "א\u{5b7}",
        "नमस्ते",
        "क्ष",
        "a\u{600}b",
        "각",
        "क्‍ष",
        "🤝🏿🥳",
        " 🐝 \u{301}",
        "هل مرحبا",
        "❤️‍🔥",
    ];
    for name in strings {
        let r = Rope::from(name);
        assert!(boundary(&r, 0));
        assert_eq!(previous(&r, 0), 0);
        assert_eq!(next(&r, r.len()), r.len());
        assert!(!boundary(&r, usize::MAX));
        for (i, cluster) in name.grapheme_indices(true) {
            let end = i + cluster.len();
            assert_eq!(next(&r, i), end, "next {name} {i}");
            assert_eq!(previous(&r, end), i, "prev {name} {end}");
            if cluster.len() > 1 {
                assert_eq!(previous(&r, i + 1), i);
                assert_eq!(next(&r, end - 1), end);
            }
            assert!(boundary(&r, i));
            for n in i + 1..end {
                assert!(!boundary(&r, n), "boundary {name} {n}")
            }
        }
    }
}

#[test]
fn crosses_chunks_in_a_long_draft() {
    let phrases = [
        "🇨🇦🇺🇸🇬🇧",
        "👩‍👩‍👧‍👦",
        "👨🏿‍🦯‍➡️",
        "क्‍ष",
        "🇨🇦🇺🇸🇬",
        "e\u{301}",
        "각",
        "👩🏾‍🍳",
        "x\r\ny",
        "क्ष",
        "🐝 🏳️‍🌈",
    ];
    let mut crossings = 0;
    for label in phrases {
        let s = format!("{}\n{}{}", " ".repeat(63), label.repeat(800), "end");
        let rope = Rope::from(s.as_str());
        let boundaries = rope.chunks().count();
        assert!(boundaries >= 2);
        for (start, cluster) in s.grapheme_indices(true) {
            let end = start + cluster.len();
            if rope.chunk(start).1 != rope.chunk(end).1 {
                crossings += 1;
            }
            assert_eq!(
                next(&rope, start),
                end,
                "next {label} {start} {}",
                rope.chunk(start).1
            );
            assert_eq!(
                previous(&rope, end),
                start,
                "prev {label} {end} {}",
                rope.chunk(end).1
            );
            assert!(boundary(&rope, start), "boundary {label} {start}");
            for (j, _) in cluster.char_indices().skip(1) {
                assert!(!boundary(&rope, start + j), "inside {label} {start} {j}")
            }
        }
    }
    assert!(crossings > 15);
}

#[test]
fn one_combining_sequence_can_span_several_chunks() {
    let s = format!("x{}y", "\u{301}".repeat(5300));
    let r = Rope::from(s.as_str());
    assert_eq!(next(&r, 0), r.len() - 1);
    assert_eq!(previous(&r, r.len() - 1), 0);
    assert!(!boundary(&r, 1025));
}
#[test]
fn edit_can_join_previously_separate_clusters() {
    let mut text = Rope::from("👩🚀!");
    text.replace(4..4, "\u{200d}");
    let cursor = committed_selection(&text, 7..7);
    assert_eq!(cursor, 11..11);
    assert_eq!(previous(&text, cursor.end), 0);

    // Undo still replaces exactly the inserted joiner.
    text.replace(4..7, "");
    assert_eq!(committed_selection(&text, 4..4), 4..4);
    assert_eq!(text.to_string(), "👩🚀!");

    let mut text = Rope::from("e\n\u{301}!");
    text.replace(1..2, "");
    assert_eq!(committed_selection(&text, 1..1), 3..3);
}

#[test]
fn marked_subranges_stay_exact_until_unmark() {
    let text = Rope::from("A🦊e\u{301}!");
    let marked = "🦊e\u{301}";
    let caret = marked_selection(marked, 3..3);
    assert_eq!(caret, 5..5);
    assert_eq!(
        committed_selection(&text, 1 + caret.start..1 + caret.end),
        8..8
    );
    let accent = marked_selection(marked, 3..4);
    assert_eq!(accent, 5..7);
    assert_eq!(
        committed_selection(&text, 1 + accent.start..1 + accent.end),
        5..8
    );
    assert_eq!(committed_selection(&text, 1..5), 1..5);
}

#[test]
fn hit_testing_and_preferred_columns_never_split_clusters() {
    let text = Rope::from("x\n🦊e\u{301}\r\n");
    for (index, expected) in [0, 1, 2, 2, 2, 2, 6, 6, 6, 9, 9, 11]
        .into_iter()
        .enumerate()
    {
        assert_eq!(floor(&text, index), expected, "byte {index}");
    }
    assert_eq!(floor(&text, usize::MAX), 11);
    assert_eq!(floor(&Rope::from(""), 1), 0);
    assert_eq!(previous(&text, 11), 9);
    assert_eq!(next(&text, 9), 11);
}
