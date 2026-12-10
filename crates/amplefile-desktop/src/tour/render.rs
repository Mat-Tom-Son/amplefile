//! Measure the highlighted control in its actual layout and keep the callout inside the window.
use super::*;
use crate::semantics::{self, Description};
use accesskit::Role;
use amplefile_desktop::ui::{
    Button, ButtonSize, ButtonVariant, Chip, TourCard, TourCardKind, TourPlacement, tokens::*,
};
use gpui::{Pixels, SharedString};
impl FileManager {
    fn tour_button(
        &self,
        step: Step,
        action: Command,
        label: impl Into<SharedString>,
        primary: bool,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let accent = appearance::accent_roles();
        let index = self
            .chrome
            .tour
            .controls(step)
            .iter()
            .position(|(a, _)| *a == action)
            .unwrap_or_else(|| match action {
                Command::Suggest(index) => 1000 + index,
                _ => 999,
            });
        let example = matches!(action, Command::Suggest(_));
        let enabled = !example || self.chrome.tour.has_ready();
        let label = label.into();
        let click = cx.listener(move |s, _, w, cx| s.tour_command(step, action, w, cx));
        let ui = appearance::overlay_ui();
        let control = if example {
            Chip::render(ui, ("tour-action", index), label.clone(), !enabled)
        } else {
            Button::new(ui, ("tour-action", index), label.clone())
                .variant(if primary {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Link
                })
                .size(if primary {
                    ButtonSize::Standard
                } else {
                    ButtonSize::Link
                })
                .build()
                .into_element()
        }
        .when(
            self.chrome.tour.selected == index && self.chrome.tour.keyboard,
            |button| button.inset_outline(BORDER, gpui::rgb(accent.focus)),
        );
        let spoken = match action {
            Command::Setup(h)
            | Command::Cancel(h, _)
            | Command::Update(h)
            | Command::SubmitCode(h, _) => format!("{label} {}", h.label()),
            _ => label.to_string(),
        };
        let accessible = Description::new(("tour-action", index), Role::Button, spoken);
        if enabled {
            accessible.press(control, click).into_any_element()
        } else {
            accessible
                .properties(|node| node.set_disabled())
                .wrap(control)
                .into_any_element()
        }
    }
    pub fn tour_overlay(&mut self, w: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let step = self.visible_tour()?;
        let (title, body) = self.tour_copy(step);
        let ui = appearance::overlay_ui();
        let bounds = self.chrome.tour.container.get();
        let size = w.viewport_size();
        let width = TourCard::width(
            match step {
                Opening | Any => TourCardKind::Intro,
                Model => TourCardKind::Model,
                _ => TourCardKind::Callout,
            },
            size.width,
        );
        let anchor = self
            .chrome
            .tour
            .measured
            .get()
            .filter(|(measured, target)| {
                *measured == step
                    && target.size.width > Pixels::ZERO
                    && target.size.height > Pixels::ZERO
            })
            .map(|(_, target)| target);
        let height = self
            .chrome
            .tour
            .card
            .get()
            .filter(|(measured, _)| *measured == step)
            .map_or(TourCard::ESTIMATED_HEIGHT, |(_, height)| height);
        let placement = TourPlacement::new(size, width, height, anchor);
        let sequence = self.chrome.tour.sequence();
        let current = sequence.iter().position(|item| *item == step).unwrap_or(0);
        let dots = TourCard::progress(ui, sequence.len(), current);
        let mut content = TourCard::content(ui);
        if step == Opening {
            let art = if appearance::is_light() {
                "tour-light.png"
            } else {
                "tour-dark.png"
            };
            content = content.child(TourCard::lockup(gpui::ImageSource::Resource(
                gpui::Resource::Embedded(art.into()),
            )));
        } else {
            content = content.child(TourCard::title(ui, title));
        }
        content = content.child(semantics::text(
            "tour-copy",
            body.clone(),
            TourCard::paragraph(ui, body),
        ));
        if step == Model {
            content = content.child(self.tour_ai(cx));
        }
        if step == Make {
            let mut choices = TourCard::options()
                .child(self.tour_button(step, Command::Create, "Make the Folder", true, cx))
                .child(self.tour_button(
                    step,
                    Command::Choose,
                    "Choose Another Folder…",
                    false,
                    cx,
                ));
            if self.chrome.tour.choosing {
                for (i, (path, label, _)) in
                    self.sidebar
                        .standard
                        .iter()
                        .enumerate()
                        .filter(|(_, (path, _, _))| {
                            !self.sidebar.folders.iter().any(|f| f.root == *path)
                        })
                {
                    let p = path.clone();
                    choices = choices.child(
                        Description::new(("tour-standard", i), Role::Button, label.clone()).press(
                            Button::new(ui, ("tour-standard", i), label.clone())
                                .variant(ButtonVariant::Link)
                                .size(ButtonSize::Link)
                                .build(),
                            cx.listener(move |s, _, w, cx| s.tour_folder(p.clone(), w, cx)),
                        ),
                    );
                }
                choices = choices.child(self.tour_button(
                    step,
                    Command::Browse,
                    "Choose a Folder…",
                    false,
                    cx,
                ));
                choices = choices.child(self.tour_button(
                    step,
                    Command::NewFolder,
                    "New Folder…",
                    false,
                    cx,
                ));
            }
            content = content.child(choices);
        }
        if step == Message {
            let mut options = TourCard::options();
            for (index, label) in self.chrome.tour.prompts.iter().cloned().enumerate() {
                options = options.child(self.tour_button(
                    step,
                    Command::Suggest(index),
                    label,
                    false,
                    cx,
                ));
            }
            content = content.child(options);
        }
        let at_documents = self.tour_documents() == Some(self.nav.path.as_path());
        let listing_failed = !self.nav.loading && self.nav.unavailable;
        let problem = if listing_failed && at_documents {
            Some("AmpleFile couldn’t open Documents.")
        } else if step == Connect && listing_failed {
            Some("AmpleFile couldn’t open that folder.")
        } else {
            self.chrome.tour.error.as_deref().or_else(|| {
                (step == Connect && self.chrome.error.is_some())
                    .then_some("AmpleFile couldn’t connect this folder.")
            })
        };
        if let Some(problem) = problem {
            content = content.child(
                Description::new("tour-error", Role::Alert, problem).wrap(
                    ui.metrics
                        .text(div().mt(SPACE_8), Text::Compact)
                        .child(problem.to_owned()),
                ),
            );
        }
        let mut footer = TourCard::footer()
            .child(
                div().flex_1().child(
                    Description::new(
                        "tour-progress",
                        Role::Image,
                        self.chrome.tour.progress(step),
                    )
                    .wrap(dots),
                ),
            )
            .child(self.tour_button(step, Command::Skip, "Skip", false, cx));
        if !matches!(step, Open | Connect | Make) {
            footer = footer.child(self.tour_button(
                step,
                Command::Advance,
                self.chrome.tour.controls(step)[0].1.clone(),
                true,
                cx,
            ));
        }
        let view = cx.entity_id();
        let card_size = self.chrome.tour.card.clone();
        content = content
            .relative()
            .child(footer)
            .when(!ui.reduce_motion, |body| {
                body.capture_paint(self.chrome.tour.motion.body.clone())
            })
            .when(anchor.is_some(), |body| {
                body.child(
                    gpui::canvas(
                        move |b, w, _| {
                            if card_size.get() != Some((step, b.size.height)) {
                                card_size.set(Some((step, b.size.height)));
                                w.on_next_frame(move |_, a| a.notify(view));
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            });
        let outgoing = self.chrome.tour.motion.outgoing(w);
        let focus = match appearance::settings().accent {
            appearance::Accent::Hex(color) => color,
            appearance::Accent::System if appearance::is_light() => {
                appearance::theme::LIGHT_DEVICE_ACCENT
            }
            appearance::Accent::System => appearance::theme::DARK_DEVICE_ACCENT,
        };
        let card = TourCard::frame(div(), ui, width, placement.max_height)
            .id("tour-card")
            .relative()
            .occlude()
            .track_focus(&self.chrome.tour.focus)
            .key_context("ProductTour")
            .on_action(
                cx.listener(move |s, _: &ForwardControl, w, cx| s.tour_cycle(step, 1, w, cx)),
            )
            .on_action(
                cx.listener(move |s, _: &BackwardControl, w, cx| s.tour_cycle(step, -1, w, cx)),
            )
            .on_action(cx.listener(move |s, _: &ActivateControl, w, cx| {
                if s.chrome.tour.picker {
                    s.tour_pick_first(w, cx);
                    return;
                }
                let a = s.chrome.tour.controls(step);
                s.tour_command(step, a[s.chrome.tour.selected.min(a.len() - 1)].0, w, cx);
            }))
            .on_action(cx.listener(|s, _: &Dismiss, w, cx| s.close_tour_or_picker(w, cx)))
            .child(TourCard::scrolling_content(content, placement.max_height))
            .when_some(outgoing, |card, outgoing| {
                card.child(TourCard::outgoing_content(outgoing))
            })
            .when(
                self.chrome.tour.focus.is_focused(w)
                    && (self.chrome.tour.keyboard || step == Opening && self.chrome.tour.first),
                |card| card.child(TourCard::focus_outline(gpui::rgb(focus))),
            );
        let card = Description::new("tour-dialog", Role::Dialog, title)
            .identified_by(dialog_id())
            .modal()
            .focused_with(self.chrome.tour.focus.clone())
            .wrap(card);
        let measure = self.chrome.tour.container.clone();
        let measuring = gpui::canvas(
            move |b, w, _| {
                if measure.get() != b {
                    measure.set(b);
                    w.on_next_frame(move |_, a| a.notify(view));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        let opacity = self.chrome.tour.motion.outline(w, anchor.is_some());
        let accent = match appearance::settings().accent {
            appearance::Accent::System => appearance::theme::ACCENT,
            appearance::Accent::Hex(color) => color,
        };
        let highlight = gpui::Rgba {
            a: opacity,
            ..gpui::rgb(amplefile_core::mix_color(
                accent,
                appearance::theme::TOUR_OUTLINE_TINT,
                0.78,
            ))
        };
        let halo = gpui::Rgba {
            a: 0.14 * opacity,
            ..gpui::rgb(accent)
        };
        let live = matches!(step, Open | Connect | Chats | History | Settings)
            || (step == Message && self.chrome.tour.has_ready());
        let overlay = div()
            .absolute()
            .left(-bounds.origin.x)
            .top(-bounds.origin.y)
            .w(size.width)
            .h(size.height)
            .child(TourCard::spotlight(
                if cfg!(target_os = "linux") {
                    amplefile_desktop::ui::tokens::LINUX_TITLEBAR_HEIGHT
                } else {
                    Pixels::ZERO
                },
                anchor,
                appearance::theme::tour_backdrop(appearance::is_light()),
                highlight,
                halo,
                live,
            ))
            .children(placement.arrow(ui))
            .child(placement.place(card));
        Some(
            div()
                .absolute()
                .inset_0()
                .child(measuring)
                .child(overlay)
                .into_any_element(),
        )
    }
}
