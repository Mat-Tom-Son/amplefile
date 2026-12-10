//! The viewer gives visible pages the first pass, then warms the pages next to
//! the viewport. The display cache holds one bitmap per page at either quality.
use super::{
    Document, render_image,
    worker::{Cancellation, MAX_SIDE, Worker},
};
use amplefile_desktop::ui::tokens;
use gpui::{
    Context, Div, ListAlignment, ListOffset, ListState, Pixels, Render, RenderImage, Task, Window,
    div, img, list, prelude::*,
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
    was_visible: bool,
}

struct Page {
    request: Request,
    image: Arc<RenderImage>,
}

struct PageCache {
    images: VecDeque<Page>,
    failed: Vec<bool>,
}

impl PageCache {
    fn new(count: usize) -> Self {
        Self {
            images: VecDeque::with_capacity(CACHED_PAGES),
            failed: vec![false; count],
        }
    }

    fn get(&self, index: usize) -> Option<&Page> {
        self.images.iter().find(|entry| entry.request.page == index)
    }

    fn take(&mut self, index: usize) -> Option<Page> {
        let slot = self
            .images
            .iter()
            .position(|entry| entry.request.page == index)?;
        self.images.remove(slot)
    }

    fn touch(&mut self, index: usize) -> Option<&Page> {
        let page = self.take(index)?;
        self.images.push_back(page);
        self.images.back()
    }

    fn store(
        &mut self,
        request: Request,
        image: Option<Arc<RenderImage>>,
    ) -> Option<Arc<RenderImage>> {
        let Some(image) = image else {
            self.failed[request.page] = true;
            return None;
        };
        let replaced = self.take(request.page);
        let old = if self.images.len() == CACHED_PAGES {
            self.images.pop_front()
        } else {
            replaced
        };
        self.images.push_back(Page { request, image });
        old.map(|page| page.image)
    }
}

