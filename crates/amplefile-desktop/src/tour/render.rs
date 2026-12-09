//! Measure the highlighted control in its actual layout and keep the callout inside the window.
use super::*;
use crate::appearance::theme::Color;
use crate::controls::ControlFeedback;
use crate::semantics::{self, Description};
use accesskit::Role;
use gpui::SharedString;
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
            .tour
            .controls(step)
            .iter()
            .position(|(a, _)| *a == action)
            .unwrap_or_else(|| match action {
                Command::Suggest(index) => 1000 + index,
                _ => 999,
            });
        let example = matches!(action, Command::Suggest(_));
        let enabled = !example || self.tour.has_ready();
        let label = label.into();
        let click = cx.listener(move |s, _, w, cx| s.tour_command(step, action, w, cx));
        let control = div()
            .id(("tour-action", index))
            .px(px(11.))
            .h(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .text_size(px(13.))
            .map(|b| {
                if !enabled {
                    b.bg(crate::appearance::rgb(Color::Button)).opacity(0.45)
                } else if example {
                    b.file_manager_feedback(Some(crate::appearance::rgb(Color::Button)))
                } else if primary {
                    b.file_manager_feedback(Some(gpui::rgb(accent.solid)))
                        .text_color(gpui::rgb(accent.on_solid))
                } else {
                    b.file_manager_feedback(None)
                }
            })
            .when(!primary, |b| b.text_color(gpui::rgb(accent.text)))
            .when(self.tour.selected == index && self.tour.keyboard, |b| {
                b.border_1().border_color(gpui::rgb(accent.focus))
            })
            .child(label.clone());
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
        let bounds = self.tour.container.get();
        let (ow, oh) = if bounds.size.width > px(0.) {
            (f32::from(bounds.size.width), f32::from(bounds.size.height))
        } else {
            (
                f32::from(w.viewport_size().width),
                f32::from(w.viewport_size().height) - 34.,
            )
        };
        let width = match step {
            Model => 430_f32,
            Opening | Any => 356.,
            _ => 312.,
        }
        .min((ow - 24.).max(100.));
        let measured = self
            .tour
            .card
            .get()
            .filter(|(s, _)| s == &step)
            .map(|(_, h)| f32::from(h))
            .unwrap_or(180.);
        let height = measured.min((oh - 24.).max(100.));
        let anchor = self
            .tour
            .measured
            .get()
            .filter(|(s, _)| s == &step)
            .map(|(_, b)| {
                let point = b.origin - bounds.origin;
                (
                    f32::from(point.x) - 3.,
                    f32::from(point.y) - 3.,
                    f32::from(b.size.width) + 6.,
                    f32::from(b.size.height) + 6.,
                )
            });
        let (left, top) = match anchor {
            Some((x, y, sw, _)) if step == Model => (x + sw / 2. - width / 2., y - height - 16.),
            Some((x, y, w, h)) => {
                let cx = x + w / 2.;
                let cy = y + h / 2.;
                if ow - (x + w) > width + 28. && cy >= 24. && cy <= oh - 24. {
                    (x + w + 16., cy - height / 2.)
                } else if x > width + 28. && cy >= 24. && cy <= oh - 24. {
                    (x - width - 16., cy - height / 2.)
                } else if y > oh - y - h {
                    (cx - width / 2., y - height - 16.)
                } else {
                    (cx - width / 2., y + h + 16.)
                }
            }
            None => ((ow - width) / 2., (oh - height) / 2.),
        };
        let left = left.clamp(12., (ow - width - 12.).max(12.));
        let top = top.clamp(12., (oh - height - 12.).max(12.));
        let accent = appearance::accent_roles();
        let seq = self.tour.sequence();
        let mut dots = div().flex().items_center().gap(px(4.)).flex_1();
        for item in seq {
            dots = dots.child(div().size(px(5.)).rounded_full().bg(if *item == step {
                gpui::rgb(accent.solid)
            } else {
                crate::appearance::rgb(Color::ButtonHover)
            }));
        }
        let mut content = div().flex().flex_col().gap(px(6.)).p(px(20.));
        if step == Opening {
            content = content.child(
                gpui::img(gpui::ImageSource::Resource(gpui::Resource::Embedded(
                    if appearance::is_light() {
                        "tour-light.png"
                    } else {
                        "tour-dark.png"
                    }
                    .into(),
                )))
                .w(px(148.))
                .h(px(28.))
                .mb(px(10.)),
            );
        } else {
            content = content.child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(17.))
                    .child(title),
            );
        }
        content = content.child(semantics::text(
            "tour-copy",
            body.clone(),
            div()
                .text_color(crate::appearance::rgb(Color::TextMuted))
                .text_size(px(13.))
                .line_height(px(19.))
                .child(body),
        ));
        if step == Model {
            content = content.child(self.tour_ai(cx));
        }
        if step == Make {
            let mut choices = div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .mt(px(6.))
                .child(self.tour_button(step, Command::Create, "Make the Folder", true, cx))
                .child(self.tour_button(
                    step,
                    Command::Choose,
                    "Choose Another Folder…",
                    false,
                    cx,
                ));
            if self.tour.choosing {
                for (i, (path, label, _)) in self
                    .standard
                    .iter()
                    .enumerate()
                    .filter(|(_, (path, _, _))| !self.folders.iter().any(|f| f.root == *path))
                {
                    let p = path.clone();
                    choices = choices.child(
                        crate::controls::Button::file_manager(("tour-standard", i))
                            .compact()
                            .label(label.clone())
                            .accessible()
                            .on_click(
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
            let mut options = div().flex().flex_wrap().gap(px(6.)).mt(px(6.));
            for (index, label) in self.tour.prompts.iter().cloned().enumerate() {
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
        let at_documents = self.tour_documents() == Some(self.path.as_path());
        let listing_failed = !self.loading && self.folder_unavailable;
        let problem = if listing_failed && at_documents {
            Some("AmpleFile couldn’t open Documents.")
        } else if step == Connect && listing_failed {
            Some("AmpleFile couldn’t open that folder.")
        } else {
            self.tour.error.as_deref().or_else(|| {
                (step == Connect && self.error.is_some())
                    .then_some("AmpleFile couldn’t connect this folder.")
            })
        };
        if let Some(problem) = problem {
            content = content.child(
                Description::new("tour-error", Role::Alert, problem)
                    .wrap(div().text_size(px(12.)).child(problem.to_owned())),
            );
        }
        let mut footer = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .mt(px(12.))
            .child(semantics::text(
                "tour-progress",
                self.tour.progress(step),
                dots,
            ))
            .child(self.tour_button(step, Command::Skip, "Skip", false, cx));
        if !matches!(step, Open | Connect | Make) {
            footer = footer.child(self.tour_button(
                step,
                Command::Advance,
                self.tour.controls(step)[0].1.clone(),
                true,
                cx,
            ));
        }
        content = content
            .child(footer)
            .bg(crate::appearance::rgb(Color::Sidebar))
            .when(!appearance::reduce_motion(), |body| {
                body.capture_paint(self.tour.motion.body.clone())
            });
        let outgoing = self.tour.motion.outgoing(w);
        let view = cx.entity_id();
        let card_size = self.tour.card.clone();
        let card = div()
            .id("tour-card")
            .relative()
            .occlude()
            .track_focus(&self.tour.focus)
            .key_context("ProductTour")
            .on_action(
                cx.listener(move |s, _: &ForwardControl, w, cx| s.tour_cycle(step, 1, w, cx)),
            )
            .on_action(
                cx.listener(move |s, _: &BackwardControl, w, cx| s.tour_cycle(step, -1, w, cx)),
            )
            .on_action(cx.listener(move |s, _: &ActivateControl, w, cx| {
                if s.tour.picker {
                    s.tour_pick_first(w, cx);
                    return;
                }
                let a = s.tour.controls(step);
                s.tour_command(step, a[s.tour.selected.min(a.len() - 1)].0, w, cx);
            }))
            .on_action(cx.listener(|s, _: &Dismiss, w, cx| s.close_tour_or_picker(w, cx)))
            .w(px(width))
            .max_h(px((oh - 24.).max(100.)))
            .overflow_y_scroll()
            .rounded(px(13.))
            .shadow_lg()
            .border_1()
            .border_color(crate::appearance::rgb(Color::Border))
            .bg(crate::appearance::rgb(Color::Sidebar))
            .text_color(crate::appearance::rgb(Color::Text))
            .child(content)
            .when_some(outgoing, |card, outgoing| {
                card.child(div().absolute().inset_0().overflow_hidden().child(outgoing))
            })
            .when(anchor.is_some(), |card| {
                card.child(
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
        let card = Description::new("tour-dialog", Role::Dialog, title)
            .identified_by(dialog_id())
            .modal()
            .focused_with(self.tour.focus.clone())
            .wrap(card);
        let measure = self.tour.container.clone();
        let mut shell = div().absolute().inset_0().child(
            gpui::canvas(
                move |b, w, _| {
                    if measure.get() != b {
                        measure.set(b);
                        w.on_next_frame(move |_, a| a.notify(view));
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        );
        let shade = || {
            div()
                .absolute()
                .occlude()
                .bg(appearance::theme::tour_backdrop(appearance::is_light()))
        };
        let outline_opacity = self.tour.motion.outline(w, anchor.is_some());
        if let Some((x, y, sw, sh)) = anchor {
            shell = shell
                .child(shade().top_0().left_0().right_0().h(px(y.max(0.))))
                .child(shade().top(px(y + sh)).bottom_0().left_0().right_0())
                .child(shade().left_0().top(px(y)).w(px(x.max(0.))).h(px(sh)))
                .child(shade().left(px(x + sw)).right_0().top(px(y)).h(px(sh)))
                .child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(sw))
                        .h(px(sh))
                        .rounded(px(8.))
                        .when(
                            !matches!(step, Open | Connect | Chats | History | Settings)
                                && !(step == Message && self.tour.has_ready()),
                            |ring| ring.occlude(),
                        )
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded(px(8.))
                                .opacity(outline_opacity)
                                .map(|mut outline| {
                                    let shadow = |spread, color: gpui::Rgba| gpui::BoxShadow {
                                        color: color.into(),
                                        offset: gpui::point(px(0.), px(0.)),
                                        blur_radius: px(0.),
                                        spread_radius: px(spread),
                                    };
                                    outline.style().box_shadow = Some(vec![
                                        shadow(
                                            5.,
                                            gpui::Rgba {
                                                a: 0.14,
                                                ..gpui::rgb(accent.solid)
                                            },
                                        ),
                                        shadow(
                                            2.,
                                            gpui::rgb(amplefile_core::mix_color(
                                                accent.solid,
                                                appearance::theme::TOUR_OUTLINE_TINT,
                                                0.78,
                                            )),
                                        ),
                                    ]);
                                    outline
                                }),
                        ),
                );
        } else {
            shell = shell.child(shade().inset_0());
        }
        if let Some((x, y, sw, sh)) = anchor {
            let ax = (x + sw / 2.).clamp(left + 15., left + width - 15.);
            let ay = (y + sh / 2.).clamp(top + 15., top + height - 15.);
            let triangle = if top + height <= y {
                Some([
                    (ax - 7., top + height - 1.),
                    (ax, top + height + 6.),
                    (ax + 7., top + height - 1.),
                ])
            } else if top >= y + sh {
                Some([(ax - 7., top + 1.), (ax, top - 6.), (ax + 7., top + 1.)])
            } else if left >= x + sw {
                Some([(left + 1., ay - 7.), (left - 6., ay), (left + 1., ay + 7.)])
            } else if left + width <= x {
                Some([
                    (left + width - 1., ay - 7.),
                    (left + width + 6., ay),
                    (left + width - 1., ay + 7.),
                ])
            } else {
                None
            };
            if let Some(points) = triangle {
                shell = shell.child(
                    gpui::canvas(
                        |_, _, _| {},
                        move |b, _, w, _| {
                            let mut p = gpui::PathBuilder::fill();
                            let coords = points
                                .map(|(x, y)| gpui::point(b.origin.x + px(x), b.origin.y + px(y)));
                            p.add_polygon(&coords, true);
                            if let Ok(p) = p.build() {
                                w.paint_path(p, crate::appearance::rgb(Color::Sidebar));
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                );
            }
        }
        let position = div().absolute().map(|position| {
            if anchor.is_some() {
                position.left(px(left)).top(px(top))
            } else {
                // Center from the card's actual layout height on its first
                // paint, including when animations are suppressed.
                position.inset_0().flex().items_center().justify_center()
            }
        });
        Some(shell.child(position.child(card)).into_any_element())
    }
}
