use super::*;
use amplefile_core::ChatMessage;
use amplefile_desktop::ui::tokens::{
    SPACE_1, SPACE_10, TRANSCRIPT_FOLLOW_DISTANCE, TRANSCRIPT_JUMP_DISTANCE, TRANSCRIPT_OVERSCAN,
};
use amplefile_engine::TurnRecord;
use gpui::{ListAlignment, ListOffset, ListState, Pixels, ScrollHandle};
use std::{cell::Cell, collections::HashSet, rc::Rc};

const SMALL_THREAD: usize = 32;
#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub enum Line {
    Portable(usize),
    Prompt(usize),
    Reply(usize),
    Error(usize),
    Working(usize),
    HistoryNotice(usize, usize),
    Compacted,
    Picture(usize, usize),
    Steps(usize),
    Queued,
    Work,
}
pub struct Transcript {
    pub focus: FocusHandle,
    pub(super) message_entrance: crate::motion::chat::Entrance,
    pub(super) reply_entrance: crate::motion::chat::Entrance,
    style_revision: u64,
    last_width: f32,
    pub compact_scroll: ScrollHandle,
    pub list: ListState,
    portable: Vec<usize>,
    persisted: HashSet<String>,
    interruptions: HashSet<String>,
    assistant_turns: HashMap<Uuid, Vec<usize>>,
    saved_turns: HashMap<usize, Uuid>,
    pub(super) latest_assistant: Option<usize>,
    pictures: HashSet<String>,
    tail: Vec<Line>,
    queued: bool,
    work: bool,
    follow: Rc<Cell<bool>>,
}
impl Transcript {
    pub fn new(focus: FocusHandle, owner: gpui::WeakEntity<FileManager>) -> Self {
        let list = ListState::new(0, ListAlignment::Bottom, TRANSCRIPT_OVERSCAN);
        let follow = Rc::new(Cell::new(true));
        let tracked = follow.clone();
        list.set_scroll_handler(move |e, _, cx| {
            if tracked.replace(!e.is_scrolled) == e.is_scrolled {
                let _ = owner.update(cx, |_, cx| cx.notify());
            }
        });
        Self {
            focus,
            message_entrance: Default::default(),
            reply_entrance: Default::default(),
            style_revision: crate::appearance::revision(),
            last_width: 0.,
            list,
            follow,
            compact_scroll: Default::default(),
            portable: vec![],
            persisted: HashSet::new(),
            interruptions: HashSet::new(),
            assistant_turns: HashMap::new(),
            saved_turns: HashMap::new(),
            latest_assistant: None,
            pictures: HashSet::new(),
            tail: vec![],
            queued: false,
            work: false,
        }
    }
    pub fn load(&mut self, messages: &[ChatMessage], turns: &[TurnRecord]) {
        self.portable = messages
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                matches!(m.role.as_str(), "user" | "assistant")
                    || m.kind.as_deref() == Some("context_compaction")
            })
            .map(|(i, _)| i)
            .collect();
        self.pictures = messages
            .iter()
            .flat_map(crate::chat_pictures::portable)
            .filter_map(|img| img.get("id")?.as_str().map(str::to_owned))
            .collect();
        self.persisted = messages.iter().map(|m| m.id.clone()).collect();
        self.assistant_turns.clear();
        self.saved_turns.clear();
        self.latest_assistant = None;
        for (index, message) in messages
            .iter()
            .enumerate()
            .filter(|(_, m)| m.role == "assistant")
        {
            if message.kind.is_none() {
                self.latest_assistant = Some(index);
            }
            if let Some(turn) = message
                .details
                .get("turnId")
                .and_then(|id| id.as_str()?.parse().ok())
            {
                self.assistant_turns.entry(turn).or_default().push(index);
                self.saved_turns.insert(index, turn);
            }
        }
        self.interruptions = messages
            .iter()
            .filter(|m| m.details.get("interruption").is_some_and(|v| v.is_object()))
            .map(|m| m.id.clone())
            .collect();
        self.tail.clear();
        self.list
            .reset(self.portable.len() + usize::from(self.queued) + usize::from(self.work));
        self.update(turns, true);
    }
    pub fn update(&mut self, turns: &[TurnRecord], jump: bool) {
        let following = jump
            || if self.virtualized() {
                self.follow.get()
            } else {
                self.compact_scroll.max_offset().height + self.compact_scroll.offset().y
                    < TRANSCRIPT_FOLLOW_DISTANCE
            };
        let prefix = self.portable.len();
        let old = self.tail.len();
        self.tail.clear();
        for (i, t) in turns.iter().enumerate() {
            if t.compaction
                && t.status == amplefile_engine::TurnStatus::Succeeded
                && !self.persisted.contains(&t.assistant_message_id())
            {
                self.tail.push(Line::Compacted);
            }
            if !t.compaction && !self.persisted.contains(&t.user_message_id()) {
                self.tail.push(Line::Prompt(i));
            }
            if !self.persisted.contains(&t.assistant_message_id())
                && t.tools.iter().any(|tool| tool.image.is_none())
            {
                self.tail.push(Line::Steps(i));
            }
            if !t.reply.is_empty() && !self.persisted.contains(&t.assistant_message_id()) {
                self.tail.push(Line::Reply(i));
            }
            if matches!(
                t.status,
                amplefile_engine::TurnStatus::Failed
                    | amplefile_engine::TurnStatus::Interrupted
                    | amplefile_engine::TurnStatus::Stopped
            ) && !self.interruptions.contains(&t.assistant_message_id())
            {
                self.tail.push(Line::Error(i));
            }
            if i + 1 == turns.len() {
                self.tail
                    .extend((0..t.history_notices.len()).map(|j| Line::HistoryNotice(i, j)));
            }
            if !t.status.is_terminal()
                && t.reply.is_empty()
                && !t.compaction
                && t.tools.iter().all(|tool| tool.image.is_some())
            {
                self.tail.push(Line::Working(i));
            }
        }
        for (i, t) in turns.iter().enumerate() {
            for (j, tool) in t.tools.iter().enumerate() {
                if let Some(image) = &tool.image
                    && !self.pictures.contains(&image.id)
                {
                    self.tail.push(Line::Picture(i, j));
                }
            }
        }
        self.list.splice(prefix..prefix + old, self.tail.len());
        if following {
            self.end();
        }
    }

    pub(super) fn show_motion(
        &mut self,
        messages: &[ChatMessage],
        turns: &[TurnRecord],
        animate: bool,
    ) {
        if !animate {
            self.message_entrance.show(None, false);
            self.reply_entrance.show(None, false);
            return;
        }
        let latest_prompt = self.tail.iter().rev().find_map(|line| match line {
            Line::Prompt(i) if !turns[*i].delegated_follow_up => Some(turns[*i].user_message_id()),
            _ => None,
        });
        let last_saved = self
            .portable
            .last()
            .map(|&i| &messages[i])
            .filter(|message| message.kind.is_none());
        let mut show_prompt = animate;
        let prompt = if let Some(id) = latest_prompt.as_deref() {
            Some(id)
        } else if let Some(message) = last_saved {
            show_prompt &= !last_saved.is_some_and(|m| {
                m.role == "assistant"
                    && turns.iter().any(|turn| turn.assistant_message_id() == m.id)
            });
            Some(message.id.as_str())
        } else {
            None
        };
        self.message_entrance.show(prompt, show_prompt);
        let latest_reply = turns.last().and_then(|turn| {
            let id = turn.assistant_message_id();
            (!self.persisted.contains(&id)
                && (!turn.status.is_terminal() || !turn.reply.is_empty()))
            .then_some(id)
        });
        self.reply_entrance.show(latest_reply.as_deref(), animate);
    }

    pub(super) fn replies_for_turn<'a>(
        &'a self,
        turn: Uuid,
        messages: &'a [ChatMessage],
    ) -> impl Iterator<Item = &'a ChatMessage> {
        self.assistant_turns
            .get(&turn)
            .into_iter()
            .flatten()
            .map(|&i| &messages[i])
    }

    pub(super) fn saved_turn(&self, index: usize) -> Option<Uuid> {
        self.saved_turns.get(&index).copied()
    }
    pub fn sync_width(&mut self, width: f32) {
        if (self.last_width - width).abs() <= 0.5 {
            return;
        }
        let first = self.last_width == 0.;
        self.last_width = width;
        if first || !self.virtualized() {
            return;
        }
        let following = self.follow.get();
        let top = self.list.logical_scroll_top();
        self.list.reset(self.len());
        if following {
            self.end();
        } else {
            self.list.scroll_to(top);
        }
    }

    pub fn update_appearance(&mut self, turns: &[TurnRecord]) {
        let revision = crate::appearance::revision();
        if revision == self.style_revision {
            return;
        }
        self.style_revision = revision;
        let following = self.follow.get();
        let top = self.list.logical_scroll_top();
        self.update(turns, false);
        self.list.reset(self.len());
        if following {
            self.end();
        } else {
            self.list.scroll_to(top);
        }
    }

    pub fn scrollbar_gutter(&self, agent: bool) -> Pixels {
        if !agent && self.compact_scroll.max_offset().height > Pixels::ZERO {
            SPACE_10
        } else {
            Pixels::ZERO
        }
    }

    /// Follow the newest message as rich text finishes layout. When overflow
    /// changes, measure the next frame at the new reading width.
    pub fn compact_view(
        &self,
        log: gpui::Stateful<gpui::Div>,
        agent: bool,
        gutter: Pixels,
    ) -> gpui::Stateful<gpui::Div> {
        let scroll = self.compact_scroll.clone();
        let overflow = scroll.clone();
        let anchor = gpui::canvas(
            move |_, _, _| {
                if scroll.max_offset().height + scroll.offset().y <= SPACE_1 {
                    scroll.scroll_to_bottom();
                }
            },
            move |_, (), window, _| {
                if !agent
                    && (overflow.max_offset().height > Pixels::ZERO) != (gutter > Pixels::ZERO)
                {
                    window.request_animation_frame();
                }
            },
        )
        .h(Pixels::ZERO)
        .flex_shrink_0();
        gpui::div()
            .id("compact-transcript")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(anchor)
            .child(log)
    }

    pub fn first(&self) {
        self.follow.set(false);
        self.list.scroll_to(ListOffset {
            item_ix: 0,
            offset_in_item: Pixels::ZERO,
        });
        self.compact_scroll.set_offset(gpui::Point::default());
    }

    pub fn page(&self, distance: Pixels) {
        if self.virtualized() {
            self.list.scroll_by(distance);
            self.follow
                .set(self.list.logical_scroll_top().item_ix >= self.list.item_count());
        } else {
            let previous = self.compact_scroll.offset();
            let max = self.compact_scroll.max_offset().height;
            self.compact_scroll.set_offset(gpui::point(
                previous.x,
                (previous.y - distance).clamp(-max, Pixels::ZERO),
            ));
        }
    }

    pub fn end(&self) {
        self.follow.set(true);
        let count = self.list.item_count();
        self.list.scroll_to(ListOffset {
            item_ix: count,
            offset_in_item: Pixels::ZERO,
        });
        self.compact_scroll.scroll_to_bottom();
    }
    pub fn away_from_latest(&self) -> bool {
        if self.virtualized() {
            !self.follow.get()
        } else {
            self.compact_scroll.max_offset().height + self.compact_scroll.offset().y
                > TRANSCRIPT_JUMP_DISTANCE
        }
    }

    pub fn virtualized(&self) -> bool {
        self.len() > SMALL_THREAD
    }
    pub fn set_queued(&mut self, queued: bool) {
        if queued != self.queued {
            let following = !self.away_from_latest();
            let messages = self.message_count();
            self.list.splice(
                messages..messages + usize::from(self.queued),
                usize::from(queued),
            );
            self.queued = queued;
            if following {
                self.end();
            }
        }
    }

    pub fn set_work(&mut self, work: bool) {
        if work != self.work {
            let following = !self.away_from_latest();
            let index = self.message_count() + usize::from(self.queued);
            self.list.splice(index..self.len(), usize::from(work));
            self.work = work;
            if following {
                self.end();
            }
        }
    }

    pub fn message_count(&self) -> usize {
        self.portable.len() + self.tail.len()
    }
    pub fn len(&self) -> usize {
        self.message_count() + usize::from(self.queued) + usize::from(self.work)
    }
    pub fn line(&self, index: usize) -> Option<Line> {
        if let Some(i) = self.portable.get(index) {
            Some(Line::Portable(*i))
        } else if index == self.message_count() && self.queued {
            Some(Line::Queued)
        } else if index == self.message_count() + usize::from(self.queued) && self.work {
            Some(Line::Work)
        } else {
            self.tail.get(index - self.portable.len()).copied()
        }
    }
}
actions!(
    chat_navigation,
    [FirstMessage, LastMessage, PageUpMessages, PageDownMessages]
);
pub fn bind(cx: &mut App) {
    crate::chat_prose::bind(cx);
    cx.bind_keys([
        KeyBinding::new("home", FirstMessage, Some("ChatTranscript")),
        KeyBinding::new("end", LastMessage, Some("ChatTranscript")),
        KeyBinding::new("pageup", PageUpMessages, Some("ChatTranscript")),
        KeyBinding::new("pagedown", PageDownMessages, Some("ChatTranscript")),
    ]);
}
