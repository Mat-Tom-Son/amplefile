//! Inspect the file-window components at both qualified text sizes and themes.
use amplefile_desktop::ui::{
    BestMatch, Button, ButtonSize, ButtonVariant, Card, ChatHeader, ChatPicture, ChildChatRow,
    Chip, ColumnHeader, CompletionList, ComposerMenu, ComposerMeta, CustomizePane, DialogFrame,
    Field, FieldKind, FileRow, FileTile, FolderTabs, IconButton, IconButtonSize, InfoRow, ItemInfo,
    ListRow, MenuRow, MenuSurface, ModelCatalog, NavRow, NavRowKind, NoticeCard, NumberField,
    Palette, PathBar, PathSheetFrame, PopoverSurface, PresetSwatch, PreviewFrame, ProviderChoice,
    SearchAsk, SearchMatch, SearchScope, SectionHeader, SegmentedControl, Select, SettingsPane,
    SettingsRow, ShortcutRow, Toggle, ToolGroup, Tooltip, TourCard, TourCardKind, Transcript,
    TrashBar, Ui, UpdateRow, WindowBrand, WorkQuestion, WorkSteps, chat_heading_label, icons,
    tokens::*,
};
use gpui::{
    App, Application, Bounds, Div, Render, Rgba, ScrollHandle, Window, WindowBounds, WindowOptions,
    div, prelude::*, px, size,
};
use serde_json::Value;

const REFERENCE: &str = include_str!(
    "../../../benchmarks/native/product-parity/design-system/linux-0.4.1-geometry.json"
);

struct Gallery {
    ui: Ui,
    paper: Rgba,
    sidebar: Rgba,
    panel: Rgba,
    chat: bool,
    file_content: bool,
}

impl Gallery {
    fn from_fixture(theme: &str, scale: f32, chat: bool, file_content: bool) -> Self {
        let reference: Value = serde_json::from_str(REFERENCE).expect("recorded reference");
        let run = reference["runs"]
            .as_array()
            .and_then(|runs| {
                runs.iter().find(|run| {
                    run["theme"] == theme
                        && run["scale"]
                            .as_f64()
                            .is_some_and(|size| (size - f64::from(scale)).abs() < 0.001)
                })
            })
            .expect("recorded gallery mode");
        let color = |key: &str| {
            let [r, g, b, a]: [u8; 4] = serde_json::from_value(run["palette"][key].clone())
                .unwrap_or_else(|_| panic!("missing release color {key}"));
            Rgba {
                r: f32::from(r) / 255.,
                g: f32::from(g) / 255.,
                b: f32::from(b) / 255.,
                a: f32::from(a) / 255.,
            }
        };
        Self {
            ui: Ui {
                metrics: Metrics {
                    text_scale: if scale == 1. {
                        TextScale::Standard
                    } else {
                        TextScale::Large
                    },
                    density: Density::Standard,
                },
                palette: Palette {
                    text: color("text"),
                    muted: color("muted"),
                    subtle: color("subtle"),
                    control: color("control"),
                    hover: color("hover"),
                    capsule: color("capsule"),
                    selected: color("selected"),
                    stripe: color("stripe"),
                    accent: color("accent"),
                    link: color("link"),
                    on_accent: color("on_accent"),
                    danger: color("danger"),
                    window: color("window"),
                    panel: color("panel"),
                    line: color("card_border"),
                    menu_shadow: gpui::rgba(0x00000038),
                    popover_shadow: gpui::rgba(0x00000029),
                    catalog_shadow: gpui::rgba(0x0f172a29),
                    notice_shadow: gpui::rgba(0x00000033),
                    tooltip_fill: gpui::rgb(0x000000),
                    tooltip_ink: gpui::rgb(0xffffff),
                    card: color("card"),
                    card_border: color("card_border"),
                    field: color("field"),
                    field_border: color("field_border"),
                    secondary_outline: if theme == "light" {
                        gpui::rgba(0x00000024)
                    } else {
                        gpui::rgba(0)
                    },
                    switch_on: color("switch_on"),
                    switch_thumb: color("switch_thumb"),
                },
                reduce_motion: true,
            },
            paper: color("window"),
            sidebar: color("sidebar"),
            panel: color("panel"),
            chat,
            file_content,
        }
    }

