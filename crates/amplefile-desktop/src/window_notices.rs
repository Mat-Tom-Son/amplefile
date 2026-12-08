//! File window messages share a card, a pauseable lifetime, and their accessibility announcement.
use super::*;
use crate::appearance::{rgb, theme::Color};
use crate::controls::{ControlFeedback, text_button};
use crate::semantics::Description;
use crate::views::{column, icon, row};
use accesskit::{Live, Role};
use gpui::{Div, FontWeight, Task, div};
use std::time::{Duration, Instant};

pub(super) enum OperationNotice {
    Notice(String),
    Success(String),
    Error(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Operation,
    Error,
    FolderWarning,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Info,
    Success,
    Error,
}

impl Kind {
    fn icon(self) -> (&'static str, Color) {
        match self {
            Self::Info => ("notice-info", Color::AccentText),
            Self::Success => ("notice-success", Color::SuccessText),
            Self::Error => ("notice-error", Color::DangerText),
        }
    }

    fn timeout(self) -> Duration {
        Duration::from_millis(if self == Self::Error { 9000 } else { 4500 })
    }
}

struct Notice {
    id: u64,
    text: String,
    kind: Kind,
    source: Source,
    reveal: Option<PathBuf>,
    remaining: Duration,
    running: Option<(Instant, Task<()>)>,
}

impl Notice {
    fn pause(&mut self) {
        if let Some((started, _)) = self.running.take() {
            self.remaining = self
                .remaining
                .saturating_sub(started.elapsed())
                .max(Duration::from_millis(400));
        }
    }
}

#[derive(Default)]
pub(super) struct Notices {
    cards: Vec<Notice>,
    next_id: u64,
    reported_warnings: HashMap<PathBuf, String>,
}

impl Notices {
    fn new_folder_warning(&mut self, folder: &Path, warning: Option<String>) -> Option<String> {
        let Some(warning) = warning else {
            self.reported_warnings.remove(folder);
            return None;
        };
        if self.reported_warnings.get(folder) == Some(&warning) {
            return None;
        }
        self.reported_warnings
            .insert(folder.to_owned(), warning.clone());
        Some(warning)
    }
}

impl FileManager {
    pub(super) fn has_inline_folder_error(&self) -> bool {
        self.is_trash() && self.trash.list.is_none()
            || self.special.is_none() && self.folder_unavailable && !self.search.open
    }

    pub(super) fn report_folder_warning(
        &mut self,
        warning: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if warning.is_none() {
            self.clear_folder_warning();
        }
        if let Some(warning) = self.notices.new_folder_warning(&self.path, warning) {
            self.clear_folder_warning();
            self.push_notice(
                Source::FolderWarning,
                OperationNotice::Error(warning),
                None,
                cx,
            );
        }
    }

    pub(super) fn clear_folder_warning(&mut self) {
        self.notices
            .cards
            .retain(|notice| notice.source != Source::FolderWarning);
    }

    pub(super) fn announce_paths_copied(&mut self, multiple: bool, cx: &mut Context<Self>) {
        let text = if multiple {
            "Paths copied"
        } else {
            "Path copied"
        };
        self.show_operation_notice(OperationNotice::Success(text.into()), None, cx);
    }

    pub(super) fn show_operation_notice(
        &mut self,
        notice: OperationNotice,
        reveal: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.push_notice(Source::Operation, notice, reveal, cx);
        cx.notify();
    }

    fn push_notice(
        &mut self,
        source: Source,
        notice: OperationNotice,
        reveal: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let (text, kind) = match notice {
            OperationNotice::Notice(text) => (text, Kind::Info),
            OperationNotice::Success(text) => (text, Kind::Success),
            OperationNotice::Error(text) => (text, Kind::Error),
        };
        let id = self.notices.next_id;
        self.notices.next_id += 1;
        let mut notice = Notice {
            id,
            text,
            kind,
            source,
            reveal,
            remaining: kind.timeout(),
            running: None,
        };
        Self::start_notice_timer(&mut notice, cx);
        self.notices.cards.push(notice);
        if self.notices.cards.len() > 4 {
            // Preserve a live action when ordinary notices fill the stack.
            let oldest = self
                .notices
                .cards
                .iter()
                .find(|notice| notice.reveal.is_none())
                .unwrap_or(&self.notices.cards[0])
                .id;
            self.dismiss_notice(oldest, cx);
        }
    }

    fn dismiss_notice(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(index) = self.notices.cards.iter().position(|notice| notice.id == id) else {
            return;
        };
        let notice = self.notices.cards.remove(index);
        if notice.source == Source::Error && self.error.as_deref() == Some(notice.text.as_str()) {
            self.error = None;
        }
        cx.notify();
    }

    fn start_notice_timer(notice: &mut Notice, cx: &mut Context<Self>) {
        let id = notice.id;
        let remaining = notice.remaining;
        let task = cx.spawn(async move |view, cx| {
            cx.background_executor().timer(remaining).await;
            let _ = view.update(cx, |view, cx| view.dismiss_notice(id, cx));
        });
        notice.running = Some((Instant::now(), task));
    }

