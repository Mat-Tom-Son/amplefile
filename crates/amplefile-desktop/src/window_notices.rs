//! File window messages share a card, a pauseable lifetime, and their accessibility announcement.
use super::*;
use crate::appearance::{rgb, theme::Color};
use crate::semantics::Description;
use accesskit::{Live, Role};
use amplefile_desktop::ui::{Button, ButtonSize, IconButton, IconButtonSize, NoticeCard};
use gpui::{Div, PaintCapture, PaintSnapshot, PaintTransform, Pixels, Task, div};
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
    paint: PaintCapture,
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

struct OutgoingNotice {
    id: u64,
    started: Instant,
    paint: PaintSnapshot,
}

impl OutgoingNotice {
    fn element(&self, now: Instant) -> gpui::AnyElement {
        let fraction = now.duration_since(self.started).as_secs_f32()
            / crate::motion::TOAST_EXIT.as_secs_f32();
        let (height, x, alpha) = crate::motion::toast_exit(fraction);
        let paint = self.paint.clone();
        let original = paint.bounds();
        div()
            .relative()
            .w(original.size.width)
            .h(original.size.height * height)
            .overflow_hidden()
            .when(alpha > 0., |child| {
                child.child(
                    gpui::canvas(
                        |_, _, _| (),
                        move |bounds, (), w, _| {
                            let offset = bounds.origin - original.origin
                                + gpui::point(x.into(), Pixels::ZERO);
                            paint.replay(
                                w,
                                PaintTransform::new(1., offset, gpui::point(0., 0.)),
                                alpha,
                            );
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .into_any_element()
    }
}

#[derive(Default)]
pub(super) struct Notices {
    cards: Vec<Notice>,
    pending_exits: Vec<(u64, Instant, PaintCapture)>,
    outgoing: Vec<OutgoingNotice>,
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
        self.nav.is_trash() && self.browser.trash.list.is_none()
            || self.nav.special.is_none() && self.nav.unavailable && !self.search.has_query
    }

    pub(super) fn report_folder_warning(
        &mut self,
        warning: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if warning.is_none() {
            self.clear_folder_warning();
        }
        if let Some(warning) = self
            .chrome
            .notices
            .new_folder_warning(&self.nav.path, warning)
        {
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
        self.chrome
            .notices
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
        let id = self.chrome.notices.next_id;
        self.chrome.notices.next_id += 1;
        let mut notice = Notice {
            id,
            text,
            kind,
            source,
            reveal,
            remaining: kind.timeout(),
            running: None,
            paint: PaintCapture::default(),
        };
        Self::start_notice_timer(&mut notice, cx);
        self.chrome.notices.cards.push(notice);
        if self.chrome.notices.cards.len() > 4 {
            // Preserve a live action when ordinary notices fill the stack.
            let oldest = self
                .chrome
                .notices
                .cards
                .iter()
                .find(|notice| notice.reveal.is_none())
                .unwrap_or(&self.chrome.notices.cards[0])
                .id;
            self.dismiss_notice(oldest, cx);
        }
    }

    fn dismiss_notice(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(index) = self
            .chrome
            .notices
            .cards
            .iter()
            .position(|notice| notice.id == id)
        else {
            return;
        };
        let notice = self.chrome.notices.cards.remove(index);
        if !crate::appearance::reduce_motion() {
            self.chrome
                .notices
                .pending_exits
                .push((id, Instant::now(), notice.paint));
        }
        if notice.source == Source::Error
            && self.chrome.error.as_deref() == Some(notice.text.as_str())
        {
            self.chrome.error = None;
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
        let Some(notice) = self
            .chrome
            .notices
            .cards
            .iter_mut()
            .find(|notice| notice.id == id)
        else {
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
            .chrome
            .error
            .as_ref()
            .filter(|_| !self.has_inline_folder_error());
        if self
            .chrome
            .notices
            .cards
            .iter()
            .any(|notice| notice.source == Source::Error && Some(&notice.text) == error)
        {
            return;
        }
        self.chrome
            .notices
            .cards
            .retain(|notice| notice.source != Source::Error);
        if let Some(error) = error.cloned() {
            self.push_notice(Source::Error, OperationNotice::Error(error), None, cx);
        }
    }

    pub(super) fn notice_cards(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if let Some(notice) = self.chrome.operation_notice.take() {
            self.push_notice(Source::Operation, notice, None, cx);
        }
        self.sync_notice_error(cx);
        let now = Instant::now();
        let reduced = crate::appearance::reduce_motion();
        self.chrome.notices.outgoing.extend(
            self.chrome
                .notices
                .pending_exits
                .drain(..)
                .filter_map(|(id, started, capture)| {
                    if reduced || now.duration_since(started) >= crate::motion::TOAST_EXIT {
                        return None;
                    }
                    let paint = capture.snapshot(window)?;
                    Some(OutgoingNotice { id, started, paint })
                }),
        );
        self.chrome.notices.outgoing.retain(|notice| {
            !reduced && now.duration_since(notice.started) < crate::motion::TOAST_EXIT
        });
        if !self.chrome.notices.outgoing.is_empty() {
            window.request_animation_frame();
        }
        if self.chrome.notices.cards.is_empty() && self.chrome.notices.outgoing.is_empty() {
            return None;
        }
        let mut cards = self
            .chrome
            .notices
            .cards
            .iter()
            .map(|notice| (notice.id, self.notice_card(notice, cx).into_any_element()))
            .chain(
                self.chrome
                    .notices
                    .outgoing
                    .iter()
                    .map(|notice| (notice.id, notice.element(now))),
            )
            .collect::<Vec<_>>();
        cards.sort_by_key(|(id, _)| *id);
        let inspector = if self.inspector.visible {
            self.panel_width(window)
        } else {
            0.
        };
        Some(NoticeCard::stack(
            self.side_width(window).into(),
            inspector.into(),
            cards.into_iter().map(|(_, card)| card),
        ))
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
        let ui = crate::appearance::ui();
        let close = IconButton::new(ui, ("notice-close", id), "Dismiss Notification", "close")
            .size(IconButtonSize::NoticeClose)
            .build();
        Description::new(("window-notice", id), role, notice.text.clone())
            .properties(|node| node.set_live(live))
            .wrap(
                NoticeCard::layout(
                    ui,
                    ("notice", id),
                    glyph,
                    rgb(color),
                    error,
                    notice.text.clone(),
                )
                .when(!ui.reduce_motion, |card| {
                    card.capture_paint(notice.paint.clone())
                })
                .on_hover(
                    cx.listener(move |view, hovered, _, cx| view.hover_notice(id, *hovered, cx)),
                )
                .when_some(notice.reveal.clone(), |card, path| {
                    card.child(
                        Description::new(("show-put-back", id), Role::Button, "Show").press(
                            Button::new(ui, ("show-put-back", id), "Show")
                                .size(ButtonSize::Notice)
                                .build(),
                            cx.listener(move |view, _, w, cx| {
                                view.dismiss_notice(id, cx);
                                view.show_put_back(&path, w, cx);
                            }),
                        ),
                    )
                })
                .child(
                    Description::new(("dismiss-notice", id), Role::Button, "Dismiss Notification")
                        .press(
                            close,
                            cx.listener(move |view, _, _, cx| view.dismiss_notice(id, cx)),
                        ),
                )
                .map(|card| crate::motion::toast_entry(card, id)),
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