impl Work {
    fn update_visibility(
        &mut self,
        visible: &Range<usize>,
        neighbors: [Option<usize>; 2],
        waiting: bool,
    ) {
        let page = self.request.page;
        if visible.contains(&page) {
            self.was_visible = true;
        } else if self.was_visible || waiting || !neighbors.contains(&Some(page)) {
            self.cancellation.cancel();
        }
    }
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
            width: (viewport.width - tokens::PDF_VIEWPORT_FALLBACK_SIDE)
                .clamp(tokens::PDF_VIEWPORT_FALLBACK_WIDTH, tokens::PREVIEW_WIDTH),
            min_row: viewport.height / (CACHED_PAGES - 3) as f32,
            scale: window.scale_factor(),
            default_height: (viewport.height - tokens::PDF_VIEWPORT_FALLBACK_VERTICAL)
                .max(tokens::BORDER),
        }
    }

    fn size(self, ratio: f32) -> (Pixels, Pixels) {
        let width = self.width.min(tokens::PDF_PAGE_HEIGHT_LIMIT / ratio);
        (width, width * ratio)
    }

    fn row_height(self, ratio: f32) -> Pixels {
        (self.size(ratio).1 + tokens::SPACE_12).max(self.min_row)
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
    pages: PageCache,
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
            for page in view.pages.images.drain(..) {
                cx.drop_image(page.image, None);
            }
        })
        .detach();
        let mut preview = Self {
            file: Arc::new(document.file),
            list: ListState::new(
                document.ratios.len(),
                ListAlignment::Top,
                tokens::PREVIEW_HEADER_HEIGHT,
            ),
            pages: PageCache::new(document.ratios.len()),
            ratios: document.ratios,
            idle: Some(document.worker),
            active: None,
            layout,
            position: (0, Pixels::ZERO),
            forward: true,
            speculate_after: Instant::now() + SCROLL_SETTLE,
            wake: None,
        };
        let first = Request {
            page: 0,
            side: layout.first_quality(preview.ratios[0]),
        };
        preview.load(first, true, cx);
        preview
    }

    fn load(&mut self, request: Request, visible: bool, cx: &mut Context<Self>) {
        let cancellation = Arc::new(Cancellation::default());
        self.active = Some(Work {
            request,
            cancellation: cancellation.clone(),
            was_visible: visible,
        });
        let file = self.file.clone();
        let idle = self.idle.take();
        let render = cx.background_executor().spawn(async move {
            match Worker::load_page(idle, &file, request.page, request.side, &cancellation) {
                Ok((image, worker)) if !cancellation.canceled() => {
                    (Some(render_image(image)), Some(worker))
                }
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
                    if let Some(old) = view.pages.store(request, image) {
                        cx.drop_image(old, None);
                    }
                }
                // Start the next needed bitmap while GPUI paints the completed one.
                view.schedule_for_viewport(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::preview) fn scroll(
        &mut self,
        direction: f32,
        page: bool,
        cx: &mut Context<Self>,
    ) {
        let measured = self.list.viewport_bounds().size.height;
        let height = if measured > Pixels::ZERO {
            measured
        } else {
            self.layout.default_height
        };
        let step = if page {
            (height - tokens::PREVIEW_HEADER_HEIGHT).max(tokens::PREVIEW_HEADER_HEIGHT)
        } else {
            tokens::PREVIEW_HEADER_HEIGHT
        };
        let row_height = |index: usize| self.layout.row_height(self.ratios[index]);
        let top = shift_rows(
            self.list.logical_scroll_top(),
            step * direction,
            self.ratios.len(),
            row_height,
        );
        let bottom = shift_rows(
            ListOffset {
                item_ix: self.ratios.len(),
                offset_in_item: Pixels::ZERO,
            },
            -height,
            self.ratios.len(),
            row_height,
        );
        let position = |offset: &ListOffset| (offset.item_ix, offset.offset_in_item);
        self.list.scroll_to(if position(&top) > position(&bottom) {
            bottom
        } else {
            top
        });
        self.schedule_for_viewport(cx);
        cx.notify();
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
            !self.pages.failed[request.page]
                && self
                    .pages
                    .get(request.page)
                    .is_none_or(|entry| entry.request.side < request.side)
        };
        let needed_visible = visible.clone().map(first).find(needs);
        if let Some(work) = &mut self.active {
            work.update_visibility(&visible, neighbors, needed_visible.is_some());
            return;
        }
        if let Some(request) = needed_visible {
            self.load(request, true, cx);
        } else if let Some(request) = neighbors
            .into_iter()
            .flatten()
            .map(first)
            .find(needs)
            .or_else(|| {
                visible
                    .clone()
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
                self.load(request, visible.contains(&request.page), cx);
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
        let height = if measured > Pixels::ZERO {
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
        if let Some(entry) = self.pages.touch(index) {
            page = page.child(img(entry.image.clone()).size_full());
        } else if self.pages.failed[index] {
            page = page.child("This PDF page could not be displayed.");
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

fn shift_rows(
    top: ListOffset,
    delta: Pixels,
    count: usize,
    height: impl Fn(usize) -> Pixels,
) -> ListOffset {
    let mut item_ix = top.item_ix.min(count);
    let mut offset = top.offset_in_item + delta;
    while offset < Pixels::ZERO && item_ix > 0 {
        item_ix -= 1;
        offset += height(item_ix);
    }
    while item_ix < count && offset >= height(item_ix) {
        offset -= height(item_ix);
        item_ix += 1;
    }
    ListOffset {
        item_ix,
        offset_in_item: if item_ix == count {
            Pixels::ZERO
        } else {
            offset.max(Pixels::ZERO)
        },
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

#[cfg(test)]
mod tests {
    use super::*;
    use image::RgbaImage;

    #[test]
    fn twelve_page_cache_evicts_the_least_recently_viewed_bitmap() {
        let mut cache = PageCache::new(15);
        let bitmap = || render_image(RgbaImage::new(1, 1));
        for page in 0..12 {
            assert!(
                cache
                    .store(Request { page, side: 400 }, Some(bitmap()))
                    .is_none()
            );
        }
        assert!(cache.touch(0).is_some());
        let stale = cache.get(1).unwrap().image.clone();
        assert!(
            cache
                .store(
                    Request {
                        page: 13,
                        side: 400
                    },
                    None
                )
                .is_none()
        );
        assert!(
            cache
                .store(
                    Request {
                        page: 0,
                        side: 1200
                    },
                    None
                )
                .is_none()
        );
        assert!(
            cache.get(0).is_some(),
            "failed refinement preserves the existing bitmap"
        );
        let evicted = cache
            .store(
                Request {
                    page: 12,
                    side: 400,
                },
                Some(bitmap()),
            )
            .unwrap();
        assert!(Arc::ptr_eq(&evicted, &stale));
        assert!(cache.get(0).is_some());
        assert!(cache.get(1).is_none());
        assert_eq!(cache.images.len(), 12);
        assert!(cache.failed[13], "failed pages survive bitmap eviction");
        assert!(!cache.failed[12], "failure is local to the failed page");
    }

    #[test]
    fn a_page_render_is_canceled_after_leaving_the_viewport_even_if_cached_neighbors_need_no_work()
    {
        let cancellation = Arc::new(Cancellation::default());
        let mut work = Work {
            request: Request { page: 1, side: 800 },
            cancellation: cancellation.clone(),
            was_visible: false,
        };
        work.update_visibility(&(0..1), [Some(1), None], false);
        assert!(!cancellation.canceled(), "allow an adjacent prefetch");
        work.update_visibility(&(1..2), [Some(2), Some(0)], true);
        work.update_visibility(&(2..3), [Some(3), Some(1)], false);
        assert!(
            cancellation.canceled(),
            "discard the render once its row passes"
        );
    }

    #[test]
    fn page_keys_cover_unmeasured_rows_in_both_directions() {
        let heights = [Pixels::from(120.), Pixels::from(310.), Pixels::from(135.)];
        let shift = |item_ix, offset, delta| {
            let moved = shift_rows(
                ListOffset {
                    item_ix,
                    offset_in_item: Pixels::from(offset),
                },
                Pixels::from(delta),
                heights.len(),
                |i| heights[i],
            );
            (moved.item_ix, moved.offset_in_item)
        };
        assert_eq!(shift(0, 20., 165.), (1, Pixels::from(65.)));
        assert_eq!(shift(1, 65., -165.), (0, Pixels::from(20.)));
        assert_eq!(shift(0, 10., -40.), (0, Pixels::ZERO));
        assert_eq!(shift(3, 0., -200.), (1, Pixels::from(245.)));
        assert_eq!(shift(2, 120., 40.), (3, Pixels::ZERO));
    }
}
