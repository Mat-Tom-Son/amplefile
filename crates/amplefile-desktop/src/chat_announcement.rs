use super::FileManager;
use amplefile_engine::{ChatWorkState, TurnStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Working,
    Replied,
    Partial,
    Question,
    WaitingWorker,
    HandedOff,
    Failed,
    Stopped,
}

impl Phase {
    fn message(self) -> &'static str {
        match self {
            Self::Working => "is working.",
            Self::Replied => "replied.",
            Self::Partial => "finished part of the work.",
            Self::Question => "has a question for you.",
            Self::WaitingWorker => "is waiting for another Worker.",
            Self::HandedOff => "handed work to Connected Folders and is waiting on it.",
            Self::Failed => "could not finish.",
            Self::Stopped => "stopped.",
        }
    }
}

#[derive(Default)]
pub(crate) struct State {
    seen: Option<Phase>,
    spoken: Option<Phase>,
}

impl State {
    fn observe(&mut self, phase: Phase) {
        let previous = self.seen.replace(phase);
        if let Some(previous) = previous
            && previous != phase
            && (phase == Phase::Working
                || matches!(
                    previous,
                    Phase::Working | Phase::HandedOff | Phase::WaitingWorker
                ))
        {
            self.spoken = Some(phase);
        }
    }
}

impl FileManager {
    fn announcement_phase(&self) -> Option<Phase> {
        if self.chat.opening || self.chat.unavailable {
            return None;
        }
        let latest = self.chat.turns.last();
        if !self.chat.questions.rows.is_empty()
            || latest.is_some_and(|turn| !turn.status.is_terminal() && turn.interaction.is_some())
        {
            return Some(Phase::Question);
        }
        if self.chat.running().is_some() {
            return Some(Phase::Working);
        }
        if let Some(work) = self.chat.questions.work.as_ref()
            && latest.is_none_or(|turn| turn.request.id == work.task_id)
        {
            let phase = match work.state {
                ChatWorkState::Working => Some(Phase::Working),
                ChatWorkState::Waiting if work.question_count > 0 => Some(Phase::Question),
                ChatWorkState::Waiting => Some(Phase::WaitingWorker),
                ChatWorkState::HandedOff => Some(Phase::HandedOff),
                ChatWorkState::Done => Some(Phase::Replied),
                ChatWorkState::Partial => Some(Phase::Partial),
                ChatWorkState::Failed => Some(Phase::Failed),
                ChatWorkState::Stopped | ChatWorkState::Expired => Some(Phase::Stopped),
                ChatWorkState::Unknown => None,
            };
            if phase.is_some() {
                return phase;
            }
        }
        latest.map(|turn| match turn.status {
            TurnStatus::Running => Phase::Working,
            TurnStatus::Succeeded => Phase::Replied,
            TurnStatus::Failed | TurnStatus::Interrupted => Phase::Failed,
            TurnStatus::Stopped => Phase::Stopped,
        })
    }

    pub(super) fn announcement_label(&mut self) -> Option<String> {
        // Keep the last published text mounted for ordinary repainting. Clearing
        // the Chat also clears its baseline and starts a new live region.
        let phase = self.announcement_phase()?;
        self.chat.announcement.observe(phase);
        let phase = self.chat.announcement.spoken?;
        let speaker = if self.agent {
            "The AmpleFile Agent"
        } else {
            "The Worker"
        };
        Some(format!("{speaker} {}", phase.message()))
    }
}

#[cfg(test)]
mod tests {
    use super::{Phase, State};

    #[test]
    fn opening_a_chat_is_quiet_but_new_work_announces_each_outcome() {
        for (ending, text) in [
            (Phase::Replied, "replied."),
            (Phase::Partial, "finished part of the work."),
            (Phase::Question, "has a question for you."),
            (Phase::WaitingWorker, "is waiting for another Worker."),
            (
                Phase::HandedOff,
                "handed work to Connected Folders and is waiting on it.",
            ),
            (Phase::Failed, "could not finish."),
            (Phase::Stopped, "stopped."),
        ] {
            let mut state = State::default();
            state.observe(ending);
            assert_eq!(state.spoken, None);
            state.observe(Phase::Working);
            assert_eq!(state.spoken.map(Phase::message), Some("is working."));
            state.observe(ending);
            assert_eq!(state.spoken.map(Phase::message), Some(text));
        }
    }
}
