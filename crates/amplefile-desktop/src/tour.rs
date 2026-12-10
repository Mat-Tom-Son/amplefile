//! The guided tour belongs to the front file window. Its only saved state is completion.
mod motion;
mod providers;
mod render;
use super::*;
use crate::settings::harness_setup::{self, ProviderSurface};
use amplefile_engine::{
    Harness, HarnessModels, ModelChoice, SetupAction, SetupPhase, SetupRequest,
};
use gpui::{AnyElement, Div, Global, KeyDownEvent, WeakEntity, div};
use gpui_component::input::{Input, InputEvent, InputState};
use std::{cell::Cell, fs, io, rc::Rc};

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Step {
    Opening,
    Any,
    Folders,
    Make,
    Open,
    Connect,
    Storage,
    Model,
    Message,
    Chats,
    History,
    Settings,
}
use Step::*;

pub(super) fn dialog_id() -> accesskit::NodeId {
    crate::accessibility::id("tour-dialog")
}

const FIRST: &[Step] = &[
    Opening, Any, Make, Open, Connect, Storage, Model, Message, Chats, History, Settings,
];
const RETURNING: &[Step] = &[
    Opening, Any, Folders, Model, Message, Chats, History, Settings,
];

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Command {
    Advance,
    Skip,
    Create,
    Choose,
    Browse,
    NewFolder,
    Check,
    OtherApps,
    Setup(Harness),
    Cancel(Harness, Uuid),
    Update(Harness),
    SubmitCode(Harness, Uuid),
    Models,
    Suggest(usize),
}
gpui::actions!(
    product_tour,
    [ForwardControl, BackwardControl, ActivateControl, Dismiss]
);
struct Session {
    done: bool,
    owner: Option<WeakEntity<FileManager>>,
}
impl Global for Session {}
fn marker(state: &Path) -> PathBuf {
    state.join("native-window/tour-done.json")
}
fn completed(state: &Path) -> bool {
    preferences::read::<bool>(&marker(state))
        .ok()
        .flatten()
        .unwrap_or_else(|| {
            appearance::legacy::value(state, "tour-done")
                .ok()
                .flatten()
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        })
}
pub fn initialize(state: &Path, cx: &mut App) {
    let done = completed(state);
    cx.bind_keys([
        KeyBinding::new("tab", ForwardControl, Some("ProductTour")),
        KeyBinding::new("shift-tab", BackwardControl, Some("ProductTour")),
        KeyBinding::new("enter", ActivateControl, Some("ProductTour")),
        KeyBinding::new("space", ActivateControl, Some("ProductTour")),
        KeyBinding::new("escape", Dismiss, Some("ProductTour")),
    ]);
    cx.set_global(Session { done, owner: None });
}
type MeasuredSpotlight = Rc<Cell<Option<(Step, Bounds<gpui::Pixels>)>>>;