    fn hover_notice(&mut self, id: u64, hovered: bool, cx: &mut Context<Self>) {
        let Some(notice) = self.notices.cards.iter_mut().find(|notice| notice.id == id) else {
            return;
        };
        if hovered {
            notice.pause();
        } else if notice.running.is_none() {
            Self::start_notice_timer(notice, cx);
        }
    }

    fn sync_notice_error(&mut self, cx: &mut Context<Self>) {
        let error = self
            .error
            .as_ref()
            .filter(|_| !self.has_inline_folder_error());
        if self
            .notices
            .cards
            .iter()
            .any(|notice| notice.source == Source::Error && Some(&notice.text) == error)
        {
            return;
        }
        self.notices
            .cards
            .retain(|notice| notice.source != Source::Error);
        if let Some(error) = error.cloned() {
            self.push_notice(Source::Error, OperationNotice::Error(error), None, cx);
        }
    }

    pub(super) fn notice_cards(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if let Some(notice) = self.operation_notice.take() {
            self.push_notice(Source::Operation, notice, None, cx);
        }
        self.sync_notice_error(cx);
        if self.notices.cards.is_empty() {
            return None;
        }
        let inspector = if self.panel {
            self.panel_width(window)
        } else {
            0.
        };
        Some(
            column()
                .absolute()
                .left(px(self.side_width(window)))
                .right(px(inspector))
                .bottom(px(40.))
                .px(px(16.))
                .items_center()
                .child(
                    column()
                        .w_full()
                        .max_w(px(560.))
                        .items_center()
                        .gap(px(8.))
                        .children(
                            self.notices
                                .cards
                                .iter()
                                .map(|notice| self.notice_card(notice, cx)),
                        ),
                ),
        )
    }

    fn notice_card(&self, notice: &Notice, cx: &Context<Self>) -> impl IntoElement + use<> {
        let id = notice.id;
        let error = notice.kind == Kind::Error;
        let (role, live) = if error {
            (Role::Alert, Live::Assertive)
        } else {
            (Role::Status, Live::Polite)
        };
        let (glyph, color) = notice.kind.icon();
        let close = div()
            .id(("notice-close", id))
            .flex()
            .items_center()
            .justify_center()
            .size(px(22.))
            .rounded_full()
            .control_feedback()
            .flex_shrink_0()
            .child(icon("close", 14., Color::TextMuted));
        Description::new(("window-notice", id), role, notice.text.clone())
            .properties(|node| node.set_live(live))
            .wrap(
                row()
                    .id(("notice", id))
                    .relative()
                    .min_h(px(44.))
                    .min_w_0()
                    .max_w_full()
                    .gap(px(10.))
                    .pl(px(12.))
                    .pr(px(8.))
                    .py(px(8.))
                    .map(|mut card| {
                        let border = &mut card.style().border_widths;
                        let half_pixel = Some(px(0.5).into());
                        border.top = half_pixel;
                        border.right = half_pixel;
                        border.bottom = half_pixel;
                        border.left = half_pixel;
                        card
                    })
                    .border_color(if error {
                        gpui::Rgba {
                            a: 0.45,
                            ..rgb(Color::DangerText)
                        }
                    } else {
                        rgb(Color::Border)
                    })
                    .bg(rgb(Color::Card))
                    .rounded(px(12.))
                    .shadow_lg()
                    .overflow_hidden()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .line_height(px(17.55))
                    .on_hover(
                        cx.listener(move |view, hovered, _, cx| {
                            view.hover_notice(id, *hovered, cx)
                        }),
                    )
                    .when(error, |card| {
                        card.child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .bottom_0()
                                .w(px(3.))
                                .bg(rgb(Color::DangerText)),
                        )
                    })
                    .child(
                        row()
                            .size(px(20.))
                            .flex_shrink_0()
                            .justify_center()
                            .child(icon(glyph, 18., color)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_color(rgb(Color::Text))
                            .child(notice.text.clone()),
                    )
                    .when_some(notice.reveal.clone(), |card, path| {
                        card.child(
                            Description::new(("show-put-back", id), Role::Button, "Show").press(
                                text_button(("show-put-back", id), "Show")
                                    .h(px(26.))
                                    .flex_shrink_0(),
                                cx.listener(move |view, _, w, cx| {
                                    view.dismiss_notice(id, cx);
                                    view.show_put_back(&path, w, cx);
                                }),
                            ),
                        )
                    })
                    .child(
                        Description::new(
                            ("dismiss-notice", id),
                            Role::Button,
                            "Dismiss Notification",
                        )
                        .press(
                            close,
                            cx.listener(move |view, _, _, cx| view.dismiss_notice(id, cx)),
                        ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_warning_stays_dismissed_until_the_problem_changes_or_clears() {
        let folder = Path::new("/fixture/Local");
        let mut notices = Notices::default();
        let missing_views = || Some("Unable to read view preferences".into());
        let missing_chats = || Some("Unable to read Chats".into());
        assert_eq!(
            notices.new_folder_warning(folder, missing_views()),
            missing_views()
        );
        assert_eq!(notices.new_folder_warning(folder, missing_views()), None);
        assert_eq!(
            notices.new_folder_warning(folder, missing_chats()),
            missing_chats()
        );
        assert_eq!(notices.new_folder_warning(folder, None), None);
        assert_eq!(
            notices.new_folder_warning(folder, missing_chats()),
            missing_chats()
        );
    }
}
