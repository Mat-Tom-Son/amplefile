use super::*;
use amplefile_host::folder_setup::{Choice, Outcome};
use gpui::Global;

#[derive(Default)]
struct Answered(Option<(PathBuf, String)>);
impl Global for Answered {}
pub fn observe(cx: &mut Context<FileManager>) {
    cx.default_global::<Answered>();
    cx.observe_global::<Answered>(|v, cx| {
        if let Some((state, id)) = &cx.global::<Answered>().0
            && v.state == *state
            && v.nav.folder.as_ref().is_some_and(|f| f.id == *id)
        {
            v.inspector.folder_panel.setup_offer = false;
            cx.notify();
        }
    })
    .detach();
}
impl FileManager {
    pub(super) fn answer_setup(&mut self, send: bool, w: &Window, cx: &mut Context<Self>) {
        if let Some(folder) = self
            .nav
            .folder
            .clone()
            .filter(|_| self.inspector.folder_panel.setup_offer)
        {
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
        if self.inspector.folder_panel.prompt_busy {
            return;
        }
        let setup = !matches!(choice, Choice::Organize);
        self.inspector.folder_panel.prompt_busy = true;
        let state = self.state.clone();
        let destination = folder.clone();
        let work = cx.background_executor().spawn(async move {
            amplefile_host::folder_setup::choose(&state, &destination, choice)
        });
        cx.spawn_in(w, async move |view, w| {
            let result = work.await;
            let _ = view.update_in(w, |v, w, cx| {
                v.inspector.folder_panel.prompt_busy = false;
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
                    Err(e) => v.chrome.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
