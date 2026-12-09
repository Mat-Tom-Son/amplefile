// todo("windows"): remove
#![cfg_attr(windows, allow(dead_code))]

use collections::FxHashMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    AtlasTextureId, AtlasTile, Background, Bounds, ContentMask, Corners, Edges, Hsla, Pixels,
    Point, Radians, Rgba, ScaledPixels, Size, bounds_tree::BoundsTree, point,
};
use crate::glyph_ramp::SceneGlyphRamp;
use std::{
    fmt::Debug,
    iter::Peekable,
    ops::{Add, Range, Sub},
    rc::Rc,
    slice,
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

#[allow(non_camel_case_types, unused)]
pub(crate) type PathVertex_ScaledPixels = PathVertex<ScaledPixels>;

pub(crate) type DrawOrder = u32;

#[derive(Default)]
pub(crate) struct Scene {
    pub(crate) paint_operations: Vec<PaintOperation>,
    primitive_bounds: BoundsTree<ScaledPixels>,
    layer_stack: Vec<DrawOrder>,
    transforms: Vec<TransformScope>,
    brightness: Vec<f32>,
    captures: Vec<(CaptureScope, usize)>,
    captured_ranges: FxHashMap<*const (), CapturedRange>,
    pub(crate) shadows: Vec<Shadow>,
    pub(crate) quads: Vec<Quad>,
    pub(crate) paths: Vec<Path<ScaledPixels>>,
    pub(crate) underlines: Vec<Underline>,
    pub(crate) monochrome_sprites: Vec<MonochromeSprite>,
    pub(crate) polychrome_sprites: Vec<PolychromeSprite>,
    pub(crate) surfaces: Vec<PaintSurface>,
    pub(crate) backdrop_blurs: Vec<BackdropBlur>,
    pub(crate) glyph_ramps: Vec<SceneGlyphRamp>,
    pub(crate) glyph_overlays: Vec<MonochromeSprite>,
    glyph_ramp_stack: Vec<u32>,
    pub(crate) glyph_ramp_scene: Option<u64>,
}

impl Scene {
    pub fn clear(&mut self) {
        self.paint_operations.clear();
        self.primitive_bounds.clear();
        self.layer_stack.clear();
        self.transforms.clear();
        self.brightness.clear();
        self.captures.clear();
        self.captured_ranges.clear();
        self.paths.clear();
        self.shadows.clear();
        self.quads.clear();
        self.underlines.clear();
        self.monochrome_sprites.clear();
        self.polychrome_sprites.clear();
        self.surfaces.clear();
        self.backdrop_blurs.clear();
        self.glyph_ramps.clear();
        self.glyph_overlays.clear();
        self.glyph_ramp_stack.clear();
        self.glyph_ramp_scene = None;
    }

    pub fn len(&self) -> usize {
        self.paint_operations.len()
    }

    pub fn push_layer(&mut self, bounds: Bounds<ScaledPixels>) {
        let painted = self.transforms.last().map_or(bounds, |scope| {
            scope.transform.bounds(bounds).intersect(&scope.clip)
        });
        let order = self.primitive_bounds.insert(painted);
        self.layer_stack.push(order);
        self.paint_operations
            .push(PaintOperation::StartLayer(bounds));
    }

    pub fn pop_layer(&mut self) {
        self.layer_stack.pop();
        self.paint_operations.push(PaintOperation::EndLayer);
    }

    pub fn insert_primitive(&mut self, primitive: impl Into<Primitive>) {
        let primitive = primitive.into();
        if let Some(brightness) = self.brightness.last().copied() {
            let mut painted = primitive.clone();
            painted.adjust_brightness(brightness);
            self.insert_painted(primitive, painted);
            return;
        }
        if let Some(scope) = self.transforms.last().copied() {
            let painted = primitive.clone();
            self.insert_transformed(primitive, painted, scope);
        } else {
            let clipped = primitive
                .bounds()
                .intersect(&primitive.content_mask().bounds);
            if let Some(primitive) = self.push_primitive(primitive, clipped) {
                self.paint_operations
                    .push(PaintOperation::Primitive(primitive));
            }
        }
    }

    fn insert_painted(&mut self, original: Primitive, painted: Primitive) {
        if let Some(scope) = self.transforms.last().copied() {
            self.insert_transformed(original, painted, scope);
        } else {
            let clipped = painted.bounds().intersect(&painted.content_mask().bounds);
            if self.push_primitive(painted, clipped).is_some() {
                self.paint_operations.push(PaintOperation::Primitive(original));
            }
        }
    }

    fn insert_transformed(&mut self, original: Primitive, mut painted: Primitive, scope: TransformScope) {
        painted.transform(scope);
        // Sprite geometry keeps its original bounds for the GPU transform.
        let clipped = scope
            .transform
            .bounds(*original.bounds())
            .intersect(&painted.content_mask().bounds);
        self.push_primitive(painted, clipped);
        // Cached child views replay their original coordinates under the current transform.
        self.paint_operations.push(PaintOperation::Primitive(original));
    }

    pub(crate) fn push_brightness(&mut self, brightness: f32) {
        self.brightness.push(self.brightness.last().copied().unwrap_or(1.) * brightness);
        self.paint_operations.push(PaintOperation::StartBrightness(brightness));
    }

    pub(crate) fn pop_brightness(&mut self) {
        self.brightness.pop();
        self.paint_operations.push(PaintOperation::EndBrightness);
    }

    fn push_primitive(
        &mut self,
        mut primitive: Primitive,
        clipped_bounds: Bounds<ScaledPixels>,
    ) -> Option<Primitive> {
        if clipped_bounds.is_empty() {
            return None;
        }

        let order = self
            .layer_stack
            .last()
            .copied()
            .unwrap_or_else(|| self.primitive_bounds.insert(clipped_bounds));
        match &mut primitive {
            Primitive::Shadow(shadow) => {
                shadow.order = order;
                self.shadows.push(shadow.clone());
            }
            Primitive::Quad(quad) => {
                quad.order = order;
                self.quads.push(quad.clone());
            }
            Primitive::Path(path) => {
                path.order = order;
                path.id = PathId(self.paths.len());
                self.paths.push(path.clone());
            }
            Primitive::Underline(underline) => {
                underline.order = order;
                self.underlines.push(underline.clone());
            }
            Primitive::MonochromeSprite(sprite) => {
                sprite.order = order;
                let mut painted = sprite.clone();
                painted.pad = self.glyph_ramp_stack.last().copied().unwrap_or_default();
                self.monochrome_sprites.push(painted);
            }
            Primitive::PolychromeSprite(sprite) => {
                sprite.order = order;
                self.polychrome_sprites.push(sprite.clone());
            }
            Primitive::Surface(surface) => {
                surface.order = order;
                self.surfaces.push(surface.clone());
            }
            Primitive::BackdropBlur(blur) => {
                // This operation reads everything painted below its bounds.
                blur.order = self.primitive_bounds.insert(clipped_bounds);
                self.backdrop_blurs.push(blur.clone());
            }
        }
        Some(primitive)
    }

    pub(crate) fn push_transform(
        &mut self,
        transform: SceneTransform,
        clip: Bounds<ScaledPixels>,
        replay: bool,
    ) {
        let (combined, outside) = self.transforms.last().map_or((transform, clip), |parent| {
            (
                SceneTransform {
                    scale: parent.transform.scale * transform.scale,
                    offset: parent.transform.point(transform.offset),
                },
                parent.mask(clip),
            )
        });
        self.transforms.push(TransformScope {
            transform: combined,
            inherited: (!replay).then_some(clip),
            clip: outside,
        });
        self.paint_operations
            .push(PaintOperation::StartTransform(transform, clip, replay));
    }

    pub(crate) fn pop_transform(&mut self) {
        self.transforms.pop();
        self.paint_operations.push(PaintOperation::EndTransform);
    }

    pub(crate) fn begin_capture(&mut self, scope: CaptureScope) {
        self.paint_operations
            .push(PaintOperation::StartCapture(scope.clone()));
        self.captures.push((scope, self.len()));
    }

    pub(crate) fn end_capture(&mut self) {
        if let Some((scope, start)) = self.captures.pop() {
            self.captured_ranges.insert(
                Rc::as_ptr(&scope.capture.0),
                CapturedRange {
                    range: start..self.paint_operations.len(),
                    scale: scope.scale,
                    atlas_revision: scope.atlas_revision,
                    bounds: scope.bounds,
                },
            );
        }
        self.paint_operations.push(PaintOperation::EndCapture);
    }

    pub fn replay(&mut self, range: Range<usize>, prev_scene: &Scene) {
        self.replay_operations(&prev_scene.paint_operations[range], 1.);
    }

    pub(crate) fn begin_glyph_ramp(&mut self, ramp: SceneGlyphRamp) {
        self.paint_operations.push(PaintOperation::StartGlyphRamp(ramp));
        let adjusted = self.transforms.last().map_or(ramp, |scope| ramp.transformed(scope.transform));
        self.glyph_ramps.push(adjusted);
        self.glyph_ramp_stack.push(self.glyph_ramps.len() as u32);
    }

    pub(crate) fn end_glyph_ramp(&mut self) {
        self.glyph_ramp_stack.pop();
        self.paint_operations.push(PaintOperation::EndGlyphRamp);
    }

    pub(crate) fn next_glyph_sample(&self, now: Instant) -> Option<Instant> {
        self.glyph_ramps.iter().filter_map(|ramp| ramp.next_sample(now)).min()
    }

    pub(crate) fn replay_operations(&mut self, operations: &[PaintOperation], opacity: f32) {
        for operation in operations {
            match operation {
                PaintOperation::Primitive(primitive) => {
                    let mut primitive = primitive.clone();
                    if opacity != 1. {
                        primitive.fade(opacity);
                    }
                    self.insert_primitive(primitive);
                }
                PaintOperation::StartLayer(bounds) => self.push_layer(*bounds),
                PaintOperation::EndLayer => self.pop_layer(),
                PaintOperation::StartTransform(transform, clip, replay) => {
                    self.push_transform(*transform, *clip, *replay)
                }
                PaintOperation::EndTransform => self.pop_transform(),
                PaintOperation::StartBrightness(value) => self.push_brightness(*value),
                PaintOperation::EndBrightness => self.pop_brightness(),
                PaintOperation::StartCapture(scope) => self.begin_capture(scope.clone()),
                PaintOperation::EndCapture => self.end_capture(),
                PaintOperation::StartGlyphRamp(ramp) => self.begin_glyph_ramp(*ramp),
                PaintOperation::EndGlyphRamp => self.end_glyph_ramp(),
            }
        }
    }

    pub fn finish(&mut self) {
        self.shadows.sort_by_key(|shadow| shadow.order);
        self.quads.sort_by_key(|quad| quad.order);
        self.paths.sort_by_key(|path| path.order);
        self.underlines.sort_by_key(|underline| underline.order);
        self.monochrome_sprites
            .sort_by_key(|sprite| (sprite.order, sprite.tile.tile_id));
        self.polychrome_sprites
            .sort_by_key(|sprite| (sprite.order, sprite.tile.tile_id));
        self.surfaces.sort_by_key(|surface| surface.order);
        self.backdrop_blurs.sort_by_key(|blur| blur.order);
        if !self.glyph_ramps.is_empty() {
            self.finish_glyph_ramps();
        }
    }

    fn finish_glyph_ramps(&mut self) {
        // A retained glyph layer can be composited above the static scene only
        // where the original paint order lets it. Covered text stays in that
        // scene until the occluding UI leaves.
        for sprite in &mut self.monochrome_sprites {
            if sprite.pad == 0 {
                continue;
            }
            let ramp = &mut self.glyph_ramps[sprite.pad as usize - 1];
            let bounds = ramp.bounds.intersect(&sprite.content_mask.bounds);
            let after = |order, bounds_to_check: Bounds<ScaledPixels>, mask: &ContentMask<ScaledPixels>| {
                order > sprite.order && bounds.intersects(&bounds_to_check.intersect(&mask.bounds))
            };
            let covered = !self.backdrop_blurs.is_empty()
                || self.quads.iter().any(|quad| {
                    (!quad.background.is_transparent() || !quad.border_color.is_transparent())
                        && after(quad.order, quad.bounds, &quad.content_mask)
                })
                || self.paths.iter().any(|path| after(path.order, path.bounds, &path.content_mask))
                || self.shadows.iter().any(|shadow| after(shadow.order, shadow.bounds, &shadow.content_mask))
                || self.polychrome_sprites.iter().any(|item| after(item.order, item.bounds, &item.content_mask))
                || self.surfaces.iter().any(|surface| after(surface.order, surface.bounds, &surface.content_mask));
            if covered || bounds.is_empty() || !ramp.is_valid() {
                sprite.pad = 0;
            } else {
                ramp.visible = true;
            }
        }
        if self.glyph_ramps.iter().any(|ramp| ramp.visible) {
            static SERIAL: AtomicU64 = AtomicU64::new(1);
            self.glyph_ramp_scene = Some(SERIAL.fetch_add(1, Ordering::Relaxed));
            self.monochrome_sprites.retain(|sprite| {
                if sprite.pad == 0 {
                    true
                } else {
                    self.glyph_overlays.push(sprite.clone());
                    false
                }
            });
            self.glyph_overlays.sort_by_key(|sprite| (sprite.pad, sprite.tile.texture_id.index));
        }
    }

    #[cfg_attr(
        all(
            any(target_os = "linux", target_os = "freebsd"),
            not(any(feature = "x11", feature = "wayland"))
        ),
        allow(dead_code)
    )]
    pub(crate) fn batches(&self) -> impl Iterator<Item = PrimitiveBatch<'_>> {
        BatchIterator {
            shadows: &self.shadows,
            shadows_start: 0,
            shadows_iter: self.shadows.iter().peekable(),
            quads: &self.quads,
            quads_start: 0,
            quads_iter: self.quads.iter().peekable(),
            paths: &self.paths,
            paths_start: 0,
            paths_iter: self.paths.iter().peekable(),
            underlines: &self.underlines,
            underlines_start: 0,
            underlines_iter: self.underlines.iter().peekable(),
            monochrome_sprites: &self.monochrome_sprites,
            monochrome_sprites_start: 0,
            monochrome_sprites_iter: self.monochrome_sprites.iter().peekable(),
            polychrome_sprites: &self.polychrome_sprites,
            polychrome_sprites_start: 0,
            polychrome_sprites_iter: self.polychrome_sprites.iter().peekable(),
            surfaces: &self.surfaces,
            surfaces_start: 0,
            surfaces_iter: self.surfaces.iter().peekable(),
            backdrop_blurs: self.backdrop_blurs.iter().peekable(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Default)]
