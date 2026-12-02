//! The owner-drawn [`BlitzWidget`] behind [`BlitzHtmlView`](crate::BlitzHtmlView):
//! it scrolls by drawing the engine's tiles at an offset, so a scroll step
//! costs a few bitmap draws and never waits for the engine.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};

use win32ui::d2d::{D2dCanvas, ImageId, Interpolation, RectF};
use win32ui::gdi::Canvas;
use win32ui::{
    Color, RgbaImage, CursorShape, CustomWidget, Input, Key, MouseButton, Rect as PxRect, Renderer, Size,
    Theme, WidgetCx,
};

use crate::engine::{Command, Output, TILE_HEIGHT, Wake};
use crate::links::LinkTable;
use crate::view::BlitzHtmlViewEvent;

/// How many device-independent pixels one wheel notch scrolls.
const WHEEL_LINE_DIP: f32 = 60.0;
/// How many device-independent pixels one arrow-key press scrolls.
const KEY_LINE_DIP: f32 = 40.0;
/// The most tile pixels kept uploaded, in bytes. A typical message fits
/// whole, so scrolling back never redraws a tile; past it, the tiles
/// farthest from the viewport go first.
const TILE_BUDGET_BYTES: usize = 48 * 1024 * 1024;

/// An uploaded tile, its width in device pixels and the layout it was drawn
/// for.
struct Tile {
    layout: u64,
    id: ImageId,
    width: u32,
}

/// Frame counts for judging scrolling: how many frames were painted, and how
/// many of them had part of the viewport without a current tile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TileStats {
    /// Frames painted since the view was created.
    pub frames: u64,
    /// Frames where a visible tile was missing or from an older layout.
    pub incomplete: u64,
}

/// The newest layout the engine has reported for the current page.
struct Layout {
    id: u64,
    /// The page's height in device pixels.
    height: u32,
    links: Arc<LinkTable>,
}

/// All mutable state lives in `Cell`/`RefCell` fields because the win32ui
/// `CustomWidget` trait hands the widget `&self`.
pub(crate) struct BlitzWidget {
    tx: Sender<Command>,
    rx: Receiver<(u64, Output)>,
    wake: Wake,
    /// Numbers loads; output for an older page is dropped.
    page: Cell<u64>,
    layout: RefCell<Option<Layout>>,
    tiles: RefCell<HashMap<u32, Tile>>,
    /// Tiles received but not uploaded yet, with their layout. Uploading
    /// costs milliseconds a tile (a copy, premultiplying, a device bitmap),
    /// so tiles out of view go up one per frame.
    arrived: RefCell<HashMap<u32, (u64, RgbaImage)>>,
    /// Tiles of the previous page, released on the next paint (releasing
    /// needs the canvas).
    discarded: RefCell<Vec<ImageId>>,
    /// The last tile request sent, so an unchanged one is not resent.
    requested: RefCell<Vec<u32>>,
    viewport: Cell<(u32, u32, f32)>,
    background: Cell<Color>,
    /// Vertical scroll offset in device-independent pixels.
    scroll: Cell<f32>,
    viewport_height: Cell<f32>,
    scale: Cell<f32>,
    stats: Cell<TileStats>,
}

impl BlitzWidget {
    pub(crate) fn new(
        tx: Sender<Command>,
        rx: Receiver<(u64, Output)>,
        wake: Wake,
        scale: f32,
    ) -> BlitzWidget {
        BlitzWidget {
            tx,
            rx,
            wake,
            page: Cell::new(0),
            layout: RefCell::new(None),
            tiles: RefCell::new(HashMap::new()),
            arrived: RefCell::new(HashMap::new()),
            discarded: RefCell::new(Vec::new()),
            requested: RefCell::new(Vec::new()),
            viewport: Cell::new((0, 0, scale)),
            background: Cell::new(Color::rgb(255, 255, 255)),
            scroll: Cell::new(0.0),
            viewport_height: Cell::new(0.0),
            scale: Cell::new(scale),
            stats: Cell::new(TileStats::default()),
        }
    }

    /// Shows a new page; the current one stays out of sight until then.
    pub(crate) fn load(&self, html: String) {
        let page = self.page.get() + 1;
        self.page.set(page);
        let _ = self.tx.send(Command::Load { page, html });
        self.layout.borrow_mut().take();
        self.discarded.borrow_mut().extend(self.tiles.borrow_mut().drain().map(|(_, t)| t.id));
        self.arrived.borrow_mut().clear();
        self.requested.borrow_mut().clear();
        self.scroll.set(0.0);
    }

    pub(crate) fn set_background(&self, color: Color) {
        self.background.set(color);
        let _ = self.tx.send(Command::Background([color.r, color.g, color.b]));
    }

