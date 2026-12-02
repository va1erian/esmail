//! The public [`BlitzHtmlView`]: an HTML view hosted in its own win32ui child
//! window, laid out and rasterised by Blitz on an engine thread.

use std::sync::{Arc, mpsc};

use win32ui::{Custom, Result, Ui};

use crate::engine::{Engine, Wake};
use crate::widget::{BlitzWidget, TileStats};

/// An event raised by a [`BlitzHtmlView`], mapped to the app's message type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlitzHtmlViewEvent {
    /// The user clicked a link (an `<a href>`); the host decides what to do
    /// with it.
    LinkClicked(String),
}

/// An HTML view hosted in its own win32ui child window. Its API mirrors
/// `litehtml_view_d2d::HtmlView`, so a host can switch engines.
///
/// `on_frame` is the app message that tells the host the engine has sent
/// something new (call [`invalidate`](Self::invalidate) on it), and
/// `on_event` maps the view's [`BlitzHtmlViewEvent`]s to the app's `Msg`.
pub struct BlitzHtmlView<M: 'static> {
    widget: Custom<BlitzWidget, M>,
}

impl<M: Send + 'static> BlitzHtmlView<M> {
    /// Creates the view, loading `html`, and starts its engine thread.
    pub fn new(
        ui: &mut Ui<M>,
        html: String,
        on_frame: impl Fn() -> M + Send + Sync + 'static,
        on_event: impl Fn(BlitzHtmlViewEvent) -> Option<M> + 'static,
    ) -> Result<BlitzHtmlView<M>> {
        let (tx, rx) = mpsc::channel();
        let (out_tx, out_rx) = mpsc::channel();
        let scale = ui.dpi() as f32 / 96.0;
        let proxy = ui.proxy();
        let wake: Wake = Arc::new(move || {
            let _ = proxy.send(on_frame());
        });
        let widget = Custom::new(ui, BlitzWidget::new(tx.clone(), out_rx, Arc::clone(&wake), scale))?
            .on_event(on_event);

        if let Err(e) = std::thread::Builder::new()
            .name("blitz-d2d-engine".to_string())
            .spawn(move || Engine::new(tx, out_tx, wake).run(rx))
        {
            log::error!("blitz-view-d2d: could not start the engine thread: {e}");
        }

        let view = BlitzHtmlView { widget };
        view.load(html);
        Ok(view)
    }

    /// Loads a new page, replacing whatever is currently shown.
    pub fn load(&self, html: String) {
        self.widget.widget().borrow().load(html);
        self.widget.invalidate();
    }

    /// Sets the colour shown behind the document and wherever it paints
    /// nothing (white by default).
    pub fn set_background(&self, color: win32ui::Color) {
        self.widget.widget().borrow().set_background(color);
        self.widget.invalidate();
    }

    /// Whether the page is laid out and everything in view is drawn.
    pub fn is_ready(&self) -> bool {
        self.widget.widget().borrow().is_ready()
    }

    /// Sets the vertical scroll offset (device-independent pixels).
    pub fn set_scroll(&self, y: f32) {
        self.widget.widget().borrow().set_scroll(y);
        self.widget.invalidate();
    }

    /// The vertical scroll offset (device-independent pixels), as clamped by
    /// the last paint.
    pub fn scroll(&self) -> f32 {
        self.widget.widget().borrow().scroll()
    }

    /// How many frames were painted, and how many showed an incomplete page.
    pub fn tile_stats(&self) -> TileStats {
        self.widget.widget().borrow().stats()
    }

    /// Repaints the view (call it when `on_frame` arrives).
    pub fn invalidate(&self) {
        self.widget.invalidate();
    }
}

impl<M: 'static> win32ui::AsControl for BlitzHtmlView<M> {
    fn control(&self) -> &win32ui::Control {
        self.widget.control()
    }
}
