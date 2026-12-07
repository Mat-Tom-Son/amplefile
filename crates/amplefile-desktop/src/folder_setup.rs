use super::*;
use amplefile_host::folder_setup::{Choice, Outcome};
use gpui::{Global, WeakEntity};
use gpui_component::menu::{PopupMenu, PopupMenuItem};

#[derive(Default)]
struct Answered(Option<(PathBuf, String)>);
impl Global for Answered {}
pub fn observe(cx: &mut Context<FileManager>) {
    cx.default_global::<Answered>();
    cx.observe_global::<Answered>(|v, cx| {
        if let Some((state, id)) = &cx.global::<Answered>().0
            && v.state == *state
            && v.folder.as_ref().is_some_and(|f| f.id == *id)
        {
            v.extras.setup_offer = false;
            cx.notify();
        }
    })
    .detach();
}
pub fn menu(
    menu: PopupMenu,
    view: WeakEntity<FileManager>,
    folder: Option<ConnectedFolder>,
) -> PopupMenu {
    let Some(folder) = folder else {
        return menu;
    };
    menu.separator()
        .item(PopupMenuItem::new("Organize").on_click(move |_, w, cx| {
            let _ = view.update(cx, |v, cx| {
                v.folder_prompt(folder.clone(), Choice::Organize, w, cx)
            });
        }))
}
impl FileManager {
    pub(super) fn answer_setup(&mut self, send: bool, w: &Window, cx: &mut Context<Self>) {
        if let Some(folder) = self.folder.clone().filter(|_| self.extras.setup_offer) {
            self.folder_prompt(
                folder,
                if send { Choice::SetUp } else { Choice::Dismiss },
                w,
                cx,
            )
        }
    }
    pub(super) fn folder_prompt(
        &mut self,
        folder: ConnectedFolder,
        choice: Choice,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.extras.prompt_busy {
            return;
        }
        let setup = !matches!(choice, Choice::Organize);
        self.extras.prompt_busy = true;
        let state = self.state.clone();
        let destination = folder.clone();
        let work = cx.background_executor().spawn(async move {
            amplefile_host::folder_setup::choose(&state, &destination, choice)
        });
        cx.spawn_in(w, async move |view, w| {
            let result = work.await;
            let _ = view.update_in(w, |v, w, cx| {
                v.extras.prompt_busy = false;
                match result {
                    Ok(Outcome::NeedsModel) => crate::settings::open(
                        v.state.clone(),
                        Some(folder),
                        crate::settings::Page::Models,
                        cx,
                    ),
                    Ok(outcome) => {
                        if setup {
                            cx.set_global(Answered(Some((v.state.clone(), folder.id.clone()))));
                        }
                        if let Outcome::Started(record) = outcome {
                            v.visit_chat(folder, record.request.chat_id, w, cx);
                        }
                    }
                    Err(e) => v.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