    fn overlays(&self) -> Div {
        let ui = self.ui;
        div()
            .flex()
            .flex_col()
            .gap(SPACE_16)
            .items_start()
            .child(
                CompletionList::frame(ui)
                    .w(CompletionList::SHEET_WIDTH)
                    .max_w_full()
                    .child(CompletionList::layout(ui, "completions").child(
                        CompletionList::option(
                            ui,
                            "drafts",
                            "Drafts",
                            "~/Documents/Drafts",
                            true,
                            true,
                        ),
                    )),
            )
            .child(
                ModelCatalog::popup(ui)
                    .w(PopoverSurface::MODEL_WIDTH)
                    .child(ModelCatalog::option(
                        ui,
                        "worker-model",
                        "Field Notes Model",
                        true,
                    )),
            )
            .child(
                PopoverSurface::frame(div(), ui, px(320.))
                    .w(PopoverSurface::CONTEXT_WIDTH)
                    .child(
                        PopoverSurface::context_body()
                            .child("12K tokens processed in this Chat")
                            .child(PopoverSurface::context_bar(ui, 28., ui.palette.accent)),
                    ),
            )
            .child(Tooltip::surface(ui, "Go to Folder…"))
            .child(NoticeCard::layout(
                ui,
                "path-copied",
                "notice-info",
                ui.palette.link,
                false,
                "Path copied",
            ))
            .child(
                TourCard::frame(
                    div(),
                    ui,
                    TourCard::width(TourCardKind::Intro, px(560.)),
                    px(300.),
                )
                .child(
                    TourCard::content(ui)
                        .child(TourCard::title(ui, "Connect Any Folder"))
                        .child(TourCard::paragraph(
                            ui,
                            "Give an ordinary folder a Worker and keep its files where they are.",
                        ))
                        .child(
                            TourCard::footer()
                                .child(TourCard::progress(ui, 12, 1).flex_1())
                                .child(
                                    Button::new(ui, "tour-skip", "Skip")
                                        .size(ButtonSize::Link)
                                        .variant(ButtonVariant::Link)
                                        .build(),
                                )
                                .child(
                                    Button::new(ui, "tour-next", "Next")
                                        .variant(ButtonVariant::Primary)
                                        .build(),
                                ),
                        ),
                ),
            )
    }

    fn sidebar(&self) -> Div {
        let ui = self.ui;
        let heading = |name, tooltip, size| {
            SectionHeader::render(
                ui,
                name,
                Some(
                    IconButton::new(ui, tooltip, tooltip, "plus")
                        .size(size)
                        .build(),
                ),
            )
        };
        let folder = |label, depth, selected| {
            NavRow::render(
                ui,
                label,
                NavRowKind::Place { depth },
                selected,
                icons::glyph("folder", ICON).text_color(ui.palette.link),
                ui.ellipsis(label, Text::Body),
            )
        };
        div()
            .flex()
            .flex_col()
            .w(px(228.))
            .flex_shrink_0()
            .bg(self.sidebar)
            .p(SPACE_10)
            .child(heading(
                "Standard Folders",
                "Add a Folder to the Sidebar",
                IconButtonSize::Heading,
            ))
            .child(folder("Documents", 0, false))
            .child(heading(
                "Connected Folders",
                "Add a Connected Folder",
                IconButtonSize::Heading,
            ))
            .child(folder("Home projects", 0, false))
            .child(folder("Bathroom remodel", 1, true))
            .child(SectionHeader::disclosure(
                ui,
                chat_heading_label(ui, icons::glyph("chevron-down", SPACE_12), None::<Div>),
                Some(
                    IconButton::new(ui, "new-chat", "New Chat", "plus")
                        .size(IconButtonSize::ChatHeading)
                        .build(),
                ),
            ))
            .child(NavRow::render(
                ui,
                "chat",
                NavRowKind::Chat {
                    reserve_action: false,
                },
                false,
                icons::glyph("chat", ICON).text_color(ui.palette.link),
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(SPACE_1)
                    .flex_1()
                    .child(ui.ellipsis("Draft a reply to the contractor", Text::Body))
                    .child(
                        ui.ellipsis("Home projects", Text::Caption)
                            .text_color(ui.palette.muted),
                    ),
            ))
            .child(UpdateRow::layout(
                UpdateRow::command(ui, "offer", "Update Codex", ui.palette.link, false),
                Some(UpdateRow::hide(ui, "hide", "Hide Codex Update")),
            ))
    }

