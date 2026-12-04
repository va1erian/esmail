//! The reading pane on Blitz (`blitz-view-d2d`).

use blitz_view_d2d::{BlitzHtmlView, BlitzHtmlViewEvent};
use win32ui::prelude::*;

use super::super::Msg;
use super::ImageFetcher;

pub struct BodyView {
    view: BlitzHtmlView<Msg>,
}

impl BodyView {
    /// Creates the view, empty until the first `load`; frames arrive as
    /// `Msg::Frame` and clicked links as `Msg::Link`.
    pub fn new(ui: &mut Ui<Msg>) -> win32ui::Result<BodyView> {
        let view = BlitzHtmlView::new(
            ui,
            String::new(),
            || Msg::Frame,
            |event| match event {
                BlitzHtmlViewEvent::LinkClicked(href) => Some(Msg::Link(href)),
            },
        )?;
        Ok(BodyView { view })
    }

    /// Blitz reports every link, so `_own_links` (see the lazywebview
    /// backend) is not needed.
    pub fn load(&self, html: String, _own_links: &str) {
        self.view.load(html);
    }

    pub fn set_background(&self, color: Color) {
        self.view.set_background(color);
    }

    /// Blitz has no colour-scheme input: the palette styles esMail puts into
    /// the document carry the theme on their own.
    pub fn set_dark(&self, _dark: bool) {}

    pub fn set_image_fetcher(&self, fetcher: Option<ImageFetcher>) {
        self.view.set_image_fetcher(fetcher);
    }

    pub fn is_ready(&self) -> bool {
        self.view.is_ready()
    }

    pub fn invalidate(&self) {
        self.view.invalidate();
    }
}

impl AsControl for BodyView {
    fn control(&self) -> &Control {
        self.view.control()
    }
}
