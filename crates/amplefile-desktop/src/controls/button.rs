//! Labeled app commands keep their foreground in every appearance. The kit
//! owns focus, disabling, selection, press handling, tooltips and popovers.
use crate::semantics::{Click, Description};
use accesskit::{Role, Toggled};
use gpui::{
    AnyElement, App, ClickEvent, ElementId, FocusHandle, InteractiveElement, Interactivity,
    IntoElement, ParentElement, RenderOnce, SharedString, StyleRefinement, Styled, Window, div,
    relative,
};
use gpui_component::{
    ActiveTheme, Disableable, Selectable, Sizable, Size,
    button::{Button as KitButton, ButtonVariant, ButtonVariants},
};
use std::rc::Rc;

type NodeProperties = Box<dyn FnOnce(&mut accesskit::Node)>;
type ControlEasing = fn(f32) -> f32;

#[derive(IntoElement)]
pub(crate) struct Button {
    kit: KitButton,
    id: ElementId,
    click: Option<Click>,
    semantics: Option<(Role, Option<SharedString>)>,
    accessible_properties: Option<NodeProperties>,
    accessible_parent: Option<accesskit::NodeId>,
    focus: Option<FocusHandle>,
    label: Option<SharedString>,
    children: Vec<AnyElement>,
    variant: ButtonVariant,
    designed: bool,
    disabled: bool,
    press_scale: Option<f32>,
    timing: (u64, ControlEasing),
}

impl Button {
    pub fn new(id: impl Into<ElementId>) -> Self {
        let id = id.into();
        Self {
            kit: KitButton::new(id.clone()),
            id,
            click: None,
            semantics: None,
            accessible_properties: None,
            accessible_parent: None,
            focus: None,
            label: None,
            children: Vec::new(),
            variant: ButtonVariant::Secondary,
            designed: false,
            disabled: false,
            press_scale: Some(super::CONTROL_PRESS_SCALE),
            timing: (110, crate::motion::ease_out),
        }
    }
    pub fn file_manager(id: impl Into<ElementId>) -> Self {
        Self {
            press_scale: Some(super::FILE_MANAGER_PRESS_SCALE),
            ..Self::new(id)
        }
    }
    /// Apply design-system geometry while keeping toolkit keyboard activation
    /// and the focus handle shared with menus and accessibility.
    pub fn design(mut self, size: amplefile_desktop::ui::ButtonSize) -> Self {
        self.designed = true;
        size.style(crate::appearance::ui(), self)
    }
    pub fn without_press_scale(mut self) -> Self {
        self.press_scale = None;
        self
    }
    pub fn feedback_timing(mut self, millis: u64, easing: ControlEasing) -> Self {
        self.timing = (millis, easing);
        self
    }
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    pub fn accessible(mut self) -> Self {
        self.semantics = Some((Role::Button, None));
        self
    }
    pub fn accessible_as(mut self, role: Role, label: impl Into<SharedString>) -> Self {
        self.semantics = Some((role, Some(label.into())));
        self
    }
    pub fn accessible_properties(
        mut self,
        properties: impl FnOnce(&mut accesskit::Node) + 'static,
    ) -> Self {
        self.accessible_properties = Some(Box::new(properties));
        self
    }
    pub fn accessible_focus(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }
    pub fn accessible_parent(mut self, parent: accesskit::NodeId) -> Self {
        self.accessible_parent = Some(parent);
        self
    }
    pub fn compact(mut self) -> Self {
        self.kit = self.kit.compact();
        self
    }
    pub fn ghost(mut self) -> Self {
        self.kit = self.kit.ghost();
        self.variant = ButtonVariant::Ghost;
        self
    }
    pub fn primary(self) -> Self {
        self.command_variant(ButtonVariant::Primary)
    }
    pub fn command_variant(mut self, variant: ButtonVariant) -> Self {
        self.kit = self.kit.with_variant(variant);
        self.variant = variant;
        self
    }
    pub fn tooltip(mut self, value: impl Into<SharedString>) -> Self {
        let label = value.into();
        self.kit
            .interactivity()
            .tooltip(move |_, cx| super::tooltip(label.clone(), cx));
        self
    }
    pub fn on_hover(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.kit = self.kit.on_hover(handler);
        self
    }
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        let handler: Click = Rc::new(handler);
        self.click = Some(handler.clone());
        self.kit = self.kit.on_click(move |event, w, cx| handler(event, w, cx));
        self
    }
}
impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        self.kit.style()
    }
}
impl InteractiveElement for Button {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.kit.interactivity()
    }
}
impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}
impl Sizable for Button {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.kit = self.kit.with_size(size);
        self
    }
}
impl Selectable for Button {
    fn selected(mut self, selected: bool) -> Self {
        self.kit = self.kit.selected(selected);
        self
    }
    fn is_selected(&self) -> bool {
        self.kit.is_selected()
    }
}
impl Disableable for Button {
    fn disabled(mut self, disabled: bool) -> Self {
        self.kit = self.kit.disabled(disabled);
        self.disabled = disabled;
        self
    }
}
impl Button {
    /// Resolve the same focus handle as gpui-component's Button. RenderOnce
    /// scopes keyed state by component type, and the semantic wrapper adds
    /// the control ID in front of the toolkit component.
    fn kit_focus(id: ElementId, w: &mut Window, cx: &mut App) -> FocusHandle {
        w.with_id(id.clone(), |w| {
            w.with_id(std::any::type_name::<KitButton>(), |w| {
                w.use_keyed_state(id, cx, |_, cx| cx.focus_handle())
                    .read(cx)
                    .clone()
            })
        })
    }