    /// Whether the page is laid out and every visible tile is current.
    pub(crate) fn is_ready(&self) -> bool {
        let layout = self.layout.borrow();
        let Some(layout) = layout.as_ref() else { return false };
        let tiles = self.tiles.borrow();
        self.visible_tiles(layout.height)
            .all(|i| tiles.get(&i).is_some_and(|t| t.layout == layout.id))
    }

    pub(crate) fn set_scroll(&self, y: f32) {
        self.scroll.set(y.max(0.0));
    }

    pub(crate) fn scroll(&self) -> f32 {
        self.scroll.get()
    }

    pub(crate) fn stats(&self) -> TileStats {
        self.stats.get()
    }

    /// The scroll offset in whole device pixels, so tiles land on pixel
    /// boundaries and are drawn unscaled.
    fn scroll_px(&self) -> u32 {
        (self.scroll.get() * self.scale.get()).round() as u32
    }

    fn visible_tiles(&self, page_height: u32) -> std::ops::Range<u32> {
        let top = self.scroll_px();
        let bottom = (top + self.viewport.get().1).min(page_height);
        top / TILE_HEIGHT..bottom.div_ceil(TILE_HEIGHT).max(top / TILE_HEIGHT + 1)
    }

    fn max_scroll(&self) -> f32 {
        let height = self.layout.borrow().as_ref().map_or(0, |l| l.height);
        (height as f32 / self.scale.get() - self.viewport_height.get()).max(0.0)
    }

    fn scroll_by(&self, delta: f32) {
        self.scroll.set((self.scroll.get() + delta).clamp(0.0, self.max_scroll()));
    }

    /// Takes in the engine's output: a new layout makes every tile stale (they
    /// stay on screen until redrawn); a tile replaces the one at its index.
    fn poll(&self, canvas: &mut D2dCanvas) {
        for id in self.discarded.borrow_mut().drain(..) {
            canvas.forget_image(id);
        }
        for (page, output) in self.rx.try_iter() {
            if page != self.page.get() {
                continue;
            }
            match output {
                Output::Layout { layout, height, links } => {
                    *self.layout.borrow_mut() = Some(Layout { id: layout, height, links });
                    self.requested.borrow_mut().clear();
                }
                Output::Tile { layout, index, image } => {
                    self.arrived.borrow_mut().insert(index, (layout, image));
                }
            }
        }
    }

    /// Uploads the arrived tiles in view, and one more, the nearest.
    fn upload(&self, canvas: &mut D2dCanvas) {
        let Some(height) = self.layout.borrow().as_ref().map(|l| l.height) else { return };
        let visible = self.visible_tiles(height);
        let mut arrived = self.arrived.borrow_mut();
        let next = arrived
            .keys()
            .filter(|i| !visible.contains(i))
            .min_by_key(|&&i| i.abs_diff(visible.start).min(i.abs_diff(visible.end)))
            .copied();
        let mut tiles = self.tiles.borrow_mut();
        for index in visible.chain(next) {
            if let Some((layout, image)) = arrived.remove(&index) {
                let id = canvas.image(&image);
                let tile = Tile { layout, id, width: image.width };
                if let Some(old) = tiles.insert(index, tile) {
                    canvas.forget_image(old.id);
                }
            }
        }
        // Repaints coalesce, so the engine's one wake per tile may have
        // already been spent: ask for the next frame here.
        if !arrived.is_empty() {
            (self.wake)();
        }
    }

    /// Asks for the tiles that are missing or stale, nearest the viewport
    /// first, as far out as the budget allows; drops the tiles beyond it.
    fn request_tiles(&self, canvas: &mut D2dCanvas) {
        let layout = self.layout.borrow();
        let Some(layout) = layout.as_ref() else { return };
        let width = self.viewport.get().0 as usize;
        let budget = (TILE_BUDGET_BYTES / (width * TILE_HEIGHT as usize * 4).max(1)).max(1) as u32;
        let count = layout.height.div_ceil(TILE_HEIGHT).max(1);
        let visible = self.visible_tiles(layout.height);
        let mut order: Vec<u32> = (0..count).collect();
        // Below the viewport before the same distance above: reading goes down.
        order.sort_by_key(|&i| {
            if i < visible.start {
                2 * (visible.start - i)
            } else if i >= visible.end {
                2 * (i + 1 - visible.end) - 1
            } else {
                0
            }
        });
        order.truncate(budget as usize);

        let mut tiles = self.tiles.borrow_mut();
        tiles.retain(|index, tile| {
            let keep = order.contains(index);
            if !keep {
                canvas.forget_image(tile.id);
            }
            keep
        });
        let mut arrived = self.arrived.borrow_mut();
        arrived.retain(|index, _| order.contains(index));
        let current = |i: &u32| {
            tiles.get(i).is_some_and(|t| t.layout == layout.id)
                || arrived.get(i).is_some_and(|(l, _)| *l == layout.id)
        };
        let wanted: Vec<u32> = order.iter().copied().filter(|i| !current(i)).collect();
        let mut requested = self.requested.borrow_mut();
        if *requested != wanted {
            let _ = self.tx.send(Command::Tiles(wanted.clone()));
            *requested = wanted;
        }
    }

