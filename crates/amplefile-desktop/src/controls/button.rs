//! Labeled app commands keep their foreground in every appearance. The kit
//! owns focus, disabling, selection, press handling, tooltips and popovers.
use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, Interactivity, IntoElement,
    ParentElement, RenderOnce, SharedString, StyleRefinement, Styled, Window, div, relative,
};
use gpui_component::{
    ActiveTheme, Disableable, Selectable, Sizable, Size,
    button::{Button as KitButton, ButtonRounded, ButtonVariant, ButtonVariants},
    menu::DropdownMenu,
};

#[derive(IntoElement)]
pub(crate) struct Button {
    kit: KitButton,
    label: Option<SharedString>,
    children: Vec<AnyElement>,
    variant: ButtonVariant,
    disabled: bool,
}

impl Button {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            kit: KitButton::new(id),
            label: None,
            children: Vec::new(),
            variant: ButtonVariant::Secondary,
            disabled: false,
        }
    }
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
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
    pub fn rounded(mut self, value: impl Into<ButtonRounded>) -> Self {
        self.kit = self.kit.rounded(value);
        self
    }
    pub fn tooltip(mut self, value: impl Into<SharedString>) -> Self {
        self.kit = self.kit.tooltip(value);
        self
    }
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.kit = self.kit.on_click(handler);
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
impl DropdownMenu for Button {}

impl RenderOnce for Button {
    fn render(mut self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        // The kit gives the button's children the hover foreground. Pin app
        // labels to their semantic ink while preserving native disabled ink.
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
        self.kit.children(self.children)
    }
}