#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
pub(crate) enum PrimitiveKind {
    Shadow,
    #[default]
    Quad,
    Path,
    Underline,
    MonochromeSprite,
    PolychromeSprite,
    Surface,
    BackdropBlur,
}

/// Locates the last paint of a subtree, including paint reused from a cached view.
#[derive(Clone, Default)]
pub struct PaintCapture(Rc<()>);

#[derive(Clone)]
pub(crate) struct CaptureScope {
    pub(crate) capture: PaintCapture,
    pub(crate) scale: f32,
    pub(crate) atlas_revision: u64,
    pub(crate) bounds: Bounds<Pixels>,
}

struct CapturedRange {
    range: Range<usize>,
    scale: f32,
    atlas_revision: u64,
    bounds: Bounds<Pixels>,
}

impl PaintCapture {
    /// Copy drawing commands from the window's last completed paint for an exit.
    pub fn snapshot(&self, window: &crate::Window) -> Option<PaintSnapshot> {
        let scene = &window.rendered_frame.scene;
        let captured = scene.captured_ranges.get(&Rc::as_ptr(&self.0))?;
        if captured.scale != window.scale_factor()
            || captured.atlas_revision != window.atlas_revision()
        {
            return None;
        }
        let operations = scene.paint_operations.get(captured.range.clone())?;
        // Video surfaces have independent lifetimes and blend modes.
        if operations
            .iter()
            .any(|op| matches!(op, PaintOperation::Primitive(Primitive::Surface(_))))
        {
            return None;
        }
        let operations: Vec<_> = operations
            .iter()
            .filter(|op| {
                !matches!(
                    op,
                    PaintOperation::StartCapture(_) | PaintOperation::EndCapture
                        | PaintOperation::StartGlyphRamp(_) | PaintOperation::EndGlyphRamp
                )
            })
            .cloned()
            .collect();
        (!operations.is_empty()).then(|| {
            PaintSnapshot(Rc::new(SnapshotPaint {
                window: window.window_handle().window_id(),
                scale: captured.scale,
                atlas_revision: captured.atlas_revision,
                bounds: captured.bounds,
                operations,
            }))
        })
    }
}