pub struct Guide {
    pub step: Option<Step>,
    first: bool,
    target: Option<PathBuf>,
    focus: FocusHandle,
    pub selected: usize,
    serial: u64,
    busy: bool,
    error: Option<String>,
    pub(super) catalog: Option<Vec<HarnessModels>>,
    pub(super) choice: Option<ModelChoice>,
    pub(super) setup: harness_setup::Controls,
    pub(super) filter: Option<Entity<InputState>>,
    pub(super) picker: bool,
    checking: bool,
    choosing: bool,
    creating: bool,
    measured: MeasuredSpotlight,
    container: Rc<Cell<Bounds<gpui::Pixels>>>,
    card: Rc<Cell<Option<(Step, gpui::Pixels)>>>,
    motion: motion::TourMotion,
    keyboard: bool,
    check: u64,
    prompts: Vec<String>,
}
impl Guide {
    pub fn new(w: &Window, cx: &App) -> Self {
        Self {
            step: None,
            first: false,
            target: None,
            focus: cx.focus_handle(),
            selected: 0,
            serial: 0,
            busy: false,
            error: None,
            catalog: None,
            choice: None,
            setup: harness_setup::Controls::empty(w),
            filter: None,
            picker: false,
            checking: false,
            choosing: false,
            creating: false,
            measured: Default::default(),
            container: Default::default(),
            card: Default::default(),
            motion: Default::default(),
            keyboard: false,
            check: 0,
            prompts: Vec::new(),
        }
    }
    fn has_ready(&self) -> bool {
        self.catalog
            .as_ref()
            .is_some_and(|c| c.iter().any(HarnessModels::ready))
    }
    pub fn mark(&self, step: Step, cx: &Context<FileManager>) -> Option<AnyElement> {
        if self.step != Some(step) {
            return None;
        }
        let view = cx.entity_id();
        let measured = self.measured.clone();
        Some(
            gpui::canvas(
                move |b, w, _| {
                    if measured.get() != Some((step, b)) {
                        measured.set(Some((step, b)));
                        w.on_next_frame(move |_, app| app.notify(view));
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .into_any_element(),
        )
    }
    pub fn is_expected_folder(&self, p: &Path) -> bool {
        self.step == Some(Open) && self.target.as_deref() == Some(p)
    }
    pub fn opening_folder(&self, row: gpui::Stateful<Div>) -> gpui::AnyElement {
        motion::OpeningFolder::new(self.serial, row).into_any_element()
    }
    fn sequence(&self) -> &'static [Step] {
        if self.first { FIRST } else { RETURNING }
    }
    pub fn copy(&self, step: Step) -> (&'static str, String) {
        match step {
            Opening=>("AmpleFile","AmpleFile is a file manager that works with the AI agent apps on this computer, such as Claude Code and Codex, through the accounts you already have.".into()),
            Any=>("Connect Any Folder","Connect a folder on this computer to give it a Worker: an AI agent app that reads, organizes, and changes the files in that folder when you ask. Your files stay where they are and still open in your system file manager.".into()),
            Folders=>("Connected Folders","These are the folders where a Worker can work on your files.".into()),
            Make=>("Try a Folder","To try it, AmpleFile can make a folder named AmpleFile in Documents. Next, you’ll open it and connect it.".into()),
            Open=>("AmpleFile","Double-click AmpleFile to open it.".into()),
            Connect=>("Connect This Folder","Click Connect This Folder in Info to give this folder a Worker.".into()),
            Storage=>("Connected Folder","Chats are saved in this folder’s hidden .amplefile folder and move with it. AmpleFile keeps model choices and History separately on this computer.".into()),
            Model=>("AI Agent Apps",if self.catalog.is_none() && self.checking{"Checking which AI agent apps are ready…"}else if !self.has_ready(){"No AI agent app is ready to run a Chat on this computer."}else{"Workers run on these apps. The Worker Model is the model every Worker uses unless its folder has its own."}.into()),
            Message=>("Message the Worker",if self.has_ready() {"Type a request for this folder or click a suggestion to send it."}else{"Once an AI agent app is ready, you can ask the Worker to work on this folder’s files here."}.into()),
            Chats=>("Chats","Click a Chat to open it. Working means the Worker is busy, and Question means it needs your answer.".into()),
            History=>("History","Open History to see what changed in this folder and restore a file to an earlier version.".into()),
            Settings=>("Settings","Open Settings to change the Worker Model or the way the window looks.".into())
        }
    }
    pub fn focus_after_reveal(&self, w: &mut Window) {
        if self.step == Some(Open) {
            self.focus.focus(w);
        }
    }
    pub fn progress(&self, step: Step) -> String {
        let s = self.sequence();
        format!(
            "Step {} of {}",
            s.iter().position(|&v| v == step).unwrap_or(0) + 1,
            s.len()
        )
    }
    pub fn controls(&self, step: Step) -> Vec<(Command, String)> {
        use Command as C;
        let mut actions = match step {
            Opening => vec![(C::Advance, "Start Tour")],
            Make => vec![
                (C::Create, "Make the Folder"),
                (C::Choose, "Choose Another Folder…"),
            ],
            Open | Connect => vec![],
            Model => {
                let mut a = vec![(
                    C::Advance,
                    if !self.has_ready() {
                        "Set Up Later"
                    } else {
                        "Next"
                    },
                )];
                if self.has_ready() {
                    a.push((C::Models, "Worker Model"));
                }
                if let Some(catalog) = &self.catalog {
                    let setup = &self.setup;
                    for h in catalog
                        .iter()
                        .filter(|h| !harness_setup::other(h) || setup.other_open)
                    {
                        let id = h.status.harness;
                        if let Some(op) = setup
                            .states
                            .get(&id)
                            .filter(|op| op.phase != SetupPhase::Failed)
                        {
                            a.push((C::Cancel(id, op.id), "Cancel"));
                            if op.phase == SetupPhase::Code {
                                a.push((C::SubmitCode(id, op.id), "Submit Code"));
                            }
                        } else {
                            if let Some((label, _)) = harness_setup::primary_action(h) {
                                a.push((C::Setup(id), label));
                            }
                            if setup
                                .updates
                                .get(&id)
                                .is_some_and(|u| u.available_version.is_some())
                            {
                                a.push((C::Update(id), "Update"));
                            }
                        }
                    }
                    if catalog.iter().any(harness_setup::other) {
                        a.push((C::OtherApps, "Other AI Agent Apps"));
                    }
                }
                if !self.has_ready() {
                    a.push((C::Check, "Check Again"));
                }
                a
            }
            Settings => vec![(C::Advance, "Done")],
            _ => vec![(C::Advance, "Next")],
        };
        if step == Make && self.choosing {
            actions.push((C::Browse, "Choose a Folder…"));
            actions.push((C::NewFolder, "New Folder…"));
        }
        let mut actions = actions
            .into_iter()
            .map(|(command, label)| (command, label.to_owned()))
            .collect::<Vec<_>>();
        if step == Message && self.has_ready() {
            actions.extend(
                self.prompts
                    .iter()
                    .enumerate()
                    .map(|(index, label)| (C::Suggest(index), label.clone())),
            );
        }
        actions.push((C::Skip, "Skip".into()));
        actions
    }
}
impl Guide {
    pub(super) fn observe_listing(&mut self, path: &Path, entries: &file_list::Listing) {
        const MISSING_FOLDER: &str = "AmpleFile couldn’t find the folder in Documents.";
        if self.step == Some(Open)
            && let Some(target) = &self.target
            && target.parent() == Some(path)
            && entries.index(target).is_none()
            && self.error.as_deref() != Some(MISSING_FOLDER)
        {
            self.error = Some(MISSING_FOLDER.into());
        }
    }
}

impl FileManager {
    pub(super) fn tour_copy(&self, step: Step) -> (&'static str, String) {
        if step == Chats && self.sidebar.chats.is_empty() {
            (
                "Chats",
                "Your Chats will appear here when you message a Worker.".into(),
            )
        } else {
            self.chrome.tour.copy(step)
        }
    }

    pub fn visible_tour(&self) -> Option<Step> {
        self.chrome.tour.step.filter(|_| !self.chrome.tour.creating)
    }
    pub fn begin_tour(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let owner = cx.weak_entity();
        let previous = cx.global_mut::<Session>().owner.replace(owner);
        if let Some(previous) = previous.filter(|owner| owner.entity_id() != cx.entity_id()) {
            let _ = previous.update(cx, |view, cx| {
                view.chrome.tour.step = None;
                view.chrome.tour.motion = Default::default();
                view.refresh_folder_suggestions(cx);
                cx.notify();
            });
        }
        self.inspector.folder_panel.suggestion_read = None;
        self.chrome.tour.first = self.sidebar.folders.is_empty();
        self.chrome.tour.target = None;
        self.chrome.tour.catalog = None;
        self.tour_step(Opening, w, cx);
        w.refresh();
    }
    fn tour_documents(&self) -> Option<&Path> {
        self.sidebar
            .standard
            .iter()
            .find_map(|(path, _, kind)| (*kind == "documents").then_some(path.as_path()))
    }
    fn tour_step(&mut self, step: Step, w: &mut Window, cx: &mut Context<Self>) {
        if self.chrome.tour.step != Some(step) {
            self.chrome.tour.motion.change_step(w);
        }
        self.chrome.tour.step = Some(step);
        self.chrome.tour.serial += 1;
        self.chrome.tour.error = None;
        self.chrome.tour.busy = false;
        self.chrome.tour.selected = 0;
        self.chrome.tour.picker = false;
        self.chrome.tour.choosing = false;
        self.chrome.tour.creating = false;
        self.chrome.tour.keyboard = false;
        self.chrome.tour.measured.set(None);
        if step == Folders
            && self.nav.folder.is_none()
            && let Some(first) = self.sidebar.folders.first()
        {
            self.go(first.root.clone(), w, cx);
        }
        if step == Make
            && let Some(documents) = self.tour_documents()
        {
            self.go(documents.to_path_buf(), w, cx);
        }
        if matches!(step, Connect | Model | Message | History) {
            self.inspector.visible = true;
        }
        if step == Connect {
            self.show_folder_panel(false, w, cx);
        }
        if step == History {
            self.show_folder_panel(true, w, cx);
        }
        if step == Message {
            self.chrome.tour.prompts = self.tour_prompts(cx);
        }
        if step == Model {
            if self.chrome.tour.setup.codes.is_empty() {
                self.chrome.tour.setup = harness_setup::Controls::new(w, cx);
            }
            if self.chrome.tour.filter.is_none() {
                let input = cx.new(|cx| InputState::new(w, cx).placeholder("Search Models"));
                cx.subscribe(&input, |s, input, ev, cx| match ev {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { secondary: false } if s.chrome.tour.picker => {
                        let q = input.read(cx).value().trim().to_lowercase();
                        if let Some(model) = s
                            .chrome
                            .tour
                            .catalog
                            .as_ref()
                            .into_iter()
                            .flatten()
                            .filter(|h| h.ready())
                            .find_map(|h| {
                                h.models
                                    .iter()
                                    .find(|m| models::matches(h, m, &q))
                                    .map(|m| ModelChoice {
                                        id: h.status.harness,
                                        model: m.id.clone(),
                                        thinking: None,
                                    })
                            })
                        {
                            s.tour_choose_model(model, cx);
                        }
                    }
                    _ => {}
                })
                .detach();
                self.chrome.tour.filter = Some(input);
            }
            self.read_setup_states(cx);
            self.read_updates(false, cx);
            self.read_tour_apps(cx);
        }
        self.chrome.tour.focus.focus(w);
        cx.notify();
    }
    fn finish_tour(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = preferences::write(&marker(&self.state), &true) {
            self.chrome.tour.error = Some(e.to_string());
            cx.notify();
            return;
        }
        let session = cx.global_mut::<Session>();
        session.done = true;
        session.owner = None;
        self.chrome.tour.step = None;
        self.chrome.tour.motion = Default::default();
        self.chrome.tour.serial += 1;
        self.focus.focus(w);
        self.refresh_folder_suggestions(cx);
        cx.notify();
    }
    pub(super) fn advance_tour_for_location(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.agent || !self.nav.front_tab || self.nav.loading {
            return;
        }
        let Some(s) = cx.try_global::<Session>() else {
            return;
        };
        let owner = s.owner.as_ref().and_then(WeakEntity::upgrade);
        if self.chrome.tour.step.is_some()
            && !owner
                .as_ref()
                .is_some_and(|e| e.entity_id() == cx.entity_id())
        {
            self.chrome.tour.step = None;
            self.chrome.tour.motion = Default::default();
            return;
        }
        if self.chrome.tour.step.is_none() && !s.done && owner.is_none() && w.is_window_active() {
            self.begin_tour(w, cx);
        }
        if self.chrome.tour.creating
            && !self.browser.name_editor.is_open()
            && !self.browser.name_editor.busy
        {
            self.chrome.tour.creating = false;
            if let Some(f) = self.nav.folder.as_ref() {
                self.chrome.tour.target = Some(f.root.clone());
                self.tour_step(Storage, w, cx);
            } else {
                self.chrome.tour.focus.focus(w);
                cx.notify();
            }
        }
        if let Some(target) = self.chrome.tour.target.as_ref() {
            if self.chrome.tour.step == Some(Open) && self.nav.path == *target {
                self.tour_step(Connect, w, cx);
            } else if self.chrome.tour.step == Some(Connect)
                && self.nav.folder.as_ref().is_some_and(|f| f.root == *target)
            {
                self.tour_step(Storage, w, cx);
            }
        }
        self.chrome
            .tour
            .observe_listing(&self.nav.path, &self.browser.entries);
    }
    pub fn tour_command(
        &mut self,
        step: Step,
        action: Command,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chrome.tour.step != Some(step) {
            return;
        }
        use Command as C;
        match action {
            C::Skip => self.finish_tour(w, cx),
            C::Advance
                if step == Model
                    && self.chrome.tour.checking
                    && self.chrome.tour.catalog.is_none() => {}
            C::Advance => {
                let seq = self.chrome.tour.sequence();
                if let Some(next) = seq
                    .iter()
                    .position(|&v| v == step)
                    .and_then(|i| seq.get(i + 1))
                {
                    self.tour_step(*next, w, cx);
                } else {
                    self.finish_tour(w, cx);
                }
            }
            C::Create if !self.chrome.tour.busy => {
                let documents = self.tour_documents().map(Path::to_path_buf);
                let Some(documents) = documents else {
                    self.chrome.tour.error = Some("AmpleFile couldn’t open Documents.".into());
                    cx.notify();
                    return;
                };
                let state = self.state.clone();
                let ticket = self.chrome.tour.serial;
                self.chrome.tour.busy = true;
                cx.notify();
                let task=cx.background_executor().spawn(async move{
                    let target=documents.join("AmpleFile");
                    match fs::symlink_metadata(&target) {
                        Ok(m) if m.is_dir()=>{},
                        Ok(_)=>return Err(io::Error::other("A file or link named AmpleFile already exists in Documents. Choose another folder.")),
                        Err(e) if e.kind()==io::ErrorKind::NotFound=>{amplefile_host::HostClient::launch(&state)?.window_action(amplefile_host::WindowAction::Create{parent:documents,name:"AmpleFile".into(),directory:true})?;}
                        Err(e)=>return Err(e),
                    } Ok(target)
                });
                cx.spawn_in(w, async move |v, w| {
                    let result = task.await;
                    let _ = v.update_in(w, |v, w, cx| {
                        if v.chrome.tour.serial != ticket {
                            return;
                        }
                        v.chrome.tour.busy = false;
                        match result {
                            Ok(target) => {
                                let Some(parent) = target.parent().map(Path::to_path_buf) else {
                                    return;
                                };
                                v.chrome.tour.target = Some(target.clone());
                                v.nav.reveal_on_load = Some(target);
                                if v.nav.path == parent {
                                    v.load(w, cx);
                                } else {
                                    v.go(parent, w, cx);
                                }
                                v.tour_step(Open, w, cx);
                            }
                            Err(_) => {
                                v.chrome.tour.error =
                                    Some("AmpleFile couldn’t make the folder in Documents.".into());
                                cx.notify();
                            }
                        }
                    });
                })
                .detach();
            }
            C::Choose => {
                self.chrome.tour.choosing = !self.chrome.tour.choosing;
                cx.notify();
            }
            C::NewFolder => {
                self.chrome.tour.creating = true;
                self.name(file_actions::NameAction::NewConnectedFolder, w, cx);
                self.advance_tour_for_location(w, cx);
            }
            C::Browse => {
                let ticket = self.chrome.tour.serial;
                let pick =
                    crate::folder_prompt::choose(&self.state, "Choose a Folder", "Choose", w, cx);
                cx.spawn_in(w, async move |v, w| {
                    let result = pick.await;
                    let _ = v.update_in(w, |v, w, cx| {
                        if v.chrome.tour.serial != ticket {
                            return;
                        }
                        match result {
                            Ok(Some(path)) => {
                                v.chrome.tour.target = Some(path.clone());
                                v.go(path, w, cx);
                                v.tour_step(Connect, w, cx);
                            }
                            Err(_) => {
                                v.chrome.tour.error =
                                    Some("AmpleFile couldn’t open that folder.".into());
                                cx.notify();
                            }
                            _ => {}
                        }
                    });
                })
                .detach();
            }
            C::Models => {
                self.chrome.tour.picker = !self.chrome.tour.picker;
                if self.chrome.tour.picker
                    && let Some(field) = &self.chrome.tour.filter
                {
                    field.update(cx, |f, cx| {
                        f.set_value("", w, cx);
                        f.focus(w, cx)
                    });
                    let filter = field.clone();
                    let owner = cx.weak_entity();
                    w.on_next_frame(move |w, cx| {
                        if owner
                            .upgrade()
                            .is_some_and(|v| v.read(cx).chrome.tour.picker)
                        {
                            filter.update(cx, |field, cx| field.focus(w, cx));
                        }
                    });
                }
                cx.notify();
            }
            C::Check => self.check_providers(cx),
            C::OtherApps => self.toggle_other_apps(cx),
            C::Setup(h) => {
                if let Some((_, act)) = self
                    .chrome
                    .tour
                    .catalog
                    .as_ref()
                    .and_then(|c| c.iter().find(|m| m.status.harness == h))
                    .and_then(harness_setup::primary_action)
                {
                    self.request_setup(
                        h,
                        if act == SetupAction::Install {
                            SetupRequest::Install
                        } else {
                            SetupRequest::SignIn
                        },
                        cx,
                    );
                }
            }
            C::Cancel(h, id) => self.request_setup(h, SetupRequest::Cancel { id }, cx),
            C::Update(h) => {
                if let Some(version) = self
                    .provider_controls()
                    .updates
                    .get(&h)
                    .and_then(|u| u.available_version.clone())
                {
                    self.request_setup(h, SetupRequest::Update { version }, cx);
                }
            }
            C::SubmitCode(h, id) => self.submit_provider_code(h, id, w, cx),
            C::Suggest(index)
                if self.nav.folder.is_some()
                    && self.chrome.tour.has_ready()
                    && let Some(prompt) = self.chrome.tour.prompts.get(index).cloned() =>
            {
                self.send_suggestion(prompt, w, cx);
                self.tour_step(Chats, w, cx);
            }
            _ => {}
        }
    }
    fn tour_prompts(&self, cx: &App) -> Vec<String> {
        if self.reference_summary().0 == 0
            && let Some(answer) = self.completed_suggestions(cx)
            && !answer.suggestions.is_empty()
        {
            return answer.suggestions.clone();
        }
        self.suggested_requests(cx)
    }
    fn tour_folder(&mut self, p: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        self.chrome.tour.target = Some(p.clone());
        self.go(p, w, cx);
        self.tour_step(Connect, w, cx);
    }
    fn tour_cycle(&mut self, step: Step, delta: isize, w: &mut Window, cx: &mut Context<Self>) {
        let len = self.chrome.tour.controls(step).len();
        self.chrome.tour.selected =
            (self.chrome.tour.selected as isize + delta).rem_euclid(len as isize) as usize;
        self.chrome.tour.keyboard = true;
        self.chrome.tour.focus.focus(w);
        cx.notify();
    }
    fn close_tour_or_picker(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.chrome.tour.picker {
            self.chrome.tour.picker = false;
            self.chrome.tour.focus.focus(w);
            cx.notify();
        } else {
            self.finish_tour(w, cx);
        }
    }
    pub fn tour_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.visible_tour() else {
            return;
        };
        let actions = self.chrome.tour.controls(step);
        if step == Model && self.chrome.tour.picker {
            match e.keystroke.key.as_str() {
                "escape" => self.close_tour_or_picker(w, cx),
                "enter" => self.tour_pick_first(w, cx),
                _ => return,
            }
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        if step == Model
            && e.keystroke.key != "escape"
            && self
                .provider_controls()
                .codes
                .values()
                .any(|f| f.read(cx).focus_handle(cx).is_focused(w))
        {
            return;
        }
        match e.keystroke.key.as_str() {
            "escape" => self.close_tour_or_picker(w, cx),
            "tab" => {
                let n = actions.len();
                self.chrome.tour.selected = (self.chrome.tour.selected
                    + if e.keystroke.modifiers.shift {
                        n - 1
                    } else {
                        1
                    })
                    % n;
                self.chrome.tour.focus.focus(w);
                cx.notify();
            }
            "enter" | "space" if self.chrome.tour.focus.is_focused(w) => {
                self.tour_command(step, actions[self.chrome.tour.selected].0, w, cx)
            }
            _ => return,
        }
        w.prevent_default();
        cx.stop_propagation();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn released_completion_uses_the_product_origin() {
        let profile = tempfile::tempdir().unwrap();
        let path = profile.path().join("Local Storage/leveldb");
        fs::create_dir_all(&path).unwrap();
        let options = rusty_leveldb::in_memory();
        let env = options.env.clone();
        let fixture = Path::new("electron");
        let mut db = rusty_leveldb::DB::open(fixture, options).unwrap();
        db.put(
            b"_amplefile-desktop://app\0\x01amplefile.file-manager.tour-done.v1",
            b"\x01true",
        )
        .unwrap();
        db.flush().unwrap();
        drop(db);
        for file in env.children(fixture).unwrap() {
            let mut source = env.open_sequential_file(&fixture.join(&file)).unwrap();
            io::copy(&mut source, &mut fs::File::create(path.join(file)).unwrap()).unwrap();
        }
        assert!(completed(profile.path()));
        assert!(!marker(profile.path()).exists());
        let fresh = tempfile::tempdir().unwrap();
        assert!(!completed(fresh.path()));
    }
}
