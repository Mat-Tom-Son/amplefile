//! The viewer gives visible pages the first pass, then warms the pages next to
//! the viewport. The display cache holds one bitmap per page at either quality.
use super::{
    Document, render_image,
    worker::{Cancellation, MAX_SIDE, Worker},
};
use gpui::{
    Context, Div, ListAlignment, ListState, Pixels, Render, RenderImage, Task, Window, div, img,
    list, prelude::*, px,
};
use std::{
    collections::VecDeque,
    fs::File,
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

const CACHED_PAGES: usize = 12;
const SCROLL_SETTLE: Duration = Duration::from_millis(64);

#[derive(Clone, Copy, Eq, PartialEq)]
struct Request {
    page: usize,
    side: u16,
}

struct Work {
    request: Request,
    cancellation: Arc<Cancellation>,
}

struct Page {
    request: Request,
    image: Option<Arc<RenderImage>>,
    failed: bool,
}

#[derive(Clone, Copy)]
pub(in crate::preview) struct Layout {
    width: Pixels,
    min_row: Pixels,
    scale: f32,
    default_height: Pixels,
}

impl Layout {
    pub(in crate::preview) fn for_window(window: &Window) -> Self {
        let viewport = window.viewport_size();
        Self {
            width: (viewport.width - px(134.)).clamp(px(100.), px(760.)),
            min_row: viewport.height / (CACHED_PAGES - 3) as f32,
            scale: window.scale_factor(),
            default_height: (viewport.height - px(150.)).max(px(1.)),
        }
    }

    fn size(self, ratio: f32) -> (Pixels, Pixels) {
        let width = self.width.min(px(1060.) / ratio);
        (width, width * ratio)
    }

    fn row_height(self, ratio: f32) -> Pixels {
        (self.size(ratio).1 + px(12.)).max(self.min_row)
    }

    fn first_quality(self, ratio: f32) -> u16 {
        let (width, height) = self.size(ratio);
        (f32::from(width.max(height)) * self.scale)
            .ceil()
            .clamp(1., f32::from(MAX_SIDE)) as u16
    }
}

pub(in crate::preview) struct PdfPreview {
    file: Arc<File>,
    ratios: Vec<f32>,
    idle: Option<Worker>,
    active: Option<Work>,
    pages: VecDeque<Page>,
    list: ListState,
    layout: Layout,
    position: (usize, Pixels),
    forward: bool,
    speculate_after: Instant,
    wake: Option<Task<()>>,
}

impl PdfPreview {
    pub(in crate::preview) fn new(
        document: Document,
        layout: Layout,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release(|view, cx| {
            if let Some(work) = &view.active {
                work.cancellation.cancel();
            }
            if let Some(worker) = view.idle.take() {
                cx.background_executor()
                    .spawn(async move { drop(worker) })
                    .detach();
            }
            for page in view.pages.drain(..) {
                if let Some(image) = page.image {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        let mut preview = Self {
            file: Arc::new(document.file),
            list: ListState::new(document.ratios.len(), ListAlignment::Top, px(40.)),
            ratios: document.ratios,
            idle: Some(document.worker),
            active: None,
            pages: VecDeque::with_capacity(CACHED_PAGES),
            layout,
            position: (0, px(0.)),
            forward: true,
            speculate_after: Instant::now() + SCROLL_SETTLE,
            wake: None,
        };
        let first = Request {
            page: 0,
            side: layout.first_quality(preview.ratios[0]),
        };
        preview.load(first, cx);
        preview
    }

    fn load(&mut self, request: Request, cx: &mut Context<Self>) {
        let cancellation = Arc::new(Cancellation::default());
        self.active = Some(Work {
            request,
            cancellation: cancellation.clone(),
        });
        let file = self.file.clone();
        let idle = self.idle.take();
        let render = cx.background_executor().spawn(async move {
            let mut worker = match idle {
                Some(worker) => worker,
                None => match Worker::open(&file, &cancellation) {
                    Ok((worker, _)) => worker,
                    Err(_) => return (None, None),
                },
            };
            match worker.render(request.page, request.side, &cancellation) {
                Ok(image) if !cancellation.canceled() => (Some(render_image(image)), Some(worker)),
                _ => (None, None),
            }
        });
        cx.spawn(async move |view, cx| {
            let (image, worker) = render.await;
            let _ = view.update(cx, |view, cx| {
                let canceled = view
                    .active
                    .take()
                    .is_some_and(|work| work.cancellation.canceled());
                if canceled {
                    if let Some(worker) = worker {
                        cx.background_executor()
                            .spawn(async move { drop(worker) })
                            .detach();
                    }
                } else {
                    view.idle = worker;
                    view.store(request, image, cx);
                }
                // Start the next needed bitmap while GPUI paints the completed one.
                view.schedule_for_viewport(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn store(&mut self, request: Request, image: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        let existing = self
            .pages
            .iter()
            .position(|page| page.request.page == request.page);
        let failed = image.is_none();
        if let Some(index) = existing
            && let Some(mut page) = self.pages.remove(index)
        {
            page.failed = failed;
            if image.is_some() {
                if let Some(old) = page.image.take() {
                    cx.drop_image(old, None);
                }
                page.request = request;
                page.image = image;
            }
            self.pages.push_back(page);
            return;
        }
        if self.pages.len() == CACHED_PAGES
            && let Some(Page {
                image: Some(old), ..
            }) = self.pages.pop_front()
        {
            cx.drop_image(old, None);
        }
        self.pages.push_back(Page {
            request,
            image,
            failed,
        });
    }

    fn visible(&mut self, layout: Layout, height: Pixels) -> Range<usize> {
        let top = self.list.logical_scroll_top();
        let start = top.item_ix.min(self.ratios.len() - 1);
        let position = (start, top.offset_in_item);
        if position != self.position {
            self.forward = position > self.position;
            self.position = position;
            self.speculate_after = Instant::now() + SCROLL_SETTLE;
            self.wake = None;
        }
        let mut y = -top.offset_in_item;
        let mut end = start;
        while end < self.ratios.len() && y < height {
            y += layout.row_height(self.ratios[end]);
            end += 1;
        }
        start..end.max(start + 1)
    }

    fn schedule(&mut self, layout: Layout, visible: Range<usize>, cx: &mut Context<Self>) {
        let previous = visible.start.checked_sub(1);
        let next = (visible.end < self.ratios.len()).then_some(visible.end);
        let neighbors = if self.forward {
            [next, previous]
        } else {
            [previous, next]
        };
        let first = |page| Request {
            page,
            side: layout.first_quality(self.ratios[page]),
        };
        let needs = |request: &Request| {
            self.pages
                .iter()
                .find(|entry| entry.request.page == request.page)
                .is_none_or(|entry| !entry.failed && entry.request.side < request.side)
        };
        let needed_visible = visible.clone().map(first).find(needs);
        if let Some(work) = &self.active {
            let page = work.request.page;
            let near = visible.contains(&page) || neighbors.contains(&Some(page));
            let visible_waiting = needed_visible.is_some_and(|request| request.page != page);
            if !near || (visible_waiting && !visible.contains(&page)) {
                work.cancellation.cancel();
            }
            return;
        }
        if let Some(request) = needed_visible {
            self.load(request, cx);
        } else if let Some(request) = neighbors
            .into_iter()
            .flatten()
            .map(first)
            .find(needs)
            .or_else(|| {
                visible
                    .map(|page| Request {
                        page,
                        side: MAX_SIDE,
                    })
                    .find(needs)
            })
        {
            // Let the scroll paint before adding speculative CPU work. A page
            // the person can see still starts immediately if it needs a bitmap.
            let delay = self
                .speculate_after
                .saturating_duration_since(Instant::now());
            if delay.is_zero() {
                self.load(request, cx);
            } else if self.wake.is_none() {
                self.wake = Some(cx.spawn(async move |view, cx| {
                    cx.background_executor().timer(delay).await;
                    let _ = view.update(cx, |_, cx| cx.notify());
                }));
            }
        }
    }

    fn schedule_for_viewport(&mut self, cx: &mut Context<Self>) {
        let layout = self.layout;
        let measured = self.list.viewport_bounds().size.height;
        let height = if measured > px(0.) {
            measured
        } else {
            layout.default_height
        };
        let visible = self.visible(layout, height);
        self.schedule(layout, visible, cx);
    }

    fn row(&mut self, index: usize, layout: Layout) -> Div {
        let ratio = self.ratios[index];
        let (width, height) = layout.size(ratio);
        let mut page = div()
            .w(width)
            .h(height)
            .bg(gpui::white())
            .text_color(gpui::black())
            .flex()
            .items_center()
            .justify_center();
        if let Some(slot) = self
            .pages
            .iter()
            .position(|entry| entry.request.page == index)
            && let Some(entry) = self.pages.remove(slot)
        {
            page = match &entry.image {
                Some(image) => page.child(img(image.clone()).size_full()),
                None => page.child("This PDF page could not be displayed."),
            };
            self.pages.push_back(entry);
        }
        div()
            .w_full()
            .h(layout.row_height(ratio))
            .flex()
            .items_center()
            .justify_center()
            .child(page)
    }
}

impl Render for PdfPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = Layout::for_window(window);
        if (self.layout.width, self.layout.min_row) != (layout.width, layout.min_row) {
            let top = self.list.logical_scroll_top();
            self.list.reset(self.ratios.len());
            self.list.scroll_to(top);
        }
        self.layout = layout;
        self.schedule_for_viewport(cx);
        list(
            self.list.clone(),
            cx.processor(move |view, index, _, _| view.row(index, layout).into_any_element()),
        )
        .flex_1()
        .min_h_0()
        .w_full()
    }
}
