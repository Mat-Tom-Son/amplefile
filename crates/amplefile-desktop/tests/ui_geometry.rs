use amplefile_desktop::ui::tokens::*;
use gpui::Pixels;
use serde::Deserialize;
use std::collections::BTreeMap;

#[test]
fn info_uses_the_actual_suggestions_and_gives_the_controls_room() {
    use amplefile_desktop::ui::{Chip, FolderHeader};
    use gpui::{Styled, px};
    let mut stack = Chip::stack();
    assert!(stack.style().min_size.height.is_none());
    assert!(stack.style().size.height.is_none());

    let full = FolderHeader::FULL;
    let page = px(450.5) + INFO_THUMBNAIL_FRAME;
    assert_eq!(full.fit(px(0.), page, true), full);
    assert_eq!(full.fit(px(650.), page, true), full);
    assert_eq!(full.fit(px(550.), page, true).thumbnail, Some(px(99.)));
    assert_eq!(
        full.fit(px(490.), page, true).thumbnail,
        Some(INFO_FOLDER_MIN_FRAME)
    );
    assert_eq!(full.fit(px(470.), page, true).thumbnail, Some(px(35.)));
    assert!(full.fit(px(420.), page, true).thumbnail.is_none());
}

#[test]
fn short_automation_lists_preserve_three_rows_with_two_wrapped_labels() {
    use amplefile_desktop::ui::{FolderHeader, tokens::*};
    use gpui::px;
    let metrics = Metrics {
        text_scale: TextScale::Large,
        density: Density::Spacious,
    };
    let room = px(194.);
    let (single, pad) = FolderHeader::automation_row(room, metrics, 4);
    let two_lines = (metrics.line(Text::Body).ceil() + pad) * 2.;
    assert!(single >= metrics.standard_button());
    assert!(
        metrics.automation_heading() + SPACE_4 + BORDER + single + two_lines * 2. + SPACE_12 * 2.
            <= room
    );
    for (height, count) in [(room, 2), (px(600.), 4)] {
        assert_eq!(
            FolderHeader::automation_row(height, metrics, count),
            (metrics.info_row().ceil(), SPACE_6)
        );
    }
}

#[test]
fn info_keeps_the_automation_heading_above_the_message_box_with_two_tile_rows() {
    use amplefile_desktop::ui::FolderHeader;
    use gpui::px;
    let metrics = Metrics {
        text_scale: TextScale::Large,
        density: Density::Spacious,
    };
    let height = FolderHeader::tile_height(px(194.), metrics, true);
    assert!(height >= metrics.standard_button());
    assert!(height * 2. + px(119.5) <= px(194.));
    assert_eq!(
        FolderHeader::tile_height(px(311.), metrics, true),
        metrics.tile()
    );
    assert_eq!(
        FolderHeader::tile_height(px(194.), metrics, false),
        metrics.tile()
    );
}

#[test]
fn folder_header_stays_stable_across_every_size_and_reclaims_space() {
    use amplefile_desktop::ui::FolderHeader;
    use gpui::px;
    for section in [true, false] {
        let page = |layout: FolderHeader| {
            px(403.5)
                + layout.thumbnail.map_or(px(0.), |height| height + SPACE_8)
                + layout.summary_gap
                + if section { layout.section_gap } else { px(0.) }
        };
        let mut layout = FolderHeader::FULL;
        for height in (350..650).rev().chain(350..650) {
            let viewport = px(height as f32);
            let next = layout.fit(viewport, page(layout), section);
            assert_eq!(next, next.fit(viewport, page(next), section));
            assert_eq!(
                next,
                FolderHeader::FULL.fit(viewport, page(FolderHeader::FULL), section)
            );
            if next.thumbnail.is_some() {
                assert!(page(next) <= viewport);
            }
            layout = next;
        }
        assert_eq!(layout, FolderHeader::FULL);
    }
}

#[derive(Deserialize)]
struct Fixture {
    release: String,
    runs: Vec<Run>,
}

#[derive(Deserialize)]
struct Run {
    theme: String,
    scale: f32,
    states: BTreeMap<String, BTreeMap<String, Vec<Element>>>,
}

#[derive(Deserialize)]
struct Element {
    label: String,
    classes: String,
    rect: [f32; 4],
    style: BTreeMap<String, String>,
}