    pub(crate) fn dropdown_trigger(id: ElementId, w: &mut Window, cx: &mut App) -> FocusHandle {
        w.with_id(std::any::type_name::<Self>(), |w| {
            Self::kit_focus(id, w, cx)
        })
    }

    pub(crate) fn dropdown_menu(
        self,
        accessible_name: impl Into<SharedString>,
        builder: impl Fn(
            crate::menus::PopupMenu,
            &mut Window,
            &mut gpui::Context<crate::menus::PopupMenu>,
        ) -> crate::menus::PopupMenu
        + 'static,
    ) -> crate::menus::Dropdown {
        let id = self.id.clone();
        crate::menus::Dropdown::new(self, id, accessible_name, builder)
    }
}

impl RenderOnce for Button {
    fn render(mut self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.designed && matches!(self.variant, ButtonVariant::Secondary) {
            self.kit = amplefile_desktop::ui::secondary_outline(crate::appearance::ui(), self.kit);
        }
        // The kit gives the button's children the hover foreground. Pin app
        // labels to their semantic ink while preserving native disabled ink.
        let desc = self.semantics.take().and_then(|(role, label)| {
            let label = label.or_else(|| self.label.clone())?;
            let mut desc =
                Description::new(self.id.clone(), role, label.to_string()).properties(|node| {
                    if self.disabled {
                        node.set_disabled();
                    } else if role == Role::CheckBox {
                        node.set_toggled(Toggled::from(self.kit.is_selected()));
                    } else if matches!(role, Role::ListBoxOption | Role::Tab) {
                        node.set_selected(self.kit.is_selected());
                    }
                    if let Some(properties) = self.accessible_properties.take() {
                        properties(node);
                    }
                });
            if let Some(parent) = self.accessible_parent {
                desc = desc.with_parent(parent);
            }
            if !self.disabled {
                desc = if let Some(focus) = self.focus.take() {
                    desc.focused_with(focus)
                } else {
                    desc.focused_with(Self::kit_focus(self.id.clone(), w, cx))
                };
            }
            if let Some(click) = self.click.take() {
                desc = desc.click(click);
            }
            Some(desc)
        });
        if let Some(label) = self.label {
            let mut text = div().flex_none().line_height(relative(1.)).child(label);
            if !self.disabled && !self.kit.is_selected() {
                let ink = self
                    .kit
                    .style()
                    .text
                    .as_ref()
                    .and_then(|t| t.color)
                    .unwrap_or_else(|| match self.variant {
                        ButtonVariant::Primary => cx.theme().primary_foreground,
                        ButtonVariant::Danger => cx.theme().danger_foreground,
                        _ => cx.theme().secondary_foreground,
                    });
                text = text.text_color(ink);
            }
            self.kit = self.kit.child(text);
        }
        self.kit
            .interactivity()
            .set_style_transition(gpui::StyleTransition {
                easing: self.timing.1,
                ..super::transition(self.timing.0, self.press_scale.filter(|_| !self.disabled))
            });
        let button = self.kit.children(self.children);
        if let Some(desc) = desc {
            desc.wrap(button).into_any_element()
        } else {
            button.into_any_element()
        }
    }
}