/// An inert copy of drawing commands owned by an outgoing subtree.
#[derive(Clone)]
pub struct PaintSnapshot(Rc<SnapshotPaint>);

struct SnapshotPaint {
    window: crate::WindowId,
    scale: f32,
    atlas_revision: u64,
    bounds: Bounds<Pixels>,
    operations: Vec<PaintOperation>,
}

impl PaintSnapshot {
    /// The subtree's layout bounds at the time of capture.
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.0.bounds
    }

    /// Replay in the window's paint phase. Returns false when the snapshot is
    /// absent or cannot safely use this window's current sprite atlas.
    pub fn replay(
        &self,
        window: &mut crate::Window,
        transform: PaintTransform,
        opacity: f32,
    ) -> bool {
        let snapshot = &self.0;
        if snapshot.window != window.window_handle().window_id()
            || snapshot.scale != window.scale_factor()
            || snapshot.atlas_revision != window.atlas_revision()
        {
            return false;
        }
        let alpha = opacity * window.element_opacity();
        let factor = window.scale_factor();
        let clip = window.paint_content_mask().bounds.scale(factor);
        let scene = &mut window.next_frame.scene;
        scene.push_transform(transform.in_scene(snapshot.bounds, factor), clip, true);
        scene.replay_operations(&snapshot.operations, alpha);
        scene.pop_transform();
        true
    }
}

