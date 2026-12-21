//! A reply belongs to one Chat. All open tabs in the same profile share its
//! last read timestamp, independently of their individual sidebar filters.
use super::{Context, FileManager, Path, PathBuf, Rc, preferences};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;

const SEEN: &str = "native-window/chat-replies-seen.json";

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Replies {
    baseline: String,
    replies: BTreeMap<String, String>,
}

impl Replies {
    pub(super) fn is_unread(&self, key: &str, at: &str) -> bool {
        at > self
            .replies
            .get(key)
            .map_or(self.baseline.as_str(), String::as_str)
    }

    fn load(state: &Path) -> Self {
        let path = state.join(SEEN);
        // This file grows with the number of Chats, just like the tab session.
        // An unreadable file must survive for a later retry.
        let saved = preferences::read_session::<Self>(&path);
        let writable = saved.is_ok();
        let mut seen = saved.ok().flatten().unwrap_or_default();
        if seen.baseline.is_empty() {
            seen.baseline = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            if writable && let Err(error) = preferences::write(&path, &seen) {
                eprintln!("Could not save the initial Chat read status: {error}");
            }
        }
        seen
    }
}

#[derive(Default)]
struct Profiles(BTreeMap<PathBuf, Rc<Replies>>);
impl gpui::Global for Profiles {}

impl Profiles {
    fn current(&mut self, state: &Path) -> &mut Rc<Replies> {
        self.0
            .entry(state.to_owned())
            .or_insert_with(|| Rc::new(Replies::load(state)))
    }

    fn mark(&mut self, state: &Path, key: String, at: &str) -> io::Result<Rc<Replies>> {
        let current = self.current(state);
        // A second window can act before GPUI distributes the first change.
        if !current.is_unread(&key, at) {
            return Ok(current.clone());
        }
        let path = state.join(SEEN);
        let mut next = preferences::read_session::<Replies>(&path)?.unwrap_or_default();
        if next.baseline.is_empty() {
            next.baseline.clone_from(&current.baseline);
        }
        for (id, timestamp) in &current.replies {
            if next.replies.get(id).is_none_or(|saved| saved < timestamp) {
                next.replies.insert(id.clone(), timestamp.clone());
            }
        }
        if next.is_unread(&key, at) {
            next.replies.insert(key, at.to_owned());
            preferences::write(&path, &next)?;
        }
        *current = Rc::new(next);
        Ok(current.clone())
    }
}

pub(crate) fn observe_reply_status(view: &mut FileManager, cx: &mut Context<FileManager>) {
    // The Agent can launch first. Establish the profile baseline then, before
    // any replies that may arrive while all file windows are closed.
    view.sidebar.chats_list.seen = cx.default_global::<Profiles>().current(&view.state).clone();
    if view.agent {
        return;
    }
    cx.observe_global::<Profiles>(|view, cx| {
        let Some(snapshot) = cx.global::<Profiles>().0.get(&view.state) else {
            return;
        };
        if !Rc::ptr_eq(&view.sidebar.chats_list.seen, snapshot) {
            view.sidebar.chats_list.seen = snapshot.clone();
            view.refresh_folder_activity();
            cx.notify();
        }
    })
    .detach();
}

pub(super) fn mark(
    state: &Path,
    key: String,
    at: &str,
    cx: &mut Context<FileManager>,
) -> io::Result<Rc<Replies>> {
    cx.global_mut::<Profiles>().mark(state, key, at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const FIRST: &str = "2030-01-01T00:00:01.000Z";
    const SECOND: &str = "2030-01-01T00:00:02.000Z";
    const CHAT: &str = "one/chat";
    const OTHER: &str = "two/chat";

    fn profile() -> io::Result<tempfile::TempDir> {
        let root = tempfile::tempdir()?;
        preferences::write(
            &root.path().join(SEEN),
            &serde_json::json!({
                "baseline":"2030-01-01T00:00:00.000Z",
                "replies":{}
            }),
        )?;
        Ok(root)
    }

    #[test]
    fn windows_share_only_the_read_reply_in_their_profile() -> io::Result<()> {
        let a = profile()?;
        let b = profile()?;
        let mut profiles = Profiles::default();
        let window = profiles.current(a.path()).clone();
        let other_profile = profiles.current(b.path()).clone();
        assert!(Rc::ptr_eq(&window, profiles.current(a.path())));
        assert!(window.is_unread(CHAT, FIRST));
        let seen = profiles.mark(a.path(), CHAT.into(), FIRST)?;
        assert!(!Rc::ptr_eq(&window, &seen));
        assert!(Rc::ptr_eq(&seen, profiles.current(a.path())));
        assert!(!seen.is_unread(CHAT, FIRST));
        assert!(seen.is_unread(CHAT, SECOND));
        assert!(seen.is_unread(OTHER, FIRST));
        assert!(Rc::ptr_eq(&other_profile, profiles.current(b.path())));
        assert!(other_profile.is_unread(CHAT, FIRST));
        Ok(())
    }

    #[test]
    fn stale_windows_cannot_move_a_marker_back_or_forget_other_chats() -> io::Result<()> {
        let a = profile()?;
        let mut profiles = Profiles::default();
        let latest = profiles.mark(a.path(), CHAT.into(), SECOND)?;
        let delayed = profiles.mark(a.path(), CHAT.into(), FIRST)?;
        assert!(Rc::ptr_eq(&latest, &delayed));
        profiles.mark(a.path(), OTHER.into(), FIRST)?;
        let reopened = Replies::load(a.path());
        assert!(!reopened.is_unread(CHAT, SECOND));
        assert!(!reopened.is_unread(OTHER, FIRST));
        assert!(reopened.is_unread(OTHER, SECOND));
        Ok(())
    }

    #[test]
    fn a_failed_save_keeps_the_badge_and_the_previous_file() -> io::Result<()> {
        let a = profile()?;
        let path = a.path().join(SEEN);
        let mut profiles = Profiles::default();
        let prior = profiles.current(a.path()).clone();
        fs::write(&path, b"unfinished")?;
        assert!(profiles.mark(a.path(), CHAT.into(), FIRST).is_err());
        assert!(Rc::ptr_eq(&prior, profiles.current(a.path())));
        assert!(prior.is_unread(CHAT, FIRST));
        let _ = Replies::load(a.path());
        assert_eq!(fs::read(&path)?, b"unfinished");
        preferences::write(
            &path,
            &serde_json::json!({
                "baseline":prior.baseline,
                "replies":{ "two/chat":SECOND }
            }),
        )?;
        let retried = profiles.mark(a.path(), CHAT.into(), FIRST)?;
        assert!(!retried.is_unread(CHAT, FIRST));
        assert!(!retried.is_unread(OTHER, SECOND));
        Ok(())
    }

    #[test]
    fn a_large_read_history_keeps_its_original_baseline() -> io::Result<()> {
        let a = profile()?;
        let path = a.path().join(SEEN);
        let mut seen = Replies::load(a.path());
        for i in 0..9000 {
            seen.replies.insert(format!("one/{i:0100}"), FIRST.into());
        }
        preferences::write(&path, &seen)?;
        assert!(fs::metadata(&path)?.len() > 1_048_576);
        let reopened = Replies::load(a.path());
        assert_eq!(reopened.baseline, seen.baseline);
        assert_eq!(reopened.replies, seen.replies);
        Ok(())
    }
}