    fn info(&self) -> Div {
        let ui = self.ui;
        div()
            .flex()
            .flex_col()
            .w(px(320.))
            .flex_shrink_0()
            .bg(self.panel)
            .p(SPACE_16)
            .child(
                WindowBrand::render(ui, ui.palette.text).when(cfg!(target_os = "linux"), |brand| {
                    brand.font_family(amplefile_desktop::ui::INTER_SEMIBOLD_FAMILY)
                }),
            )
            .child(
                ItemInfo::tab_trough(INFO_TABS_WIDTH, ui.palette.capsule).child(
                    ItemInfo::tab_thumb(ui, (INFO_TABS_WIDTH - SPACE_4) / 2., 0.),
                ),
            )
            .child(CustomizePane::custom_color_pill(
                ui,
                div()
                    .flex()
                    .items_center()
                    .child(CustomizePane::custom_color_dot(
                        ui,
                        icons::glyph("color-dot", CUSTOM_COLOR_ICON_SLOT * 0.75),
                        gpui::rgb(0x0e7490),
                    ))
                    .child("#0E7490"),
            ))
            .gap(SPACE_16)
            .child(
                div()
                    .flex()
                    .gap(SPACE_8)
                    .child(
                        Button::new(ui, "search", "Smart Search")
                            .icon("check-circle")
                            .size(ButtonSize::Tile)
                            .fill_row()
                            .build(),
                    )
                    .child(
                        Button::new(ui, "customize", "Customize")
                            .icon("options")
                            .size(ButtonSize::Tile)
                            .fill_row()
                            .build(),
                    ),
            )
            .child(Card::render(
                ui,
                [
                    Toggle::render(ui, "Organize New Files", Toggle::track(ui, 1.)),
                    Toggle::render(ui, "Weekly Tidy", Toggle::track(ui, 0.)),
                    InfoRow::render(ui, "Where", "/Documents/Home projects/Bathroom remodel"),
                ],
            ))
            .child(Chip::stack(ui, false).children([
                Chip::render(ui, "suggestion-one", "Plan my Saturday", false),
                Chip::render(
                    ui,
                    "suggestion-two",
                    "Compare quotes for the kitchen and bathroom remodel",
                    false,
                ),
                Chip::render(ui, "suggestion-three", "Update the garden checklist", true),
            ]))
            .child(Field::render(
                ui,
                FieldKind::Message,
                ui.ellipsis("Message the Worker", Text::Body)
                    .text_color(ui.palette.subtle),
                Some(
                    IconButton::new(ui, "send", "Send", "send")
                        .size(IconButtonSize::Send)
                        .disabled(true)
                        .build(),
                ),
            ))
    }

