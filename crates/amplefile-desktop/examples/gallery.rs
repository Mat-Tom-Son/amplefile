//! Inspect the file-window components at both qualified text sizes and themes.
use amplefile_desktop::ui::{
    BestMatch, Button, ButtonSize, ButtonVariant, Card, Chip, ColumnHeader, CompletionList,
    DialogFrame, Field, FieldKind, FileRow, FileTile, FolderTabs, IconButton, IconButtonSize,
    InfoRow, ItemInfo, ListRow, MenuRow, MenuSurface, ModelCatalog, NavRow, NavRowKind, NoticeCard,
    Palette, PathBar, PopoverSurface, PreviewFrame, SearchAsk, SearchMatch, SearchScope,
    SectionHeader, Toggle, ToolGroup, Tooltip, TourCard, TourCardKind, TrashBar, Ui, UpdateRow,
    chat_heading_label, icons, tokens::*,
};
use gpui::{
    App, Application, Bounds, Div, Render, Rgba, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, size,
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
    file_content: bool,
}

impl Gallery {
    fn from_fixture(theme: &str, scale: f32, file_content: bool) -> Self {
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
                    switch_on: color("switch_on"),
                    switch_thumb: color("switch_thumb"),
                },
                reduce_motion: true,
            },
            paper: color("window"),
            sidebar: color("sidebar"),
            panel: color("panel"),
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
                NavRowKind::Chat,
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
                    Toggle::render(ui, "Organize New Files", Toggle::track(ui, true)),
                    Toggle::render(ui, "Weekly Tidy", Toggle::track(ui, false)),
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
                div()
                    .flex()
                    .flex_col()
                    .gap(SPACE_6)
                    .child(ui.ellipsis("Name", Text::Compact))
                    .child(Field::render(
                        ui,
                        FieldKind::Dialog,
                        "Project Notes",
                        None::<Div>,
                    )),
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
            .child(div().px(SPACE_16).child(tile))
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
}

impl Render for Gallery {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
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
            .when(self.file_content, |root| root.child(self.files()))
            .when(!self.file_content, |root| {
                root.child(self.sidebar())
                    .child(self.commands())
                    .child(self.info())
            })
    }
}

fn main() {
    let dark = std::env::args().any(|argument| argument == "--dark");
    let large = std::env::args().any(|argument| argument == "--large");
    let file_content = std::env::args().any(|argument| argument == "--file-content");
    let theme = if dark { "dark" } else { "light" };
    let scale = if large { 1.2 } else { 1. };
    Application::new()
        .with_assets(icons::Icons)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            let bounds = Bounds::centered(None, size(px(1080.), px(720.)), cx);
            if let Err(error) = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |window, cx| {
                    window.set_window_title("AmpleFile Component Gallery");
                    cx.new(|_| Gallery::from_fixture(theme, scale, file_content))
                },
            ) {
                eprintln!("{error:#}");
                cx.quit();
            } else {
                cx.activate(true);
            }
        });
}