/// Position a painted subtree without changing its layout or input coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintTransform {
    /// Uniform scale of the subtree.
    pub scale: f32,
    /// Translation in logical pixels.
    pub translation: Point<Pixels>,
    /// Pivot as a fraction of the subtree bounds (0,0 is top left).
    pub origin: Point<f32>,
}

impl PaintTransform {
    /// Create a transform with dimensions relative to the element's paint bounds.
    pub fn new(scale: f32, translation: Point<Pixels>, origin: Point<f32>) -> Self {
        debug_assert!(scale.is_finite() && scale >= 0.);
        Self {
            scale,
            translation,
            origin,
        }
    }

    pub(crate) fn in_scene(self, bounds: Bounds<Pixels>, device_scale: f32) -> SceneTransform {
        let pivot = bounds.origin
            + point(
                bounds.size.width * self.origin.x,
                bounds.size.height * self.origin.y,
            );
        SceneTransform {
            scale: self.scale,
            offset: (self.translation + pivot * (1. - self.scale)).scale(device_scale),
        }
    }

    pub(crate) fn is_identity(self) -> bool {
        self.scale == 1. && self.translation == Point::default()
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SceneTransform {
    scale: f32,
    offset: Point<ScaledPixels>,
}

impl SceneTransform {
    fn point(self, value: Point<ScaledPixels>) -> Point<ScaledPixels> {
        value * self.scale + self.offset
    }

    pub(crate) fn bounds(self, bounds: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        Bounds::new(
            self.point(bounds.origin),
            bounds.size.map(|value| value * self.scale),
        )
    }
}

#[derive(Clone, Copy)]
struct TransformScope {
    transform: SceneTransform,
    inherited: Option<Bounds<ScaledPixels>>,
    clip: Bounds<ScaledPixels>,
}

impl TransformScope {
    fn mask(self, bounds: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        // An inherited clip belongs to the scrolling or revealing ancestor.
        if self.inherited == Some(bounds) {
            self.clip
        } else {
            self.transform.bounds(bounds).intersect(&self.clip)
        }
    }
}

#[derive(Clone)]
pub(crate) enum PaintOperation {
    Primitive(Primitive),
    StartLayer(Bounds<ScaledPixels>),
    EndLayer,
    StartTransform(SceneTransform, Bounds<ScaledPixels>, bool),
    EndTransform,
    StartBrightness(f32),
    EndBrightness,
    StartCapture(CaptureScope),
    EndCapture,
    StartGlyphRamp(SceneGlyphRamp),
    EndGlyphRamp,
}

#[derive(Clone)]
pub(crate) enum Primitive {
    Shadow(Shadow),
    Quad(Quad),
    Path(Path<ScaledPixels>),
    Underline(Underline),
    MonochromeSprite(MonochromeSprite),
    PolychromeSprite(PolychromeSprite),
    Surface(PaintSurface),
    BackdropBlur(BackdropBlur),
}

impl Primitive {
    fn adjust_brightness(&mut self, brightness: f32) {
        let color = |color: Hsla| {
            let mut rgb = Rgba::from(color);
            rgb.r = (rgb.r * brightness).clamp(0., 1.);
            rgb.g = (rgb.g * brightness).clamp(0., 1.);
            rgb.b = (rgb.b * brightness).clamp(0., 1.);
            Hsla::from(rgb)
        };
        let background = |background: &mut Background| {
            background.solid = color(background.solid);
            for stop in &mut background.colors {
                stop.color = color(stop.color);
            }
        };
        match self {
            Self::Shadow(p) => p.color = color(p.color),
            Self::Quad(p) => {
                background(&mut p.background);
                p.border_color = color(p.border_color);
            }
            Self::Path(p) => background(&mut p.color),
            Self::Underline(p) => p.color = color(p.color),
            Self::MonochromeSprite(p) => p.color = color(p.color),
            Self::PolychromeSprite(_) | Self::Surface(_) | Self::BackdropBlur(_) => {}
        }
    }

    fn fade(&mut self, opacity: f32) {
        match self {
            Self::Shadow(p) => p.color = p.color.opacity(opacity),
            Self::Quad(p) => {
                p.background = p.background.opacity(opacity);
                p.border_color = p.border_color.opacity(opacity);
            }
            Self::Path(p) => p.color = p.color.opacity(opacity),
            Self::Underline(p) => p.color = p.color.opacity(opacity),
            Self::MonochromeSprite(p) => p.color = p.color.opacity(opacity),
            Self::PolychromeSprite(p) => p.opacity *= opacity,
            Self::Surface(_) => {}
            Self::BackdropBlur(p) => p.opacity *= opacity,
        }
    }

    fn transform(&mut self, scope: TransformScope) {
        let transform = scope.transform;
        let scale = transform.scale;
        let (bounds, mask) = match self {
            Self::Shadow(p) => {
                p.blur_radius *= scale;
                p.corner_radii = p.corner_radii.map(|r| *r * scale);
                (&mut p.bounds, &mut p.content_mask)
            }
            Self::Quad(p) => {
                p.corner_radii = p.corner_radii.map(|r| *r * scale);
                p.border_widths = p.border_widths.map(|w| *w * scale);
                (&mut p.bounds, &mut p.content_mask)
            }
            Self::Path(p) => {
                for vertex in &mut p.vertices {
                    vertex.xy_position = transform.point(vertex.xy_position);
                }
                (&mut p.bounds, &mut p.content_mask)
            }
            Self::Underline(p) => {
                p.thickness *= scale;
                (&mut p.bounds, &mut p.content_mask)
            }
            Self::MonochromeSprite(p) => {
                // The sprite shader applies its matrix after expanding the original quad.
                p.transformation = TransformationMatrix::unit()
                    .translate(transform.offset)
                    .scale(crate::size(scale, scale))
                    .compose(p.transformation);
                p.content_mask.bounds = scope.mask(p.content_mask.bounds);
                return;
            }
            Self::PolychromeSprite(p) => {
                p.corner_radii = p.corner_radii.map(|r| *r * scale);
                (&mut p.bounds, &mut p.content_mask)
            }
            Self::Surface(p) => (&mut p.bounds, &mut p.content_mask),
            Self::BackdropBlur(p) => {
                p.radius *= scale;
                (&mut p.bounds, &mut p.content_mask)
            }
        };
        *bounds = transform.bounds(*bounds);
        mask.bounds = scope.mask(mask.bounds);
    }

    pub fn bounds(&self) -> &Bounds<ScaledPixels> {
        match self {
            Primitive::Shadow(shadow) => &shadow.bounds,
            Primitive::Quad(quad) => &quad.bounds,
            Primitive::Path(path) => &path.bounds,
            Primitive::Underline(underline) => &underline.bounds,
            Primitive::MonochromeSprite(sprite) => &sprite.bounds,
            Primitive::PolychromeSprite(sprite) => &sprite.bounds,
            Primitive::Surface(surface) => &surface.bounds,
            Primitive::BackdropBlur(blur) => &blur.bounds,
        }
    }

    pub fn content_mask(&self) -> &ContentMask<ScaledPixels> {
        match self {
            Primitive::Shadow(shadow) => &shadow.content_mask,
            Primitive::Quad(quad) => &quad.content_mask,
            Primitive::Path(path) => &path.content_mask,
            Primitive::Underline(underline) => &underline.content_mask,
            Primitive::MonochromeSprite(sprite) => &sprite.content_mask,
            Primitive::PolychromeSprite(sprite) => &sprite.content_mask,
            Primitive::Surface(surface) => &surface.content_mask,
            Primitive::BackdropBlur(blur) => &blur.content_mask,
        }
    }
}

#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
struct BatchIterator<'a> {
    shadows: &'a [Shadow],
    shadows_start: usize,
    shadows_iter: Peekable<slice::Iter<'a, Shadow>>,
    quads: &'a [Quad],
    quads_start: usize,
    quads_iter: Peekable<slice::Iter<'a, Quad>>,
    paths: &'a [Path<ScaledPixels>],
    paths_start: usize,
    paths_iter: Peekable<slice::Iter<'a, Path<ScaledPixels>>>,
    underlines: &'a [Underline],
    underlines_start: usize,
    underlines_iter: Peekable<slice::Iter<'a, Underline>>,
    monochrome_sprites: &'a [MonochromeSprite],
    monochrome_sprites_start: usize,
    monochrome_sprites_iter: Peekable<slice::Iter<'a, MonochromeSprite>>,
    polychrome_sprites: &'a [PolychromeSprite],
    polychrome_sprites_start: usize,
    polychrome_sprites_iter: Peekable<slice::Iter<'a, PolychromeSprite>>,
    surfaces: &'a [PaintSurface],
    surfaces_start: usize,
    surfaces_iter: Peekable<slice::Iter<'a, PaintSurface>>,
    backdrop_blurs: Peekable<slice::Iter<'a, BackdropBlur>>,
}

impl<'a> Iterator for BatchIterator<'a> {
    type Item = PrimitiveBatch<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut orders_and_kinds = [
            (
                self.shadows_iter.peek().map(|s| s.order),
                PrimitiveKind::Shadow,
            ),
            (self.quads_iter.peek().map(|q| q.order), PrimitiveKind::Quad),
            (self.paths_iter.peek().map(|q| q.order), PrimitiveKind::Path),
            (
                self.underlines_iter.peek().map(|u| u.order),
                PrimitiveKind::Underline,
            ),
            (
                self.monochrome_sprites_iter.peek().map(|s| s.order),
                PrimitiveKind::MonochromeSprite,
            ),
            (
                self.polychrome_sprites_iter.peek().map(|s| s.order),
                PrimitiveKind::PolychromeSprite,
            ),
            (
                self.surfaces_iter.peek().map(|s| s.order),
                PrimitiveKind::Surface,
            ),
        ];
        orders_and_kinds.sort_by_key(|(order, kind)| (order.unwrap_or(u32::MAX), *kind));

