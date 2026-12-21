//! A single update belongs to the application, including when its last window
//! closes. Checking, downloading and authorizing a restart are separate actions.
use crate::{dialog::FileDialog, update_work::Review};
use amplefile_platform::mac_update::{
    self as platform, Availability, Download, Installation, InstallationState, Release,
};
use gpui::{App, BorrowAppContext, Context, Window};
use gpui_component::button::ButtonVariant;
use std::{
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

const PREPARATION_TIMEOUT: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Check {
    Automatic,
    Retry,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InstallStep {
    Preparing,
    Delayed,
    Staged,
    Restarting,
}

/// Once Squirrel receives an update, preparation can't reliably be cancelled.
/// Keep the private files alive, but don't restart automatically after a delay.
#[derive(Debug, PartialEq, Eq)]
enum Preparation {
    Wait,
    Delayed,
    Review,
    AwaitRestart,
    Failed,
}

fn preparation(state: InstallationState, elapsed: Duration) -> Preparation {
    let late = elapsed >= PREPARATION_TIMEOUT;
    match state {
        InstallationState::Preparing if late => Preparation::Delayed,
        InstallationState::Preparing => Preparation::Wait,
        InstallationState::Ready if late => Preparation::AwaitRestart,
        InstallationState::Ready => Preparation::Review,
        InstallationState::Failed | InstallationState::Relaunching => Preparation::Failed,
    }
}

enum Phase {
    Idle,
    Checking(Option<Indicator>),
    Current,
    ReadOnlyVolume,
    Incompatible(String, String),
    Available(Release),
    Downloading(u8),
    Ready(Download),
    Installing(Installation, InstallStep),
    CheckFailed,
    Failed(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Indicator {
    Offer(String),
    Download(u8),
    Restart,
    Installing,
    Failed,
}

impl Indicator {
    pub fn label(&self, width: f32) -> String {
        match self {
            Self::Offer(version) if width >= 242. => format!("Update AmpleFile {version}"),
            Self::Offer(_) if width >= 185. => "Update AmpleFile".into(),
            Self::Offer(_) => "App Update".into(),
            Self::Download(percent) if width >= 185. => format!("Downloading {percent}%"),
            Self::Download(percent) => format!("Update {percent}%"),
            Self::Restart if width >= 196. => "Restart to Update".into(),
            Self::Restart => "Restart".into(),
            Self::Installing => "Installing…".into(),
            Self::Failed if width >= 160. => "Update Failed".into(),
            Self::Failed => "Failed".into(),
        }
    }

    pub fn opens_about(&self) -> bool {
        matches!(self, Self::Download(_) | Self::Failed)
    }

    pub fn announce(&self) -> bool {
        matches!(self, Self::Offer(_) | Self::Restart | Self::Failed)
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Presentation {
    pub message: String,
    pub action: &'static str,
    pub enabled: bool,
    pub sidebar: Option<Indicator>,
}

impl Phase {
    fn can_check(&self, check: Check) -> bool {
        match self {
            Self::CheckFailed => true,
            Self::Idle | Self::Current | Self::ReadOnlyVolume | Self::Incompatible(..) => {
                check != Check::Retry
            }
            Self::Available(_) | Self::Failed(_) => check == Check::Manual,
            Self::Checking(_) | Self::Downloading(_) | Self::Ready(_) | Self::Installing(..) => {
                false
            }
        }
    }

    fn ready_version(&self) -> Option<&str> {
        match self {
            Self::Ready(download) => Some(download.version()),
            Self::Installing(installation, InstallStep::Staged) => Some(installation.version()),
            _ => None,
        }
    }

    fn view(&self) -> Presentation {
        let check = "Check for Updates";
        let (message, action, enabled, sidebar) = match self {
            Self::Idle => ("AmpleFile checks automatically.".into(), check, true, None),
            Self::Checking(previous) => ("Checking for updates…".into(), "Checking…", false, previous.clone()),
            Self::Current => ("AmpleFile is up to date.".into(), check, true, None),
            Self::ReadOnlyVolume => (
                "AmpleFile can’t update on a read-only disk. Quit AmpleFile, copy it to Applications if needed, then open it there.".into(),
                check,
                true,
                None,
            ),
            Self::Incompatible(version, minimum) => (
                format!("AmpleFile {version} requires macOS {minimum} or later."),
                check,
                true,
                None,
            ),
            Self::Available(release) => (
                format!("AmpleFile {} is available.", release.version()),
                "Download Update",
                true,
                Some(Indicator::Offer(release.version().into())),
            ),
            Self::Downloading(percent) => (
                format!("Downloading AmpleFile… {percent}%"),
                "Downloading…",
                false,
                Some(Indicator::Download(*percent)),
            ),
            Self::Ready(download) => (
                format!("AmpleFile {} is ready to install.", download.version()),
                "Restart to Update",
                true,
                Some(Indicator::Restart),
            ),
            Self::Installing(_, InstallStep::Delayed) => (
                "Preparing the update is taking longer than expected. AmpleFile will stay open. If preparation finishes, the update will install when you quit.".into(),
                "Preparing…",
                false,
                Some(Indicator::Installing),
            ),
            Self::Installing(installation, InstallStep::Staged) => (
                format!("AmpleFile {} will install when you quit.", installation.version()),
                "Restart to Update",
                true,
                Some(Indicator::Restart),
            ),
            Self::Installing(..) => (
                "Installing the update…".into(),
                "Installing…",
                false,
                Some(Indicator::Installing),
            ),
            Self::CheckFailed => (
                "Couldn’t check for updates. Check your connection and try again.".into(),
                "Try Again",
                true,
                None,
            ),
            Self::Failed(message) => (
                (*message).into(),
                "Try Again",
                true,
                Some(Indicator::Failed),
            ),
        };
        Presentation {
            message,
            action,
            enabled,
            sidebar,
        }
    }
}

struct RestartPrompt {
    version: String,
    state: PathBuf,
    window: gpui::AnyWindowHandle,
}

pub(super) struct Updates {
    phase: Phase,
    prompt: Weak<RestartPrompt>,
    restarting: Option<Rc<RestartPrompt>>,
    restart: Box<dyn Fn(Review)>,
}
impl gpui::Global for Updates {}

impl Updates {
    pub fn start(cx: &mut App, restart: impl Fn(Review) + 'static) {
        if !platform::enrolled() {
            return;
        }
        cx.set_global(Self {
            phase: Phase::Idle,
            prompt: Weak::new(),
            restarting: None,
            restart: Box::new(restart),
        });
        cx.on_app_quit(|cx| {
            // NSApplication terminates the process without dropping globals.
            // Release the private ZIP on a normal quit or completed handoff.
            cx.global_mut::<Self>().phase = Phase::Idle;
            std::future::ready(())
        })
        .detach();
        cx.spawn(async move |cx| {
            let executor = cx.background_executor().clone();
            executor.timer(Duration::from_secs(15)).await;
            while cx.update(|cx| Self::check(cx, Check::Automatic)).is_ok() {
                executor.timer(Duration::from_secs(4 * 60 * 60)).await;
            }
        })
        .detach();
    }

    pub fn observe<T: 'static>(cx: &mut Context<T>) {
        if platform::enrolled() {
            cx.observe_global::<Self>(|_, cx| cx.notify()).detach();
        }
    }

    pub fn view(cx: &App) -> Option<Presentation> {
        cx.try_global::<Self>().map(|update| update.phase.view())
    }

    fn set(cx: &mut App, phase: Phase) {
        cx.update_global::<Self, _>(|update, _| update.phase = phase);
    }

    pub fn check_and_show(state: &Path, cx: &mut App) {
        Self::check(cx, Check::Manual);
        cx.activate(true);
        // A menu callback already owns the active window. Use Settings'
        // deferred window routing instead of dispatching a nested action.
        crate::settings::open(
            state.to_owned(),
            crate::window_book::front_folder(cx),
            crate::settings::Page::About,
            cx,
        );
    }

    fn check(cx: &mut App, check: Check) {
        let Some(phase) = cx.try_global::<Self>().map(|update| &update.phase) else {
            return;
        };
        if !phase.can_check(check) {
            return;
        }
        let previous = phase.view().sidebar;
        Self::set(cx, Phase::Checking(previous));
        let task = cx.background_executor().spawn(async { platform::check() });
        cx.spawn(async move |cx| {
            let phase = match task.await {
                Ok(Availability::Current) => Phase::Current,
                Ok(Availability::ReadOnlyVolume) => Phase::ReadOnlyVolume,
                Ok(Availability::Available(release)) => Phase::Available(release),
                Ok(Availability::RequiresMac { version, minimum }) => {
                    Phase::Incompatible(version, minimum)
                }
                Err(_) => Phase::CheckFailed,
            };
            let retry = check == Check::Automatic && matches!(phase, Phase::CheckFailed);
            if cx.update(|cx| Self::set(cx, phase)).is_ok() && retry {
                cx.background_executor()
                    .timer(Duration::from_secs(60))
                    .await;
                let _ = cx.update(|cx| Self::check(cx, Check::Retry));
            }
        })
        .detach();
    }

    pub fn act<T: 'static>(state: &Path, window: &mut Window, cx: &mut Context<T>) {
        let Some(update) = cx.try_global::<Self>() else {
            return;
        };
        if let Some(version) = update.phase.ready_version() {
            Self::confirm(state, version.to_owned(), window, cx);
        } else if matches!(update.phase, Phase::Available(_)) {
            Self::download(cx);
        } else {
            Self::check(cx, Check::Manual);
        }
    }

    fn download(cx: &mut App) {
        let Phase::Available(release) = cx.update_global::<Self, _>(|update, _| {
            std::mem::replace(&mut update.phase, Phase::Downloading(0))
        }) else {
            unreachable!("the download action requires an offer")
        };
        let (send, progress) = async_channel::unbounded();
        let task = cx.background_executor().spawn(async move {
            let total = release.bytes();
            let mut last = 0;
            release.download(move |bytes| {
                let percent = (u128::from(bytes) * 100 / u128::from(total)) as u8;
                if percent != last {
                    last = percent;
                    let _ = send.try_send(percent);
                }
            })
        });
        cx.spawn(async move |cx| {
            while let Ok(percent) = progress.recv().await {
                if cx
                    .update(|cx| Self::set(cx, Phase::Downloading(percent)))
                    .is_err()
                {
                    return;
                }
            }
            let phase = match task.await {
                Ok(download) => Phase::Ready(download),
                Err(_) => Phase::Failed(
                    "Couldn’t download and verify the update. Your current app is unchanged.",
                ),
            };
            let _ = cx.update(|cx| Self::set(cx, phase));
        })
        .detach();
    }

    fn ready(cx: &App, version: &str) -> bool {
        cx.try_global::<Self>()
            .and_then(|update| update.phase.ready_version())
            == Some(version)
    }

    fn confirm(state: &Path, version: String, window: &mut Window, cx: &mut App) {
        // A restart affects every window. Keep a single prompt alive through
        // the background reads and let Cancel or closing the window release it.
        if let Some(prompt) = cx.global::<Self>().prompt.upgrade() {
            cx.defer(move |cx| {
                let _ = prompt
                    .window
                    .update(cx, |_, window, _| window.activate_window());
            });
            return;
        }
        let prompt = Rc::new(RestartPrompt {
            state: state.to_owned(),
            version,
            window: window.window_handle(),
        });
        cx.global_mut::<Self>().prompt = Rc::downgrade(&prompt);
        Self::review(prompt, None, window, cx);
    }

    fn review(prompt: Rc<RestartPrompt>, confirmed: Option<Rc<Review>>, window: &Window, cx: &App) {
        let state = prompt.state.clone();
        let work = cx
            .background_executor()
            .spawn(async move { Review::read(&state) });
        window
            .spawn(cx, async move |cx| {
                let current = work.await;
                let _ = cx.update(|window, cx| {
                    if !Self::ready(cx, &prompt.version) {
                        return;
                    }
                    // A different window or Automation may have started work
                    // while the person was reading the confirmation.
                    if confirmed.is_some_and(|previous| previous.covers(&current)) {
                        Self::install(prompt, current, cx);
                        return;
                    }
                    let warning = current.warning();
                    let tone = if warning.is_some() {
                        ButtonVariant::Danger
                    } else {
                        ButtonVariant::Primary
                    };
                    let staged = matches!(
                        cx.global::<Self>().phase,
                        Phase::Installing(_, InstallStep::Staged)
                    );
                    let body = restart_message(&prompt.version, warning.as_deref(), staged);
                    let reviewed = Rc::new(current);
                    FileDialog::message("Restart AmpleFile to Update?", body)
                        .confirm("Restart", tone, move |window, cx| {
                            if Self::ready(cx, &prompt.version) {
                                Self::review(prompt.clone(), Some(reviewed.clone()), window, cx);
                            }
                            true
                        })
                        .show(window, cx);
                });
            })
            .detach();
    }

    fn install(prompt: Rc<RestartPrompt>, review: Review, cx: &mut App) {
        if matches!(
            cx.global::<Self>().phase,
            Phase::Installing(_, InstallStep::Staged)
        ) {
            Self::step(cx, InstallStep::Restarting);
            cx.global_mut::<Self>().restarting = Some(prompt);
            (cx.global::<Self>().restart)(review);
            return;
        }
        let failure = Phase::Failed(
            "Couldn’t install the update. Open AmpleFile from Applications and try again.",
        );
        let Phase::Ready(download) =
            cx.update_global::<Self, _>(|u, _| std::mem::replace(&mut u.phase, failure))
        else {
            unreachable!("installation requires a confirmed download")
        };
        let Some(installation) = Installation::prepare(download) else {
            return;
        };
        let started = Instant::now();
        Self::set(cx, Phase::Installing(installation, InstallStep::Preparing));
        cx.spawn(async move |cx| {
            let executor = cx.background_executor().clone();
            loop {
                let interval = if started.elapsed() >= PREPARATION_TIMEOUT {
                    Duration::from_secs(2)
                } else {
                    Duration::from_millis(150)
                };
                executor.timer(interval).await;
                if !cx
                    .update(|cx| {
                        let update = cx.global::<Self>();
                        let Phase::Installing(installation, step) = &update.phase else {
                            return false;
                        };
                        match preparation(installation.state(), started.elapsed()) {
                            Preparation::Wait => return true,
                            Preparation::Delayed => {
                                if *step == InstallStep::Preparing {
                                    Self::step(cx, InstallStep::Delayed);
                                }
                                return true;
                            }
                            Preparation::AwaitRestart => Self::step(cx, InstallStep::Staged),
                            Preparation::Review => {
                                Self::step(cx, InstallStep::Staged);
                                // Work can also start during extraction. If the person
                                // closed the original window, leave the app open.
                                let _ = prompt.window.update(cx, |_, window, cx| {
                                    Self::review(
                                        prompt.clone(),
                                        Some(Rc::new(review.clone())),
                                        window,
                                        cx,
                                    );
                                });
                            }
                            Preparation::Failed => Self::set(
                                cx,
                                Phase::Failed(
                                    "The installer couldn’t verify or prepare the update.",
                                ),
                            ),
                        }
                        false
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn step(cx: &mut App, next: InstallStep) {
        if let Phase::Installing(_, step) = &mut cx.global_mut::<Self>().phase {
            *step = next;
        }
    }

    /// The Engine caught an admission after the last window-side review.
    /// Stay open even if the original window closed during that check.
    pub fn defer_restart(cx: &mut App, failed: bool) {
        let Some(prompt) = cx.global_mut::<Self>().restarting.take() else {
            return;
        };
        Self::step(cx, InstallStep::Staged);
        let _ = prompt.window.update(cx, |_, window, cx| {
            if failed {
                FileDialog::message(
                    "AmpleFile Couldn’t Restart",
                    "AmpleFile couldn’t check running work. Try again, or quit when you’re ready to install the update.",
                )
                .show(window, cx);
            } else {
                Self::review(prompt.clone(), None, window, cx);
            }
        });
    }

    /// Only called from the final Quit path after the Engine has drained.
    pub fn relaunch(cx: &App) -> bool {
        matches!(cx.try_global::<Self>().map(|u| &u.phase), Some(Phase::Installing(i, InstallStep::Restarting)) if i.relaunch())
    }
}

/// Once the quit path starts no AmpleFile dialog can safely own a window.
/// Run the native alert outside the GPUI update so its modal loop can reenter.
pub(super) fn restart_notice(stopped: bool) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSAlert;
    use objc2_foundation::NSString;

    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let alert = NSAlert::new(main);
    alert.setMessageText(&NSString::from_str(
        "AmpleFile Couldn’t Restart Automatically",
    ));
    let message = if stopped {
        "After AmpleFile quits, open it again from Applications and check Settings → About for the installed version."
    } else {
        "AmpleFile couldn’t confirm that its background work stopped. Give it time to finish quitting, then open AmpleFile from Applications and check Settings → About for the installed version."
    };
    alert.setInformativeText(&NSString::from_str(message));
    alert.runModal();
}

fn restart_message(version: &str, warning: Option<&str>, staged: bool) -> String {
    let mut body = if staged {
        format!(
            "AmpleFile will install version {version} when you quit. Restart now to reopen your windows."
        )
    } else {
        format!("AmpleFile will install version {version} and reopen your windows.")
    };
    // A Stop in another window can leave a draft in the session queue
    // even after all work settles. Active-work warnings already cover it.
    body.push_str("\n\n");
    body.push_str(
        warning.unwrap_or("Restarting discards any messages marked Queued or Held After Stop."),
    );
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_background_check_never_adds_noise_to_the_sidebar() {
        for phase in [
            Phase::Idle,
            Phase::Checking(None),
            Phase::Current,
            Phase::CheckFailed,
            Phase::Incompatible("2.1.0".into(), "15.0".into()),
        ] {
            let view = phase.view();
            assert!(view.sidebar.is_none());
            assert_eq!(view.enabled, !matches!(phase, Phase::Checking(_)));
        }
        assert_eq!(Phase::CheckFailed.view().action, "Try Again");
    }

    #[test]
    fn a_read_only_disk_explains_how_to_update_without_offering_a_download() {
        let phase = Phase::ReadOnlyVolume;
        let view = phase.view();
        assert!(view.message.contains("read-only") && view.message.contains("Applications"));
        assert_eq!(view.action, "Check for Updates");
        assert!(view.enabled && view.sidebar.is_none());
        assert!(phase.can_check(Check::Manual) && phase.can_check(Check::Automatic));
        assert!(!phase.can_check(Check::Retry));
    }

    #[test]
    fn progress_and_failures_open_details_and_never_restart() {
        let progress = Phase::Downloading(76).view();
        assert!(!progress.enabled);
        let indicator = progress.sidebar.unwrap();
        assert!(indicator.opens_about());
        assert!(!indicator.announce());
        assert_eq!(indicator.label(150.), "Update 76%");
        let failure = Phase::Failed("Couldn’t install the update.").view();
        assert_eq!(failure.action, "Try Again");
        let indicator = failure.sidebar.unwrap();
        assert!(indicator.announce() && indicator.opens_about());
        assert_eq!(indicator.label(210.), "Update Failed");
    }

    #[test]
    fn the_action_stays_specific_when_the_sidebar_is_narrow() {
        for (indicator, narrow, wide) in [
            (
                Indicator::Offer("2.1.0".into()),
                "App Update",
                "Update AmpleFile 2.1.0",
            ),
            (Indicator::Restart, "Restart", "Restart to Update"),
        ] {
            assert!(!indicator.opens_about());
            assert!(indicator.announce());
            assert_eq!(indicator.label(144.), narrow);
            assert_eq!(indicator.label(260.), wide);
        }
    }

    #[test]
    fn restart_warns_once_about_queued_messages_even_after_the_worker_stops() {
        let active = "The AmpleFile Agent is working. Restarting stops this work. Queued messages are dropped.";
        let unknown = Review::default().warning().unwrap();
        for staged in [false, true] {
            let idle = restart_message("2.1.0", None, staged);
            assert!(idle.contains("2.1.0") && idle.contains("Queued or Held After Stop"));
            assert_eq!(idle.contains("when you quit"), staged);
            for warning in [active, &unknown] {
                let body = restart_message("2.1.0", Some(warning), staged);
                assert!(body.contains("2.1.0") && body.ends_with(warning));
                assert_eq!(body.matches("Queued").count(), 1);
            }
        }
    }

    #[test]
    fn a_retry_never_replaces_a_transfer_or_a_download_failure() {
        let failure = Phase::Failed("Try again");
        assert!(failure.can_check(Check::Manual));
        assert!(!failure.can_check(Check::Automatic));
        assert!(!failure.can_check(Check::Retry));
        assert!(Phase::CheckFailed.can_check(Check::Retry));
        let check = Phase::Checking(failure.view().sidebar);
        assert_eq!(check.view().sidebar, Some(Indicator::Failed));
        assert!(!check.view().enabled);
        for origin in [Check::Automatic, Check::Manual, Check::Retry] {
            assert!(!check.can_check(origin));
            assert!(!Phase::Downloading(27).can_check(origin));
        }
    }

    #[test]
    fn late_installers_must_never_restart_the_app_without_a_fresh_confirmation() {
        let early = PREPARATION_TIMEOUT - Duration::from_millis(1);
        assert_eq!(
            preparation(InstallationState::Preparing, early),
            Preparation::Wait
        );
        assert_eq!(
            preparation(InstallationState::Ready, early),
            Preparation::Review
        );
        assert_eq!(
            preparation(InstallationState::Preparing, PREPARATION_TIMEOUT),
            Preparation::Delayed
        );
        assert_eq!(
            preparation(InstallationState::Ready, PREPARATION_TIMEOUT),
            Preparation::AwaitRestart
        );
        assert_eq!(
            preparation(InstallationState::Failed, PREPARATION_TIMEOUT),
            Preparation::Failed
        );
    }
}