    fn commands(&self) -> Div {
        let ui = self.ui;
        let button = |id: (&'static str, usize), label, variant, size| {
            Button::new(ui, id, label)
                .variant(variant)
                .size(size)
                .build()
        };
        let sizes = [
            ButtonSize::Compact,
            ButtonSize::Standard,
            ButtonSize::Settings,
            ButtonSize::Dialog,
        ];
        let variants = [
            ("Create", ButtonVariant::Primary),
            ("Open", ButtonVariant::Secondary),
            ("Cancel", ButtonVariant::Plain),
            ("Delete", ButtonVariant::Danger),
            ("View", ButtonVariant::Tool),
        ];
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .flex_1()
            .gap(SPACE_12)
            .p(SPACE_16)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(SPACE_10)
                    .child(ToolGroup::render(
                        ui,
                        [
                            IconButton::new(ui, "back", "Back", "back").build(),
                            IconButton::new(ui, "forward", "Forward", "forward")
                                .disabled(true)
                                .build(),
                        ],
                    ))
                    .child(ToolGroup::render(
                        ui,
                        [
                            IconButton::new(ui, "icons", "Icons", "grid").build(),
                            IconButton::new(ui, "list", "List", "list")
                                .selected(true)
                                .build(),
                        ],
                    ))
                    .child(
                        Field::toolbar_search(ui, "find", false, 0., 0.)
                            .justify_center()
                            .child(icons::glyph("search", ICON).text_color(ui.palette.muted)),
                    ),
            )
            .children(sizes.into_iter().enumerate().map(|(index, size)| {
                // The dialog's button row is shown at its actual width below.
                div().flex().flex_wrap().gap(SPACE_6).children(
                    variants.map(|(label, variant)| button((label, index), label, variant, size)),
                )
            }))
            .child(
                div().flex().items_start().child(
                    MenuSurface::frame(div(), ui).child(
                        MenuSurface::items(ui, "quick-menu", px(800.), false, false)
                            .child(MenuRow::render(
                                ui,
                                "customize-menu",
                                "Customize Connected Folder",
                                true,
                            ))
                            .child(MenuRow::render(ui, "organize-menu", "Organize", false))
                            .child(MenuSurface::separator(ui))
                            .child(MenuRow::render(ui, "disconnect-menu", "Disconnect…", true)),
                    ),
                ),
            )
            .child(self.overlays())
            .child(
                ListRow::render(ui, true, false)
                    .child(ui.ellipsis("weekend checklist.md", Text::Body)),
            )
            .child(ListRow::render(ui, false, true).child(ui.ellipsis("Budget.csv", Text::Body)))
            .child(Field::render(
                ui,
                FieldKind::Settings,
                ui.ellipsis("Preset Name", Text::Settings),
                None::<Div>,
            ))
            .child(DialogFrame::render(
                ui,
                "New Connected Folder",
                IconButton::new(ui, "close-dialog", "Close", "close")
                    .size(IconButtonSize::DialogClose)
                    .build(),
                DialogFrame::labeled_field(
                    ui,
                    "Name",
                    Field::render(ui, FieldKind::Dialog, "Project Notes", None::<Div>),
                ),
                [
                    Button::new(ui, "cancel-dialog", "Cancel")
                        .size(ButtonSize::Dialog)
                        .build(),
                    Button::new(ui, "create-dialog", "Create Folder")
                        .size(ButtonSize::Dialog)
                        .variant(ButtonVariant::Primary)
                        .disabled(true)
                        .build(),
                ],
            ))
    }
    fn chat_components(&self) -> Div {
        let ui = self.ui;
        let note = "Summarize the field notes.";
        let model = "Field Notes Model";
        let rail = |label| ui.metrics.text(div().p(SPACE_6).child(label), Text::Body);
        let worker = div()
            .flex()
            .flex_col()
            .w(AGENT_WIDTH)
            .bg(self.panel)
            .child(
                ChatHeader::Worker
                    .layout(ui)
                    .child(IconButton::new(ui, "back", "Back", "back").build())
                    .child(ChatHeader::menu_button(
                        ui,
                        "title",
                        "Field Notes",
                        false,
                        icons::glyph("chevron-down", SPACE_12),
                    )),
            )
            .child(
                Transcript::line(AGENT_WIDTH, false)
                    .items_end()
                    .child(
                        Transcript::user_bubble(
                            Rgba {
                                a: 0.14,
                                ..ui.palette.accent
                            },
                            SPACE_9,
                        )
                        .child(rail(note)),
                    )
                    .child(
                        Transcript::footer(true, false)
                            .child(
                                Transcript::copy(ui, "copy", false)
                                    .child(icons::glyph("copy", SMALL_ICON)),
                            )
                            .child(ui.ellipsis("Dec 6, 10:42 AM", Text::Caption)),
                    ),
            )
            .child(
                Transcript::line(AGENT_WIDTH, false)
                    .child(div().child(WorkSteps::summary(
                        ui,
                        "steps",
                        "Read",
                        "book-open",
                        icons::glyph("chevron", SPACE_12),
                    )))
                    .child(WorkSteps::line(
                        ui,
                        "book-open",
                        WorkSteps::file_link(ui, "link", "Field Notes.txt"),
                    ))
                    .child(ChildChatRow::render(
                        ui,
                        "child",
                        "Check the Sample Counts",
                        model,
                        "Finished",
                        Some("12s".into()),
                    ))
                    .child(ChildChatRow::breadcrumb(ui, "parent", "Field Notes"))
                    .child(
                        WorkQuestion::layout(ui.palette.accent)
                            .child(WorkQuestion::origin(ui, "Field Notes asks"))
                            .child(WorkQuestion::prompt(
                                ui,
                                "Which plot should the next visit prioritize?",
                            ))
                            .child(WorkQuestion::field(ui).child("Or write your own answer"))
                            .child(WorkQuestion::answer(ui, "answer", "Send Answer", true)),
                    )
                    .child(ChatPicture::frame(ui, MODEL_MENU_WIDTH, Some(2.))),
            )
            .child(
                Field::composer()
                    .child(Field::render(
                        ui,
                        FieldKind::Message,
                        "Message the Worker",
                        Some(
                            IconButton::new(ui, "send", "Send", "arrow-up")
                                .size(IconButtonSize::Send)
                                .disabled(true)
                                .build(),
                        ),
                    ))
                    .child(ComposerMeta::place(
                        ComposerMeta::layout()
                            .justify_between()
                            .child(ComposerMeta::model(
                                ui, "models", model, None, false, false, false, false,
                            ))
                            .child(ComposerMeta::context(
                                ui,
                                "meter",
                                "Context",
                                ComposerMeta::meter(ui, Some(38.), ui.palette.muted),
                                false,
                                ui.palette.hover,
                            )),
                    )),
            );
        let menus = div()
            .flex()
            .flex_col()
            .gap(SPACE_16)
            .child(
                ComposerMenu::Models { agent: false }
                    .surface(ui, AGENT_WIDTH, AGENT_HEIGHT, self.panel)
                    .child(ComposerMenu::heading(ui, "Model for Next Message"))
                    .child(ComposerMenu::option(
                        ui,
                        "default-model",
                        model,
                        true,
                        false,
                    ))
                    .child(ComposerMenu::option(
                        ui,
                        "other-model",
                        "Pi default",
                        false,
                        false,
                    )),
            )
            .child(
                ComposerMenu::Context
                    .surface(ui, AGENT_WIDTH, AGENT_HEIGHT, self.panel)
                    .child(rail("38% used · 38K of 100K tokens"))
                    .child(ComposerMenu::usage_bar(ui, 38., ui.palette.accent)),
            );
        let agent = div()
            .flex()
            .flex_col()
            .w(AGENT_WIDTH)
            .h(AGENT_HEIGHT)
            .bg(self.panel)
            .child(
                ChatHeader::Agent { back: false }
                    .layout(ui)
                    .child(ChatHeader::title(ui, "New Chat").flex_1())
                    .child(IconButton::new(ui, "chats", "Chats", "history").build())
                    .child(IconButton::new(ui, "new-chat", "New Chat", "agent-new-chat").build()),
            )
            .child(div().flex_1())
            .child(
                Field::composer()
                    .child(Field::render(
                        ui,
                        FieldKind::Message,
                        "Message AmpleFile Agent",
                        Some(ComposerMeta::agent_command(
                            ui,
                            "Send Message",
                            ui.palette.selected,
                            false,
                            false,
                        )),
                    ))
                    .child(ComposerMeta::place(ComposerMeta::layout().child(
                        ComposerMeta::model(
                            ui,
                            "agent-model",
                            model,
                            None,
                            true,
                            false,
                            false,
                            false,
                        ),
                    ))),
            );
        div().size_full().child(
            div()
                .id("chat-gallery")
                .size_full()
                .overflow_y_scroll()
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(SPACE_12)
                        .p(SPACE_8)
                        .child(worker)
                        .child(menus)
                        .child(agent),
                ),
        )
    }

    fn files(&self) -> Div {
        let ui = self.ui;
        let border = ui.palette.card_border;
        let icon = |name, size| icons::glyph(name, size).text_color(ui.palette.muted);
        let tabs = FolderTabs::bar(ui, border)
            .child(
                FolderTabs::strip(ui, "gallery-tabs")
                    .child(
                        FolderTabs::tab(true)
                            .bg(ui.palette.control)
                            .child(FolderTabs::title(ui, "Project Notes", true, false))
                            .child(
                                FolderTabs::tool(TAB_CLOSE_SIZE)
                                    .mr(SPACE_5)
                                    .child(icon("close", FILE_SORT_ICON)),
                            ),
                    )
                    .child(FolderTabs::tab(false).child(FolderTabs::title(
                        ui,
                        "Downloads",
                        false,
                        false,
                    ))),
            )
            .child(FolderTabs::tool(TAB_ADD_SIZE).child(icon("plus", ICON)));
        let list = div()
            .flex()
            .flex_col()
            .w_full()
            .child(
                ColumnHeader::bar(ui, border)
                    .child(ColumnHeader::cell(ui, "Name", false).flex_1())
                    .child(ColumnHeader::cell(ui, "Size", true).w(FILE_SIZE_COLUMN)),
            )
            .child(
                div().px(SPACE_8).pt(SPACE_4).child(
                    FileRow::render(ui, false, true, true)
                        .child(
                            FileRow::name()
                                .flex_1()
                                .child(
                                    FileRow::icon().child(icons::glyph("documents", FILE_ROW_ICON)),
                                )
                                .child("Meeting Notes.txt"),
                        )
                        .child(
                            FileRow::detail(ui, true)
                                .w(FILE_SIZE_COLUMN)
                                .pr(FILE_SIZE_INSET)
                                .text_right()
                                .child("4 KB"),
                        ),
                ),
            );
        let tile = FileTile::layout(FILE_TILE_COLUMN + SPACE_6)
            .child(FileTile::artwork(ui, true).child(icon("folder", FILE_TILE_ICON)))
            .child(
                FileTile::caption_position()
                    .child(FileTile::caption(ui, true, false).child("Project Notes")),
            );
        let long_tile =
            FileTile::layout(FILE_TILE_COLUMN + SPACE_6)
                .child(FileTile::artwork(ui, false).child(icon("documents", FILE_TILE_ICON)))
                .child(FileTile::caption_position().child(
                    FileTile::caption(ui, false, false).child(FileTile::label(
                        "Summary of observations from the field expedition.txt",
                        false,
                    )),
                ));
        let path = PathBar::layout(ui, border)
            .child(PathBar::go_to(ui, "gallery-go-to"))
            .child(
                PathBar::trail()
                    .child(PathBar::segment(
                        ui,
                        "gallery-root",
                        "File System".into(),
                        PATH_SEGMENT_WIDE,
                    ))
                    .child(PathBar::separator())
                    .child(PathBar::segment(
                        ui,
                        "gallery-folder",
                        "Project Notes".into(),
                        PATH_SEGMENT_WIDE,
                    )),
            )
            .child("1 item");
        let search = div()
            .flex()
            .flex_col()
            .child(
                SearchScope::bar(ui, border)
                    .child(SearchScope::choice(ui, false, "All Connected Folders"))
                    .child(SearchScope::choice(ui, true, "“Project Notes”")),
            )
            .child(BestMatch::heading(ui).mx(SPACE_8))
            .child(
                div().px(SPACE_8).child(
                    BestMatch::layout(ui, false)
                        .child(icon("documents", ICON_GUTTER))
                        .child(BestMatch::text(
                            ui,
                            "Meeting Notes.txt",
                            Some("Project Notes".into()),
                            BestMatch::metadata(ui, Some("Line 1".into()), true, true),
                            "Bring the budget and the field notes.".into(),
                        )),
                ),
            )
            .child(SearchMatch::render(
                ui,
                "Bring the budget and the field notes.",
                "field notes",
                false,
            ))
            .child(SearchAsk::render(
                ui,
                "gallery-search-ask",
                "Ask the Worker to find “field notes”",
            ));
        let trash = TrashBar::layout()
            .child(TrashBar::note(
                ui,
                "Find deleted Chats and Connected Folders in Settings → Recently Deleted.",
                false,
            ))
            .child(
                TrashBar::actions().child(
                    Button::new(ui, "gallery-empty-trash", "Empty Trash…")
                        .variant(ButtonVariant::Danger)
                        .build(),
                ),
            );
        let info = ItemInfo::entry_body()
            .child(
                ItemInfo::header(false)
                    .child(icon("folder", FILE_ROW_ICON_SLOT))
                    .child(ItemInfo::title(ui, "Project Notes", false)),
            )
            .child(Card::render(ui, [InfoRow::render(ui, "Size", "4 KB")]));
        let preview_sample_size = size(PREVIEW_WIDTH + PREVIEW_SIDE_CLEARANCE, px(290.));
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(tabs)
            .child(list)
            .child(
                div()
                    .flex()
                    .gap(SPACE_6)
                    .px(SPACE_16)
                    .child(tile)
                    .child(long_tile),
            )
            .child(path)
            .child(search)
            .child(trash)
            .child(info)
            .child(
                PreviewFrame::layout(ui, preview_sample_size, border)
                    .child(
                        PreviewFrame::heading(ui, "Meeting Notes.txt".into(), border)
                            .child(
                                Button::new(ui, "gallery-preview-open", "Open")
                                    .size(ButtonSize::Compact)
                                    .build(),
                            )
                            .child(
                                IconButton::new(
                                    ui,
                                    "gallery-preview-close",
                                    "Close Preview",
                                    "close",
                                )
                                .build(),
                            ),
                    )
                    .child(
                        PreviewFrame::body(self.paper).child(PreviewFrame::text_content(
                            PreviewFrame::text_line(
                                ui,
                                "Bring the budget and the field notes.",
                                gpui::font("monospace"),
                            ),
                        )),
                    ),
            )
    }

    fn settings(&self) -> impl IntoElement {
        let ui = self.ui;
        let scroll = ScrollHandle::new();
        let close = || {
            IconButton::new(ui, "close-settings", "Close Settings", "close")
                .size(IconButtonSize::SettingsClose)
                .build()
        };
        let select = Select::style(
            ui,
            div()
                .flex()
                .items_center()
                .child(Select::label(ui, "Standard")),
        )
        .w(SETTINGS_SELECT_WIDTH);
        let segments = SegmentedControl::layout(ui)
            .child(SegmentedControl::segment(ui, div(), true).child("Light"))
            .child(SegmentedControl::segment(ui, div(), false).child("Dark"));
        let style_card = Card::render(
            ui,
            [
                SettingsRow::render(ui, "Color Mode", None, segments, false),
                SettingsRow::render(
                    ui,
                    "Text Size",
                    Some("Interface text and controls".into()),
                    select,
                    true,
                ),
            ],
        );
        let style = SettingsRow::section(ui, "Interface", style_card);
        let keys = ShortcutRow::render(ui, "Go to Folder", ShortcutRow::key(ui, "Ctrl"), false);
        let retention = SettingsRow::render(
            ui,
            "Keep Deleted Items",
            None,
            NumberField::render(
                ui,
                NumberField::input(ui, div().flex().items_center().child("30")),
                false,
                |_, _, _| {},
            ),
            false,
        );
        let preset = PresetSwatch::layout(
            ui,
            "Original",
            true,
            PresetSwatch::control(ui, "preset-original", self.paper, true).child(
                PresetSwatch::artwork(self.panel, ui.palette.accent, ui.palette.text),
            ),
        );
        let body = SettingsPane::body(&scroll)
            .child(style)
            .child(SettingsRow::section(
                ui,
                "Other Apps",
                SettingsRow::list_panel(
                    ui,
                    Card::render(
                        ui,
                        [SettingsRow::list_item(
                            ui,
                            "Show Files from Other Apps",
                            SettingsRow::list_note(ui, "Off: Files shows them."),
                            SettingsRow::list_actions().child("Off").child(
                                Button::new(ui, "file-manager-action", "Turn On")
                                    .size(ButtonSize::Settings)
                                    .variant(ButtonVariant::Primary)
                                    .build(),
                            ),
                            false,
                        )],
                    ),
                ),
            ))
            .child(keys)
            .child(retention)
            .child(preset)
            .child(Card::render(
                ui,
                [ProviderChoice::button(ui, "provider-choice", false, false)
                    .child(ProviderChoice::label(
                        ui,
                        "Claude Code",
                        "Not Installed",
                        None,
                    ))
                    .child(icons::glyph("chevron", SMALL_ICON))],
            ));
        let pane = SettingsPane::frame(ui, false, self.panel)
            .h(SETTINGS_HEIGHT)
            .child(SettingsPane::rail(
                ui,
                false,
                self.sidebar,
                SettingsPane::tabs(&scroll, false)
                    .child(SettingsPane::tab(
                        ui,
                        "appearance",
                        "Appearance",
                        "appearance",
                        true,
                        false,
                    ))
                    .child(SettingsPane::tab(
                        ui,
                        "models",
                        "AI Models",
                        "models",
                        false,
                        false,
                    )),
                close(),
            ))
            .child(SettingsPane::content(
                ui,
                "Appearance",
                Some(close()),
                body,
                div(),
            ));
        div()
            .id("settings-gallery")
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .p(SPACE_12)
            .gap(SPACE_12)
            .child(pane)
            .child(
                PathSheetFrame::layout(ui, SETTINGS_HEIGHT)
                    .w(PATH_SHEET_WIDTH)
                    .child(Field::render(
                        ui,
                        FieldKind::Path,
                        ui.ellipsis("~/Documents", Text::Heading),
                        Some(
                            IconButton::new(ui, "clear", "Clear", "close")
                                .size(IconButtonSize::PathClear)
                                .build(),
                        ),
                    ))
                    .child(PathSheetFrame::list("paths", &scroll, self.panel).child(
                        PathSheetFrame::option(
                            ui,
                            "path",
                            "Documents",
                            "/home/sample/Documents",
                            icons::glyph("folder", PathSheetFrame::icon_size(ui, true).width),
                            true,
                        ),
                    ))
                    .child(PathSheetFrame::message(
                        ui,
                        "Tab completes a name · Return opens it",
                    )),
            )
    }
}