    fn paint_tiles(&self, canvas: &mut D2dCanvas) {
        let layout = self.layout.borrow();
        let tiles = self.tiles.borrow();
        let scale = self.scale.get();
        let scroll = self.scroll_px() as f32;
        let mut complete = layout.is_some();
        if let Some(layout) = layout.as_ref() {
            for index in self.visible_tiles(layout.height) {
                let top = (index * TILE_HEIGHT) as f32 - scroll;
                // At its own pixel size, so it maps 1:1 onto device pixels
                // even when the view's width in DIPs is fractional there.
                let dest = |width: u32| {
                    RectF::new(0.0, top / scale, width as f32 / scale, (top + TILE_HEIGHT as f32) / scale)
                };
                match tiles.get(&index) {
                    Some(tile) => {
                        complete &= tile.layout == layout.id;
                        canvas.draw_image(tile.id, dest(tile.width), None, 1.0, Interpolation::Nearest);
                    }
                    None => complete = false,
                }
            }
        }
        let mut stats = self.stats.get();
        stats.frames += 1;
        stats.incomplete += u64::from(!complete);
        self.stats.set(stats);
    }

    /// The page point (CSS pixels) under a client point in device pixels.
    fn page_point(&self, x: i32, y: i32) -> (f32, f32) {
        let scale = self.scale.get();
        (x as f32 / scale, y as f32 / scale + self.scroll.get())
    }

    fn href_at(&self, x: i32, y: i32) -> Option<String> {
        let (x, y) = self.page_point(x, y);
        let layout = self.layout.borrow();
        layout.as_ref()?.links.href_at(x, y).map(str::to_string)
    }

    fn scroll_key(&self, key: Key) -> bool {
        let page = self.viewport_height.get();
        let delta = if key == Key::DOWN {
            KEY_LINE_DIP
        } else if key == Key::UP {
            -KEY_LINE_DIP
        } else if key == Key::PAGE_DOWN || key == Key::SPACE {
            page
        } else if key == Key::PAGE_UP {
            -page
        } else if key == Key::HOME {
            -self.scroll.get()
        } else if key == Key::END {
            self.max_scroll() - self.scroll.get()
        } else {
            return false;
        };
        self.scroll_by(delta);
        true
    }
}

impl CustomWidget for BlitzWidget {
    type Event = BlitzHtmlViewEvent;

    // Direct2D only; the GDI fallback (when Direct2D cannot create a surface)
    // leaves the page blank.
    fn renderer(&self) -> Renderer {
        Renderer::Direct2D
    }

    fn paint(&self, _canvas: &Canvas, _bounds: PxRect, _theme: &Theme) {}

    fn paint_d2d(&self, canvas: &mut D2dCanvas, bounds: RectF, _theme: &Theme) {
        let scale = canvas.scale();
        self.scale.set(scale);
        self.viewport_height.set(bounds.height());
        let viewport = (
            (bounds.width() * scale).round().max(1.0) as u32,
            (bounds.height() * scale).round().max(1.0) as u32,
            scale,
        );
        if viewport != self.viewport.get() {
            self.viewport.set(viewport);
            let (width, height, scale) = viewport;
            let _ = self.tx.send(Command::Viewport { width, height, scale });
        }
        self.poll(canvas);
        self.scroll.set(self.scroll.get().clamp(0.0, self.max_scroll()));
        self.upload(canvas);
        self.request_tiles(canvas);
        canvas.clear(self.background.get());
        self.paint_tiles(canvas);
    }

    fn input(&self, input: Input, cx: &mut WidgetCx<BlitzHtmlViewEvent>) {
        match input {
            Input::MouseWheel { delta, horizontal: false, .. } => {
                self.scroll_by(-delta as f32 / 120.0 * WHEEL_LINE_DIP);
                cx.invalidate();
            }
            Input::MouseDown { button: MouseButton::Left, .. } => cx.focus(),
            Input::MouseMove { x, y, .. } => {
                let cursor = match self.href_at(x, y) {
                    Some(_) => CursorShape::Hand,
                    None => CursorShape::Arrow,
                };
                cx.cursor(cursor);
            }
            Input::MouseUp { x, y, button: MouseButton::Left, .. } => {
                if let Some(href) = self.href_at(x, y) {
                    cx.emit(BlitzHtmlViewEvent::LinkClicked(href));
                }
            }
            Input::MouseLeave => cx.cursor(CursorShape::Arrow),
            Input::KeyDown { key, .. } => {
                if self.scroll_key(key) {
                    cx.invalidate();
                }
            }
            _ => {}
        }
    }

    fn preferred_size(&self, _dpi: u32) -> Option<Size> {
        None
    }
}