        let mut first = orders_and_kinds[0];
        let mut second = orders_and_kinds[1];
        if let Some(blur) = self.backdrop_blurs.peek() {
            let boundary = (Some(blur.order), PrimitiveKind::BackdropBlur);
            if first
                .0
                .is_none_or(|order| (order, first.1) >= (blur.order, boundary.1))
            {
                second = first;
                first = boundary;
            } else if second
                .0
                .is_none_or(|order| (order, second.1) > (blur.order, boundary.1))
            {
                second = boundary;
            }
        }
        let (batch_kind, max_order_and_kind) = if first.0.is_some() {
            (first.1, (second.0.unwrap_or(u32::MAX), second.1))
        } else {
            return None;
        };

        match batch_kind {
            PrimitiveKind::BackdropBlur => {
                self.backdrop_blurs.next().map(PrimitiveBatch::BackdropBlur)
            }
            PrimitiveKind::Shadow => {
                let shadows_start = self.shadows_start;
                let mut shadows_end = shadows_start + 1;
                self.shadows_iter.next();
                while self
                    .shadows_iter
                    .next_if(|shadow| (shadow.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    shadows_end += 1;
                }
                self.shadows_start = shadows_end;
                Some(PrimitiveBatch::Shadows(
                    &self.shadows[shadows_start..shadows_end],
                ))
            }
            PrimitiveKind::Quad => {
                let quads_start = self.quads_start;
                let mut quads_end = quads_start + 1;
                self.quads_iter.next();
                while self
                    .quads_iter
                    .next_if(|quad| (quad.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    quads_end += 1;
                }
                self.quads_start = quads_end;
                Some(PrimitiveBatch::Quads(&self.quads[quads_start..quads_end]))
            }
            PrimitiveKind::Path => {
                let paths_start = self.paths_start;
                let mut paths_end = paths_start + 1;
                self.paths_iter.next();
                while self
                    .paths_iter
                    .next_if(|path| (path.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    paths_end += 1;
                }
                self.paths_start = paths_end;
                Some(PrimitiveBatch::Paths(&self.paths[paths_start..paths_end]))
            }
            PrimitiveKind::Underline => {
                let underlines_start = self.underlines_start;
                let mut underlines_end = underlines_start + 1;
                self.underlines_iter.next();
                while self
                    .underlines_iter
                    .next_if(|underline| (underline.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    underlines_end += 1;
                }
                self.underlines_start = underlines_end;
                Some(PrimitiveBatch::Underlines(
                    &self.underlines[underlines_start..underlines_end],
                ))
            }
            PrimitiveKind::MonochromeSprite => {
                let texture_id = self.monochrome_sprites_iter.peek().unwrap().tile.texture_id;
                let sprites_start = self.monochrome_sprites_start;
                let mut sprites_end = sprites_start + 1;
                self.monochrome_sprites_iter.next();
                while self
                    .monochrome_sprites_iter
                    .next_if(|sprite| {
                        (sprite.order, batch_kind) < max_order_and_kind
                            && sprite.tile.texture_id == texture_id
                    })
                    .is_some()
                {
                    sprites_end += 1;
                }
                self.monochrome_sprites_start = sprites_end;
                Some(PrimitiveBatch::MonochromeSprites {
                    texture_id,
                    sprites: &self.monochrome_sprites[sprites_start..sprites_end],
                })
            }
            PrimitiveKind::PolychromeSprite => {
                let texture_id = self.polychrome_sprites_iter.peek().unwrap().tile.texture_id;
                let sprites_start = self.polychrome_sprites_start;
                let mut sprites_end = self.polychrome_sprites_start + 1;
                self.polychrome_sprites_iter.next();
                while self
                    .polychrome_sprites_iter
                    .next_if(|sprite| {
                        (sprite.order, batch_kind) < max_order_and_kind
                            && sprite.tile.texture_id == texture_id
                    })
                    .is_some()
                {
                    sprites_end += 1;
                }
                self.polychrome_sprites_start = sprites_end;
                Some(PrimitiveBatch::PolychromeSprites {
                    texture_id,
                    sprites: &self.polychrome_sprites[sprites_start..sprites_end],
                })
            }
            PrimitiveKind::Surface => {
                let surfaces_start = self.surfaces_start;
                let mut surfaces_end = surfaces_start + 1;
                self.surfaces_iter.next();
                while self
                    .surfaces_iter
                    .next_if(|surface| (surface.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    surfaces_end += 1;
                }
                self.surfaces_start = surfaces_end;
                Some(PrimitiveBatch::Surfaces(
                    &self.surfaces[surfaces_start..surfaces_end],
                ))
            }
        }
    }
}

#[derive(Debug)]
#[cfg_attr(
    all(
        any(target_os = "linux", target_os = "freebsd"),
        not(any(feature = "x11", feature = "wayland"))
    ),
    allow(dead_code)
)]
pub(crate) enum PrimitiveBatch<'a> {
    Shadows(&'a [Shadow]),
    Quads(&'a [Quad]),
    Paths(&'a [Path<ScaledPixels>]),
    Underlines(&'a [Underline]),
    MonochromeSprites {
        texture_id: AtlasTextureId,
        sprites: &'a [MonochromeSprite],
    },
    PolychromeSprites {
        texture_id: AtlasTextureId,
        sprites: &'a [PolychromeSprite],
    },
    Surfaces(&'a [PaintSurface]),
    BackdropBlur(&'a BackdropBlur),
}

#[derive(Default, Debug, Clone)]
#[repr(C)]
pub(crate) struct Quad {
    pub order: DrawOrder,
    pub border_style: BorderStyle,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub background: Background,
    pub border_color: Hsla,
    pub corner_radii: Corners<ScaledPixels>,
    pub border_widths: Edges<ScaledPixels>,
}

impl From<Quad> for Primitive {
    fn from(quad: Quad) -> Self {
        Primitive::Quad(quad)
    }
}

#[derive(Debug, Clone)]
#[repr(C)]
pub(crate) struct Underline {
    pub order: DrawOrder,
    pub pad: u32, // align to 8 bytes
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub thickness: ScaledPixels,
    pub wavy: u32,
}

impl From<Underline> for Primitive {
    fn from(underline: Underline) -> Self {
        Primitive::Underline(underline)
    }
}

#[derive(Debug, Clone)]
#[repr(C)]
pub(crate) struct Shadow {
    pub order: DrawOrder,
    pub blur_radius: ScaledPixels,
    pub bounds: Bounds<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
}

impl From<Shadow> for Primitive {
    fn from(shadow: Shadow) -> Self {
        Primitive::Shadow(shadow)
    }
}

/// The style of a border.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[repr(C)]
pub enum BorderStyle {
    /// A solid border.
    #[default]
    Solid = 0,
    /// A dashed border.
    Dashed = 1,
}

/// A data type representing a 2 dimensional transformation that can be applied to an element.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct TransformationMatrix {
    /// 2x2 matrix containing rotation and scale,
    /// stored row-major
    pub rotation_scale: [[f32; 2]; 2],
    /// translation vector
    pub translation: [f32; 2],
}

impl Eq for TransformationMatrix {}

impl TransformationMatrix {
    /// The unit matrix, has no effect.
    pub fn unit() -> Self {
        Self {
            rotation_scale: [[1.0, 0.0], [0.0, 1.0]],
            translation: [0.0, 0.0],
        }
    }

    /// Move the origin by a given point
    pub fn translate(mut self, point: Point<ScaledPixels>) -> Self {
        self.compose(Self {
            rotation_scale: [[1.0, 0.0], [0.0, 1.0]],
            translation: [point.x.0, point.y.0],
        })
    }

    /// Clockwise rotation in radians around the origin
    pub fn rotate(self, angle: Radians) -> Self {
        self.compose(Self {
            rotation_scale: [
                [angle.0.cos(), -angle.0.sin()],
                [angle.0.sin(), angle.0.cos()],
            ],
            translation: [0.0, 0.0],
        })
    }

    /// Scale around the origin
    pub fn scale(self, size: Size<f32>) -> Self {
        self.compose(Self {
            rotation_scale: [[size.width, 0.0], [0.0, size.height]],
            translation: [0.0, 0.0],
        })
    }

    /// Perform matrix multiplication with another transformation
    /// to produce a new transformation that is the result of
    /// applying both transformations: first, `other`, then `self`.
    #[inline]
    pub fn compose(self, other: TransformationMatrix) -> TransformationMatrix {
        if other == Self::unit() {
            return self;
        }
        // Perform matrix multiplication
        TransformationMatrix {
            rotation_scale: [
                [
                    self.rotation_scale[0][0] * other.rotation_scale[0][0]
                        + self.rotation_scale[0][1] * other.rotation_scale[1][0],
                    self.rotation_scale[0][0] * other.rotation_scale[0][1]
                        + self.rotation_scale[0][1] * other.rotation_scale[1][1],
                ],
                [
                    self.rotation_scale[1][0] * other.rotation_scale[0][0]
                        + self.rotation_scale[1][1] * other.rotation_scale[1][0],
                    self.rotation_scale[1][0] * other.rotation_scale[0][1]
                        + self.rotation_scale[1][1] * other.rotation_scale[1][1],
                ],
            ],
            translation: [
                self.translation[0]
                    + self.rotation_scale[0][0] * other.translation[0]
                    + self.rotation_scale[0][1] * other.translation[1],
                self.translation[1]
                    + self.rotation_scale[1][0] * other.translation[0]
                    + self.rotation_scale[1][1] * other.translation[1],
            ],
        }
    }

    /// Apply transformation to a point, mainly useful for debugging
    pub fn apply(&self, point: Point<Pixels>) -> Point<Pixels> {
        let input = [point.x.0, point.y.0];
        let mut output = self.translation;
        for (i, output_cell) in output.iter_mut().enumerate() {
            for (k, input_cell) in input.iter().enumerate() {
                *output_cell += self.rotation_scale[i][k] * *input_cell;
            }
        }
        Point::new(output[0].into(), output[1].into())
    }
}

impl Default for TransformationMatrix {
    fn default() -> Self {
        Self::unit()
    }
}

#[derive(Clone, Debug)]
#[repr(C)]
pub(crate) struct MonochromeSprite {
    pub order: DrawOrder,
    pub pad: u32, // align to 8 bytes
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub tile: AtlasTile,
    pub transformation: TransformationMatrix,
}

impl From<MonochromeSprite> for Primitive {
    fn from(sprite: MonochromeSprite) -> Self {
        Primitive::MonochromeSprite(sprite)
    }
}

#[derive(Clone, Debug)]
#[repr(C)]
pub(crate) struct PolychromeSprite {
    pub order: DrawOrder,
    pub pad: u32, // align to 8 bytes
    pub grayscale: bool,
    pub opacity: f32,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    pub tile: AtlasTile,
}

impl From<PolychromeSprite> for Primitive {
    fn from(sprite: PolychromeSprite) -> Self {
        Primitive::PolychromeSprite(sprite)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct BackdropBlur {
    pub(crate) order: DrawOrder,
    pub(crate) bounds: Bounds<ScaledPixels>,
    pub(crate) content_mask: ContentMask<ScaledPixels>,
    pub(crate) radius: ScaledPixels,
    pub(crate) opacity: f32,
}

impl From<BackdropBlur> for Primitive {
    fn from(blur: BackdropBlur) -> Self {
        Self::BackdropBlur(blur)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PaintSurface {
    pub order: DrawOrder,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    #[cfg(target_os = "macos")]
    pub image_buffer: core_video::pixel_buffer::CVPixelBuffer,
}

impl From<PaintSurface> for Primitive {
    fn from(surface: PaintSurface) -> Self {
        Primitive::Surface(surface)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PathId(pub(crate) usize);

/// A line made up of a series of vertices and control points.
#[derive(Clone, Debug)]
pub struct Path<P: Clone + Debug + Default + PartialEq> {
    pub(crate) id: PathId,
    pub(crate) order: DrawOrder,
    pub(crate) bounds: Bounds<P>,
    pub(crate) content_mask: ContentMask<P>,
    pub(crate) vertices: Vec<PathVertex<P>>,
    pub(crate) color: Background,
    start: Point<P>,
    current: Point<P>,
    contour_count: usize,
}

impl Path<Pixels> {
    /// Create a new path with the given starting point.
    pub fn new(start: Point<Pixels>) -> Self {
        Self {
            id: PathId(0),
            order: DrawOrder::default(),
            vertices: Vec::new(),
            start,
            current: start,
            bounds: Bounds {
                origin: start,
                size: Default::default(),
            },
            content_mask: Default::default(),
            color: Default::default(),
            contour_count: 0,
        }
    }

    /// Scale this path by the given factor.
    pub fn scale(&self, factor: f32) -> Path<ScaledPixels> {
        Path {
            id: self.id,
            order: self.order,
            bounds: self.bounds.scale(factor),
            content_mask: self.content_mask.scale(factor),
            vertices: self
                .vertices
                .iter()
                .map(|vertex| vertex.scale(factor))
                .collect(),
            start: self.start.map(|start| start.scale(factor)),
            current: self.current.scale(factor),
            contour_count: self.contour_count,
            color: self.color,
        }
    }

    /// Move the start, current point to the given point.
    pub fn move_to(&mut self, to: Point<Pixels>) {
        self.contour_count += 1;
        self.start = to;
        self.current = to;
    }

    /// Draw a straight line from the current point to the given point.
    pub fn line_to(&mut self, to: Point<Pixels>) {
        self.contour_count += 1;
        if self.contour_count > 1 {
            self.push_triangle(
                (self.start, self.current, to),
                (point(0., 1.), point(0., 1.), point(0., 1.)),
            );
        }
        self.current = to;
    }

    /// Draw a curve from the current point to the given point, using the given control point.
    pub fn curve_to(&mut self, to: Point<Pixels>, ctrl: Point<Pixels>) {
        self.contour_count += 1;
        if self.contour_count > 1 {
            self.push_triangle(
                (self.start, self.current, to),
                (point(0., 1.), point(0., 1.), point(0., 1.)),
            );
        }

        self.push_triangle(
            (self.current, ctrl, to),
            (point(0., 0.), point(0.5, 0.), point(1., 1.)),
        );
        self.current = to;
    }

    /// Push a triangle to the Path.
    pub fn push_triangle(
        &mut self,
        xy: (Point<Pixels>, Point<Pixels>, Point<Pixels>),
        st: (Point<f32>, Point<f32>, Point<f32>),
    ) {
        self.bounds = self
            .bounds
            .union(&Bounds {
                origin: xy.0,
                size: Default::default(),
            })
            .union(&Bounds {
                origin: xy.1,
                size: Default::default(),
            })
            .union(&Bounds {
                origin: xy.2,
                size: Default::default(),
            });

        self.vertices.push(PathVertex {
            xy_position: xy.0,
            st_position: st.0,
            content_mask: Default::default(),
        });
        self.vertices.push(PathVertex {
            xy_position: xy.1,
            st_position: st.1,
            content_mask: Default::default(),
        });
        self.vertices.push(PathVertex {
            xy_position: xy.2,
            st_position: st.2,
            content_mask: Default::default(),
        });
    }
}

impl<T> Path<T>
where
    T: Clone + Debug + Default + PartialEq + PartialOrd + Add<T, Output = T> + Sub<Output = T>,
{
    #[allow(unused)]
    pub(crate) fn clipped_bounds(&self) -> Bounds<T> {
        self.bounds.intersect(&self.content_mask.bounds)
    }
}

impl From<Path<ScaledPixels>> for Primitive {
    fn from(path: Path<ScaledPixels>) -> Self {
        Primitive::Path(path)
    }
}

#[derive(Clone, Debug)]
#[repr(C)]
pub(crate) struct PathVertex<P: Clone + Debug + Default + PartialEq> {
    pub(crate) xy_position: Point<P>,
    pub(crate) st_position: Point<f32>,
    pub(crate) content_mask: ContentMask<P>,
}

impl PathVertex<Pixels> {
    pub fn scale(&self, factor: f32) -> PathVertex<ScaledPixels> {
        PathVertex {
            xy_position: self.xy_position.scale(factor),
            st_position: self.st_position,
            content_mask: self.content_mask.scale(factor),
        }
    }
}

#[cfg(test)]
mod transform_tests {
    use super::*;

    #[test]
    fn cached_paint_reuses_untransformed_geometry_under_the_new_parent() {
        let bounds = Bounds::new(
            point(Pixels(20.), Pixels(30.)),
            crate::size(Pixels(100.), Pixels(60.)),
        );
        let original = Quad {
            bounds: bounds.scale(2.),
            content_mask: ContentMask {
                bounds: bounds.scale(2.),
            },
            ..Quad::default()
        };
        let paint = |scale, dy| {
            PaintTransform::new(scale, point(Pixels(0.), Pixels(dy)), point(1., 1.))
                .in_scene(bounds, 2.)
        };
        let mut first = Scene::default();
        first.push_transform(paint(0.5, 3.), bounds.scale(2.), false);
        let start = first.len();
        first.insert_primitive(original);
        let range = start..first.len();
        first.pop_transform();

        let mut second = Scene::default();
        second.push_transform(paint(0.75, -3.), bounds.scale(2.), false);
        second.replay(range, &first);
        second.pop_transform();
        assert_eq!(
            first.quads[0].bounds.origin,
            point(ScaledPixels(140.), ScaledPixels(126.))
        );
        assert_eq!(
            second.quads[0].bounds.origin,
            point(ScaledPixels(90.), ScaledPixels(84.))
        );
        assert_eq!(
            second.quads[0].bounds.size,
            crate::size(ScaledPixels(150.), ScaledPixels(90.))
        );
    }
}