impl Render for Gallery {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let settings = std::env::args().any(|argument| argument == "--settings");
        self.ui
            .metrics
            .text(
                div()
                    .size_full()
                    .flex()
                    .bg(self.paper)
                    .text_color(self.ui.palette.text),
                Text::Body,
            )
            .when(self.chat, |gallery| gallery.child(self.chat_components()))
            .when(settings && !self.chat, |gallery| {
                gallery.child(self.settings())
            })
            .when(!settings && !self.chat && self.file_content, |root| {
                root.child(self.files())
            })
            .when(!settings && !self.chat && !self.file_content, |root| {
                root.child(self.sidebar())
                    .child(self.commands())
                    .child(self.info())
            })
    }
}

fn main() {
    let chat = std::env::args().any(|argument| argument == "--chat");
    let dark = std::env::args().any(|argument| argument == "--dark");
    let large = std::env::args().any(|argument| argument == "--large");
    let file_content = std::env::args().any(|argument| argument == "--file-content");
    let theme = if dark { "dark" } else { "light" };
    let scale = if large { 1.2 } else { 1. };
    Application::new()
        .with_assets(icons::Icons)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            if let Err(error) = amplefile_desktop::ui::load_interface_fonts(cx) {
                eprintln!("Could not load the gallery interface fonts: {error}");
            }
            let height = if std::env::args().any(|argument| argument == "--settings") {
                830.
            } else {
                720.
            };
            let bounds = Bounds::centered(None, size(px(1080.), px(height)), cx);
            if let Err(error) = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |window, cx| {
                    window.set_window_title("AmpleFile Component Gallery");
                    cx.new(|_| Gallery::from_fixture(theme, scale, chat, file_content))
                },
            ) {
                eprintln!("{error:#}");
                cx.quit();
            } else {
                cx.activate(true);
            }
        });
}
