use super::*;
use amplefile_core::RoleFields;
use amplefile_host::{FolderAct, HostClient, Surface};
use gpui::{FontWeight, div, rgb};
use gpui_component::{
    button::Button,
    input::{Input, InputState},
};

struct Customize {
    folder: ConnectedFolder,
    state: PathBuf,
    inputs: [Entity<InputState>; 5],
    busy: bool,
    loaded: bool,
    notice: Option<String>,
}
impl Customize {
    fn read(&mut self, w: &Window, cx: &mut Context<Self>) {
        let folder = self.folder.clone();
        let state = self.state.clone();
        let read = cx.background_executor().spawn(async move {
            let role = amplefile_core::read_role(&folder.root)
                .map(|r| r.fields)
                .unwrap_or_default();
            let worker = amplefile_core::worker_instructions(&state, &folder.id)?;
            Ok::<_, std::io::Error>([
                role.purpose.unwrap_or_default(),
                role.ask_for.unwrap_or_default().join("\n"),
                role.produces.unwrap_or_default().join("\n"),
                role.accepts.unwrap_or_default().join("\n"),
                worker,
            ])
        });
        cx.spawn_in(w, async move |this, w| {
            let result = read.await;
            let _ = this.update_in(w, |this, w, cx| {
                match result {
                    Ok(values) => {
                        for (input, value) in this.inputs.iter().zip(values) {
                            input.update(cx, |s, cx| s.set_value(value, w, cx));
                        }
                        this.loaded = true;
                    }
                    Err(e) => this.notice = Some(e.to_string()),
                }
                this.busy = false;
                cx.notify()
            });
        })
        .detach()
    }
    fn save(&mut self, role: bool, cx: &mut Context<Self>) {
        if self.busy || !self.loaded {
            return;
        }
        let text = |i: usize| self.inputs[i].read(cx).value().trim().to_string();
        let lines = |i: usize| {
            let v: Vec<_> = text(i)
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            (!v.is_empty()).then_some(v)
        };
        let act = if role {
            let purpose = text(0);
            let fields = RoleFields {
                purpose: (!purpose.is_empty()).then_some(purpose),
                ask_for: lines(1),
                produces: lines(2),
                accepts: lines(3),
            };
            if fields == RoleFields::default() {
                FolderAct::RoleClear
            } else {
                FolderAct::RoleSet(fields)
            }
        } else {
            FolderAct::WorkerInstructions {
                text: self.inputs[4].read(cx).value().to_string(),
                append: false,
            }
        };
        self.busy = true;
        self.notice = None;
        let id = self.folder.id.clone();
        let state = self.state.clone();
        let save = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.act(Uuid::new_v4(), &id, act, Surface::MainWindow)
        });
        cx.spawn(async move |this, cx| {
            let result = save.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.notice = Some(match result {
                    Ok(_) => {
                        if role {
                            "Role saved".into()
                        } else {
                            "Worker instructions saved".into()
                        }
                    }
                    Err(e) => e.to_string(),
                });
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}
impl Render for Customize {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = div()
            .id("customize")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(7.))
            .p(px(18.))
            .bg(rgb(0x202024))
            .text_color(rgb(0xf1f1f3))
            .text_size(px(13.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(17.))
                    .child(self.folder.name.clone()),
            );
        if !self.loaded {
            return body.child(self.notice.clone().unwrap_or_else(|| "Loading…".into()));
        }
        for (i, label) in [
            "Role Purpose",
            "Ask For",
            "Produces",
            "Accepts",
            "Worker Instructions",
        ]
        .into_iter()
        .enumerate()
        {
            if i == 4 {
                body = body.child(
                    Button::new("save-role")
                        .label("Save Role")
                        .on_click(cx.listener(|this, _, _, cx| this.save(true, cx))),
                );
            }
            body = body
                .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                .child(Input::new(&self.inputs[i]).w_full());
        }
        body = body.child(
            Button::new("save-instructions")
                .label("Save Worker Instructions")
                .on_click(cx.listener(|this, _, _, cx| this.save(false, cx))),
        );
        if let Some(note) = &self.notice {
            body = body.child(note.clone());
        }
        body
    }
}
pub fn open(folder: ConnectedFolder, state: PathBuf, cx: &mut App) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(510.), px(660.)),
            cx,
        ))),
        ..Default::default()
    };
    if let Err(e) = cx.open_window(options, move |w, cx| {
        w.set_window_title("Customize Connected Folder");
        let view = cx.new(|cx| {
            let mut view = Customize {
                folder,
                state,
                inputs: std::array::from_fn(|index| {
                    cx.new(|cx| {
                        if index == 0 {
                            InputState::new(w, cx)
                        } else {
                            InputState::new(w, cx).multi_line(true).rows(if index == 4 {
                                3
                            } else {
                                2
                            })
                        }
                    })
                }),
                busy: true,
                loaded: false,
                notice: None,
            };
            view.read(w, cx);
            view
        });
        cx.new(|cx| Root::new(view, w, cx))
    }) {
        eprintln!("Could not open Customize Connected Folder: {e}")
    }
}
