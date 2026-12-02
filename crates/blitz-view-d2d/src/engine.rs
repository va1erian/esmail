//! The engine thread: it owns the Blitz document (which is `!Send`), lays it
//! out, and rasterises the tiles the widget asks for, newest request first.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};

use blitz_dom::{BaseDocument, FontContext};
use blitz_traits::shell::ShellProvider;
use win32ui::RgbaImage;

use crate::fonts;
use crate::links::{Link, LinkTable};
use crate::net::Images;
use crate::raster::{self, TileRaster};
use crate::selection::{self, Select};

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
    /// Changes the text selection.
    Select(Select),
    /// The widget is gone. Blitz's own handle on the queue keeps it open,
    /// so the engine ends on this rather than on the queue closing.
    Close,
}

/// What the engine tells the widget.
pub(crate) enum Output {
    /// The page was laid out or its selection changed: every tile drawn
    /// before is stale.
    Layout {
        layout: u64,
        /// The page's height in device pixels.
        height: u32,
        links: Arc<LinkTable>,
        /// The selected text, for copying.
        selection: Option<String>,
    },
    /// A tile of layout `layout`, at `index`.
    Tile {
        layout: u64,
        index: u32,
        image: RgbaImage,
    },
}

/// What a batch of commands leaves to redo, least to most.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Update {
    None,
    /// Draw the tiles again (the selection changed).
    Repaint,
    /// Lay the page out again, then draw it.
    Relayout,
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
    /// The page's HTML. The document is built from it once the viewport is
    /// known, and again when the width changes (see [`raster::document`]).
    source: String,
    /// Built once: scanning the system's fonts costs more than a page.
    fonts: FontContext,
    images: Arc<Images>,
    page: u64,
    raster: TileRaster,
    viewport: (u32, u32, f32),
    background: [u8; 3],
    layout: u64,
    /// The last layout's page height (device pixels) and links, resent when
    /// only the selection changes.
    height: u32,
    links: Arc<LinkTable>,
    /// Whether `height` and `links` are the current document's.
    laid_out: bool,
    wanted: VecDeque<u32>,
}

impl Engine {
    pub(crate) fn new(
        to_self: Sender<Command>,
        out: Sender<(u64, Output)>,
        wake: Wake,
        images: Arc<Images>,
    ) -> Engine {
        Engine {
            to_self,
            out,
            wake,
            doc: None,
            source: String::new(),
            fonts: fonts::context(),
            images,
            page: 0,
            raster: TileRaster::new(),
            viewport: (0, 0, 1.0),
            background: [255, 255, 255],
            layout: 0,
            height: 0,
            links: Arc::default(),
            laid_out: false,
            wanted: VecDeque::new(),
        }
    }

    pub(crate) fn run(mut self, rx: Receiver<Command>) {
        while let Ok(first) = rx.recv() {
            if !self.apply(std::iter::once(first).chain(rx.try_iter())) {
                return;
            }
            while let Some(index) = self.next_tile(&rx) {
                self.draw_tile(index);
            }
        }
    }

    /// The most urgent tile still wanted, after folding in any command that
    /// arrived meanwhile: tiles are drawn one at a time so a scroll reorders
    /// the rest at once.
    fn next_tile(&mut self, rx: &Receiver<Command>) -> Option<u32> {
        if !self.apply(rx.try_iter()) {
            return None;
        }
        self.wanted.pop_front()
    }

    /// Applies a batch of commands; returns `false` once the widget is gone.
    fn apply(&mut self, commands: impl Iterator<Item = Command>) -> bool {
        let mut update = Update::None;
        for command in commands {
            if matches!(command, Command::Close) {
                self.wanted.clear();
                return false;
            }
            update = update.max(self.handle(command));
        }
        match update {
            Update::None => {}
            Update::Repaint => self.repaint(),
            Update::Relayout => self.relayout(),
        }
        true
    }

    /// Applies `command`; returns what the page needs redone.
    fn handle(&mut self, command: Command) -> Update {
        match command {
            Command::Load { page, html } => {
                self.page = page;
                self.doc = None;
                self.wanted.clear();
                self.source = html;
                self.images.start_page(page);
                Update::Relayout
            }
            Command::Viewport {
                width,
                height,
                scale,
            } => {
                let changed = (width, height, scale) != self.viewport;
                if (width, scale) != (self.viewport.0, self.viewport.2) {
                    self.doc = None;
                }
                self.viewport = (width, height, scale);
                if changed {
                    Update::Relayout
                } else {
                    Update::None
                }
            }
            Command::Background(rgb) => {
                let changed = rgb != self.background;
                self.background = rgb;
                if changed {
                    Update::Repaint
                } else {
                    Update::None
                }
            }
            Command::Tiles(tiles) => {
                self.wanted = tiles.into();
                Update::None
            }
            Command::Relayout => Update::Relayout,
            Command::Select(select) => match &mut self.doc {
                Some(doc) => {
                    if selection::apply(doc, select) {
                        Update::Repaint
                    } else {
                        Update::None
                    }
                }
                None => Update::None,
            },
            Command::Close => Update::None,
        }
    }

    fn relayout(&mut self) {
        let (width, height, scale) = self.viewport;
        if width == 0 || height == 0 {
            return;
        }
        if self.doc.is_none() {
            self.laid_out = false;
            let shell = Arc::new(Shell(self.to_self.clone()));
            self.doc = Some(raster::document(
                &self.source,
                (width, height),
                scale,
                self.fonts.clone(),
                self.images.provider(self.page),
                shell,
            ));
        }
        let Some(doc) = &mut self.doc else { return };
        // Drawing tiles leaves the document scrolled to the last one, which
        // the new viewport would clamp, asking Blitz for another layout.
        doc.set_viewport_scroll(blitz_dom::Point { x: 0.0, y: 0.0 });
        doc.set_viewport(raster::viewport(width, height, scale));
        doc.resolve(0.0);
        if doc.has_pending_critical_resources() {
            return;
        }
        self.laid_out = true;
        self.height = (raster::content_height(doc) * scale).ceil() as u32;
        self.links = Arc::new(links(doc));
        self.repaint();
    }

    /// Makes every tile stale, keeping the layout.
    fn repaint(&mut self) {
        // Before the first layout of this document there is nothing to keep.
        let Some(doc) = self.doc.as_ref().filter(|_| self.laid_out) else {
            return;
        };
        self.layout += 1;
        let selection = selection::selected_text(doc);
        self.send(Output::Layout {
            layout: self.layout,
            height: self.height,
            links: Arc::clone(&self.links),
            selection,
        });
    }

    fn draw_tile(&mut self, index: u32) {
        let Some(doc) = &mut self.doc else { return };
        if doc.has_pending_critical_resources() {
            return;
        }
        let width = self.viewport.0;
        let pixels = self.raster.draw(
            doc,
            (width, TILE_HEIGHT),
            index * TILE_HEIGHT,
            self.background,
        );
        let image = RgbaImage {
            width,
            height: TILE_HEIGHT,
            pixels,
        };
        self.send(Output::Tile {
            layout: self.layout,
            index,
            image,
        });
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
    let links = anchors
        .iter()
        .filter_map(|&id| {
            let href = doc.get_node(id)?.attr(blitz_dom::local_name!("href"))?;
            let href = href.trim().to_string();
            let rects = doc
                .node_client_rects(id)
                .into_iter()
                .map(|r| {
                    [
                        r.x as f32,
                        r.y as f32,
                        (r.x + r.width) as f32,
                        (r.y + r.height) as f32,
                    ]
                })
                .collect();
            Some(Link { href, rects })
        })
        .collect();
    LinkTable::new(links)
}
