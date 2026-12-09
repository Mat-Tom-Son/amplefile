//! Selected icon names paint above the following tiles but inside the list viewport.
use gpui::{
    AnyElement, App, Bounds, ContentMask, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Window,
};
use std::{cell::Cell, rc::Rc};

pub(super) fn deferred(child: impl IntoElement) -> AnyElement {
    let clip = Rc::new(Cell::new(None));
    let clipped = Caption {
        child: child.into_any_element(),
        clip: clip.clone(),
        capture: false,
    };
    Caption {
        child: gpui::deferred(clipped).into_any_element(),
        clip,
        capture: true,
    }
    .into_any_element()
}

struct Caption {
    child: AnyElement,
    clip: Rc<Cell<Option<Bounds<Pixels>>>>,
    capture: bool,
}

impl Caption {
    fn mask(&self) -> Option<ContentMask<Pixels>> {
        if self.capture {
            None
        } else {
            self.clip.get().map(|bounds| ContentMask { bounds })
        }
    }
}

impl IntoElement for Caption {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Caption {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // GPUI's deferred pass restores text style and offset. Capture the
        // list's content mask before handing the child to that pass.
        if self.capture {
            self.clip.set(Some(window.content_mask().bounds));
        }
        window.with_content_mask(self.mask(), |window| self.child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(self.mask(), |window| self.child.paint(window, cx));
    }
}
