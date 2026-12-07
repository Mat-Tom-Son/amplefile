use super::*;
use crate::appearance::rgb;
use amplefile_core::RoleFields;
use amplefile_host::{AppearanceAct, FolderAct, HostClient, Surface};
use gpui::{FontWeight, div};
use gpui_component::{
    button::Button,
    input::{Input, InputState},
};

struct Customize {
    focus: FocusHandle,
    folder: ConnectedFolder,
    state: PathBuf,
    inputs: [Entity<InputState>; 5],
    busy: bool,
    loaded: bool,
    notice: Option<String>,
}
impl Customize {
    fn change_appearance(&mut self, act: AppearanceAct, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        let id = self.folder.id.clone();
        let state = self.state.clone();
        let save = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.act(
                Uuid::new_v4(),
                &id,
                FolderAct::Appearance(act),
                Surface::MainWindow,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = save.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.notice = Some(match result {
                    Ok(_) => "Appearance updated".into(),
                    Err(e) => e.to_string(),
                });
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn import(&mut self, w: &Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import Appearance".into()),
        });
        cx.spawn_in(w, async move |this, w| {
            if let Ok(Ok(Some(paths))) = paths.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(w, |this, cx| {
                    this.change_appearance(
                        AppearanceAct::Apply {
                            proposal: Some(path),
                            color: None,
                            icon: None,
                            banner_image: None,
                        },
                        cx,
                    )
                });
            }
        })
        .detach()
    }
    fn appearance(&self, cx: &Context<Self>) -> gpui::Div {
        let mut swatches = div().flex().gap(px(8.));
        for (i, (label, color)) in [
            ("Rose", 0xf06485),
            ("Blue", 0x5babe2),
            ("Teal", 0x6aafb3),
            ("Green", 0x86b776),
            ("Gold", 0xe2ac56),
            ("Purple", 0xa98cda),
        ]
        .into_iter()
        .enumerate()
        {
            swatches = swatches.child(
                Button::new(("color", i))
                    .compact()
                    .tooltip(label)
                    .size(px(24.))
                    .bg(rgb(color))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_appearance(
                            AppearanceAct::Apply {
                                proposal: None,
                                color: Some(format!("#{color:06x}")),
                                icon: None,
                                banner_image: None,
                            },
                            cx,
                        )
                    })),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child("Appearance")
            .child(swatches)
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(
                        Button::new("import-appearance")
                            .compact()
                            .label("Import Appearance…")
                            .on_click(cx.listener(|this, _, w, cx| this.import(w, cx))),
                    )
                    .child(
                        Button::new("reset-appearance")
                            .compact()
                            .label("Reset")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change_appearance(AppearanceAct::Reset, cx)
                            })),
                    )
                    .child(
                        Button::new("undo-appearance")
                            .compact()
                            .label("Undo")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change_appearance(AppearanceAct::Undo, cx)
                            })),
                    ),
            )
    }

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
            .track_focus(&self.focus)
            .on_action(|_: &crate::tabs::CloseTab, w, _| w.remove_window())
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
        body = body.child(self.appearance(cx));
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
            let focus = cx.focus_handle();
            focus.focus(w);
            let mut view = Customize {
                focus,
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
