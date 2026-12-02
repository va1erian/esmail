//! The engine thread: it owns the Blitz document (which is `!Send`), lays it
//! out, and rasterises the tiles the widget asks for, newest request first.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};

use blitz_dom::BaseDocument;
use blitz_traits::shell::ShellProvider;
use win32ui::RgbaImage;

use crate::links::{Link, LinkTable};
use crate::raster::{self, TileRaster};

/// Tells the UI thread there is something new for the widget (posts the
/// host's `on_frame` message).
pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;

/// The height of a tile, in device pixels; a tile spans the view's width.
pub(crate) const TILE_HEIGHT: u32 = 512;

/// What the widget asks of the engine.
pub(crate) enum Command {
    /// Shows a new page, numbered by the widget: output is stamped with the
    /// page it is for.
    Load { page: u64, html: String },
    /// The view's size in device pixels and its scale (device pixels per DIP).
    Viewport { width: u32, height: u32, scale: f32 },
    /// The colour behind the page, as RGB.
    Background([u8; 3]),
    /// The tiles to draw, by index, most urgent first. Replaces the previous
    /// request.
    Tiles(Vec<u32>),
    /// Blitz has new work (a resource arrived) and wants a fresh layout.
    Relayout,
}

/// What the engine tells the widget.
pub(crate) enum Output {
    /// The page was laid out again: every tile drawn before is stale.
    Layout {
        layout: u64,
        /// The page's height in device pixels.
        height: u32,
        links: Arc<LinkTable>,
    },
    /// A tile of layout `layout`, at `index`.
    Tile { layout: u64, index: u32, image: RgbaImage },
}

/// Turns Blitz's redraw requests into [`Command::Relayout`]s on the engine's
/// own queue.
struct Shell(Sender<Command>);

impl ShellProvider for Shell {
    fn request_redraw(&self) {
        let _ = self.0.send(Command::Relayout);
    }
}

pub(crate) struct Engine {
    to_self: Sender<Command>,
    out: Sender<(u64, Output)>,
    wake: Wake,
    doc: Option<BaseDocument>,
    /// A page waiting for the first viewport, so it is laid out at its real
    /// size from the start (see [`raster::document`]).
    pending: Option<String>,
    page: u64,
    raster: TileRaster,
    viewport: (u32, u32, f32),
    background: [u8; 3],
    layout: u64,
    wanted: VecDeque<u32>,
}

impl Engine {
    pub(crate) fn new(
        to_self: Sender<Command>,
        out: Sender<(u64, Output)>,
        wake: Wake,
    ) -> Engine {
        Engine {
            to_self,
            out,
            wake,
            doc: None,
            pending: None,
            page: 0,
            raster: TileRaster::new(),
            viewport: (0, 0, 1.0),
            background: [255, 255, 255],
            layout: 0,
            wanted: VecDeque::new(),
        }
    }

    pub(crate) fn run(mut self, rx: Receiver<Command>) {
        while let Ok(first) = rx.recv() {
            self.apply(std::iter::once(first).chain(rx.try_iter()));
            while let Some(index) = self.next_tile(&rx) {
                self.draw_tile(index);
            }
        }
    }

    /// The most urgent tile still wanted, after folding in any command that
    /// arrived meanwhile: tiles are drawn one at a time so a scroll reorders
    /// the rest at once.
    fn next_tile(&mut self, rx: &Receiver<Command>) -> Option<u32> {
        self.apply(rx.try_iter());
        self.wanted.pop_front()
    }

    fn apply(&mut self, commands: impl Iterator<Item = Command>) {
        let mut relayout = false;
        for command in commands {
            relayout |= self.handle(command);
        }
        if relayout {
            self.relayout();
        }
    }

    /// Applies `command`; returns whether the page needs laying out again.
    fn handle(&mut self, command: Command) -> bool {
        match command {
            Command::Load { page, html } => {
                self.page = page;
                self.doc = None;
                self.wanted.clear();
                self.pending = Some(html);
                true
            }
            Command::Viewport { width, height, scale } => {
                let changed = (width, height, scale) != self.viewport;
                self.viewport = (width, height, scale);
                changed
            }
            Command::Background(rgb) => {
                let changed = rgb != self.background;
                self.background = rgb;
                changed
            }
            Command::Tiles(tiles) => {
                self.wanted = tiles.into();
                false
            }
            Command::Relayout => true,
        }
    }

    fn relayout(&mut self) {
        let (width, height, scale) = self.viewport;
        if width == 0 || height == 0 {
            return;
        }
        if let Some(html) = self.pending.take() {
            let shell = Arc::new(Shell(self.to_self.clone()));
            self.doc = Some(raster::document(&html, (width, height), scale, shell));
        }
        let Some(doc) = &mut self.doc else { return };
        doc.set_viewport(raster::viewport(width, height, scale));
        doc.resolve(0.0);
        if doc.has_pending_critical_resources() {
            return;
        }
        self.layout += 1;
        let height = (raster::content_height(doc) * scale).ceil() as u32;
        let links = Arc::new(links(doc));
        self.send(Output::Layout { layout: self.layout, height, links });
    }

    fn draw_tile(&mut self, index: u32) {
        let Some(doc) = &mut self.doc else { return };
        if doc.has_pending_critical_resources() {
            return;
        }
        let width = self.viewport.0;
        let pixels = self.raster.draw(doc, (width, TILE_HEIGHT), index * TILE_HEIGHT, self.background);
        let image = RgbaImage { width, height: TILE_HEIGHT, pixels };
        self.send(Output::Tile { layout: self.layout, index, image });
    }

    fn send(&self, output: Output) {
        if self.out.send((self.page, output)).is_ok() {
            (self.wake)();
        }
    }
}

/// Every `<a href>` on the page and the boxes it covers, in CSS pixels from
/// the page's top-left corner.
fn links(doc: &mut BaseDocument) -> LinkTable {
    doc.set_viewport_scroll(blitz_dom::Point { x: 0.0, y: 0.0 });
    let Ok(anchors) = doc.query_selector_all("a[href]") else {
        return LinkTable::default();
    };
    let base = doc.url().clone();
    let links = anchors
        .iter()
        .filter_map(|&id| {
            let href = doc.get_node(id)?.attr(blitz_dom::local_name!("href"))?;
            let href = base.join(href.trim()).map_or_else(|_| href.to_string(), String::from);
            let rects = doc
                .node_client_rects(id)
                .into_iter()
                .map(|r| [r.x as f32, r.y as f32, (r.x + r.width) as f32, (r.y + r.height) as f32])
                .collect();
            Some(Link { href, rects })
        })
        .collect();
    LinkTable::new(links)
}