impl Run {
    fn element(&self, state: &str, selector: &str, label: &str) -> &Element {
        let matches = &self.states[state][selector];
        if label.is_empty() {
            &matches[0]
        } else {
            matches
                .iter()
                .find(|element| element.label == label)
                .unwrap_or_else(|| panic!("{state} {selector}: expected {label:?}"))
        }
    }

    fn height(&self, state: &str, selector: &str, label: &str, token: Pixels) {
        let element = self.element(state, selector, label);
        same(
            token,
            element.rect[3],
            &format!("{} {} {selector} {label}", self.theme, self.scale),
        );
    }

    fn style(&self, state: &str, selector: &str, label: &str, property: &str, token: Pixels) {
        let element = self.element(state, selector, label);
        let expected = element.style[property]
            .strip_suffix("px")
            .unwrap()
            .parse()
            .unwrap();
        same(
            token,
            expected,
            &format!("{} {} {selector} {property}", self.theme, self.scale),
        );
    }

    fn width(&self, state: &str, selector: &str, label: &str, token: Pixels) {
        same(
            token,
            self.element(state, selector, label).rect[2],
            selector,
        );
    }
}

fn same(token: Pixels, observed: f32, component: &str) {
    let token: f32 = token.into();
    // Chromium represents layout lengths in increments of 1/64 CSS pixel.
    assert!(
        (token - observed).abs() < 0.025,
        "{component}: token {token}, observed {observed}"
    );
}

#[test]
fn file_window_geometry_matches_the_running_0_4_1_release() {
    let fixture: Fixture = serde_json::from_str(include_str!(
        "../../../benchmarks/native/product-parity/design-system/linux-0.4.1-geometry.json"
    ))
    .unwrap();
    assert_eq!(fixture.release, "linux-0.4.1");
    assert_eq!(fixture.runs.len(), 4);
    for theme in ["light", "dark"] {
        for scale in [1., 1.2] {
            assert_eq!(
                fixture
                    .runs
                    .iter()
                    .filter(|run| run.theme == theme && run.scale == scale)
                    .count(),
                1
            );
        }
    }
    // The release shrinks individual tabs to fit crowded strips.
    let widest_tab = fixture
        .runs
        .iter()
        .flat_map(|run| &run.states["folderTabs"][".fm-tab"])
        .map(|tab| tab.rect[2])
        .fold(0., f32::max);
    same(TAB_WIDTH, widest_tab, ".fm-tab maximum width");

    for run in fixture.runs {
        let text_scale = if run.scale == 1. {
            TextScale::Standard
        } else {
            TextScale::Large
        };
        let m = Metrics {
            text_scale,
            density: Density::Standard,
        };
        run.height("fileList", ".fm-list-head", "", FILE_HEADER_HEIGHT);
        run.height("fileList", ".fm-row.is-selected", "", m.list_row());
        run.height("fileList", ".fm-pathbar", "", PATH_BAR_HEIGHT);
        run.width("fileList", ".fm-goto-button", "", PATH_GO_TO_SIZE);
        run.style(
            "fileList",
            ".fm-crumb",
            "",
            "fontSize",
            m.font(Text::Caption),
        );
        let grid_width = Pixels::from(run.element("fileIcons", ".fm-grid", "").rect[2]);
        let columns = amplefile_desktop::ui::FileTile::columns(grid_width);
        run.width(
            "fileIcons",
            ".fm-tile",
            "",
            amplefile_desktop::ui::FileTile::stride(grid_width, columns) - SPACE_6,
        );
        run.height("fileIcons", ".fm-tile", "", FILE_TILE_HEIGHT);
        run.width("fileIcons", ".fm-tile-icon", "", FILE_TILE_ART_WIDTH);
        run.height("fileIcons", ".fm-tile-icon", "", FILE_TILE_ART_HEIGHT);
        run.style(
            "fileIcons",
            ".fm-tile-name",
            "",
            "fontSize",
            m.font(Text::Compact),
        );
        run.style("fileIcons", ".fm-tile-name", "", "lineHeight", SPACE_16);
        run.height("search", ".fm-scope", "", SEARCH_SCOPE_HEIGHT);
        run.height("search", ".fm-pill", "", SEARCH_PILL_HEIGHT);
        run.width("search", ".fm-col", "Connected Folder", RESULT_WHERE_COLUMN);
        run.height("trash", ".fm-row", "", m.list_row());
        run.height("recents", ".fm-row", "", m.list_row());
        run.height("folderTabs", ".fm-tab-bar", "", TAB_BAR_HEIGHT);
        run.height("folderTabs", ".fm-tab", "", TAB_HEIGHT);
        for tab in &run.states["folderTabs"][".fm-tab"] {
            let minimum = if tab.classes.split_whitespace().any(|class| class == "is-on") {
                TAB_ACTIVE_MIN
            } else {
                TAB_INACTIVE_MIN
            };
            assert!(tab.rect[2] >= f32::from(minimum) - 0.025);
        }
        run.height("preview", ".fm-preview", "", PREVIEW_HEIGHT);
        run.width("preview", ".fm-preview", "", PREVIEW_WIDTH);
        run.height("preview", ".fm-preview-bar", "", PREVIEW_HEADER_HEIGHT);
        assert_eq!(m.text_scale.factor(), run.scale);
        for (selector, size) in [
            (".fm-sidebar-heading", Text::Caption),
            (".fm-sidebar-item", Text::Body),
            (".fm-info-tile", Text::Emphasis),
        ] {
            run.style("info", selector, "", "fontSize", m.font(size));
            run.style("info", selector, "", "lineHeight", m.line(size));
        }
        run.style(
            "settings",
            ".settings-page-title",
            "",
            "fontSize",
            m.font(Text::Title),
        );
        run.style(
            "settings",
            ".settings-page-title",
            "",
            "lineHeight",
            m.line(Text::Title),
        );
        run.style(
            "dialog",
            ".fm-goto-field input",
            "",
            "fontSize",
            m.font(Text::Heading),
        );
        run.style(
            "providers",
            ".ui-control",
            "Update",
            "lineHeight",
            m.line(Text::Settings),
        );
        run.style(
            "connect",
            ".settings-field",
            "",
            "fontSize",
            m.font(Text::Compact),
        );
        for (selector, label, height) in [
            (".fm-sidebar-heading", "Connected Folders", m.heading()),
            (".fm-sidebar-heading", "Chats", m.heading()),
            (".fm-heading-add", "Add a Connected Folder", HEADING_ACTION),
            (".fm-heading-add", "New Chat", CHAT_HEADING_ACTION),
            (".fm-sidebar-item", "Recents", m.nav_row()),
            (".fm-chat-row", "", m.chat_row()),
            (".fm-update-button", "Update Codex", m.nav_row()),
            (".fm-row", "", m.list_row()),
            (".fm-info-tile", "Customize", m.tile()),
            (".fm-sw", "", SWITCH_HEIGHT),
            (".fm-suggest", "", m.chip()),
            (".fm-suggests", "", m.suggestion_stack()),
            (".fm-field", "", m.message_field()),
            (".fm-field input", "", m.message_entry()),
            (".fm-send", "Send", SEND_SIZE),
            (".fm-toolbar", "", TOOLBAR_HEIGHT),
            (".fm-tool", "Back", TOOL_HEIGHT),
            (".fm-capsule", "", TOOL_GROUP_HEIGHT),
        ] {
            run.height("info", selector, label, height);
        }
        run.height("preview", ".fm-btn.is-small", "Open", m.compact_button());
        run.height("menu", ".fm-menu-i", "", m.menu_row());
        run.height("providers", ".ui-control", "Update", m.settings_button());
        run.height(
            "settings",
            ".appearance-settings-save input",
            "",
            m.settings_field(),
        );
        run.height("trash", ".fm-btn.is-danger", "", m.standard_button());
        run.height("connect", ".ui-control", "Cancel", m.standard_button());
        run.height("connect", ".settings-field input", "", m.dialog_field());
        run.style("item", ".fm-crow", "", "minHeight", m.info_row());
        run.style("item", ".fm-crow", "", "marginBottom", -HAIRLINE);
        run.width("info", ".fm-tool", "Back", TOOL_WIDTH);
        run.width("info", ".fm-search", "", SEARCH_TOOL_WIDTH);
        run.width("info", ".fm-update-mark", "", ICON_GUTTER);
        run.width("info", ".fm-update-dot", "", UPDATE_DOT);
        run.width("info", ".fm-sidebar-caret", "", NAV_CARET_WIDTH);
        run.width("info", ".fm-tool svg", "", ICON);
        run.width("info", ".fm-heading-add svg", "", SMALL_ICON);
        run.width("info", ".fm-sw", "", SWITCH_WIDTH);
        run.width("info", ".fm-sw-knob", "", SWITCH_KNOB);
        run.width("connect", ".text-input-modal", "", DIALOG_WIDTH);
        run.width("connect", ".ui-control", "Cancel", DIALOG_BUTTON_WIDTH);
        for (depth, label) in [(0, "Japan tripWorking"), (1, "Bathroom remodel")] {
            run.style(
                "nested",
                ".fm-sidebar-node .fm-sidebar-item",
                label,
                "paddingLeft",
                m.nav_gutter(depth),
            );
        }
        let selected = run.element(
            "nested",
            ".fm-sidebar-node .fm-sidebar-item",
            "Bathroom remodel",
        );
        assert!(selected.classes.contains("is-current"));
        for (selector, property, token) in [
            (".fm-sidebar-heading", "paddingTop", SPACE_6),
            (".fm-sidebar-heading", "paddingLeft", SPACE_8),
            (".fm-sidebar-heading", "paddingRight", SPACE_2),
            (".fm-heading-add", "borderTopLeftRadius", RADIUS_SMALL),
            (".fm-sidebar-item", "borderTopLeftRadius", RADIUS_CONTROL),
            (".fm-row", "borderTopLeftRadius", RADIUS_COMPACT),
            (".fm-toolbar", "gap", SPACE_10),
            (".fm-toolbar", "paddingLeft", SPACE_12),
            (".fm-toolbar", "paddingRight", SPACE_14),
            (".fm-capsule", "gap", SPACE_2),
            (".fm-capsule", "paddingLeft", SPACE_3),
            (".fm-capsule", "borderTopLeftRadius", RADIUS_CAPSULE),
            (".fm-chat-lines", "gap", SPACE_1),
            (".fm-info-tiles", "gap", SPACE_8),
            (".fm-info-tiles", "marginTop", SPACE_16),
            (".fm-info-tile", "gap", SPACE_4),
            (".fm-info-tile", "borderTopWidth", BORDER),
            (".fm-info-tile", "borderTopLeftRadius", RADIUS_CARD),
            (".fm-update-button", "paddingLeft", SPACE_7),
            (".fm-suggest", "gap", SPACE_7),
            (".fm-suggest", "paddingLeft", SPACE_12),
            (".fm-suggests", "marginBottom", SPACE_10),
            (".fm-comp", "paddingLeft", SPACE_12),
            (".fm-comp", "paddingBottom", SPACE_6),
            (".composer-panel-meta", "marginLeft", SPACE_8),
            (".composer-panel-meta", "marginRight", SPACE_9),
            (".fm-field", "borderTopWidth", BORDER),
            (".fm-field", "borderTopLeftRadius", RADIUS_MESSAGE),
            (".fm-field", "paddingLeft", SPACE_14),
            (".fm-field", "paddingTop", SPACE_4),
        ] {
            run.style("info", selector, "", property, token);
        }
        run.style(
            "connect",
            ".text-input-modal",
            "",
            "borderTopLeftRadius",
            RADIUS_DIALOG,
        );
        run.style("connect", ".text-input-modal", "", "paddingTop", SPACE_18);
        run.style("connect", ".text-input-modal", "", "paddingLeft", SPACE_20);
        run.style("menu", ".fm-menu", "", "paddingLeft", SPACE_5);
        run.style(
            "dialog",
            ".fm-goto",
            "",
            "borderTopLeftRadius",
            RADIUS_SHEET,
        );
        for selector in [
            ".fm-sidebar-name",
            ".fm-chat-name",
            ".fm-update-label",
            ".fm-row-name",
            ".fm-suggest span",
        ] {
            assert_eq!(
                run.element("info", selector, "").style["textOverflow"],
                "ellipsis",
                "{selector}"
            );
        }
    }
}
