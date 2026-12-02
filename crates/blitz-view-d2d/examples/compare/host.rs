//! Either engine's view behind one interface, so the harness is the same code
//! for both.

use blitz_view_d2d::{BlitzHtmlView, BlitzHtmlViewEvent};
use litehtml_view_d2d::{HtmlView, HtmlViewEvent};
use win32ui::prelude::*;

use crate::app::Msg;
use crate::blitz_fixes::COLLAPSED_BORDER_FIX;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Blitz,
    Litehtml,
}

pub enum View {
    Blitz(BlitzHtmlView<Msg>),
    Litehtml(HtmlView<Msg>),
}

impl View {
    pub fn new(ui: &mut Ui<Msg>, engine: Engine, html: String) -> View {
        match engine {
            Engine::Blitz => View::Blitz(
                BlitzHtmlView::new(ui, page(engine, html), || Msg::Frame, |event| match event {
                    BlitzHtmlViewEvent::LinkClicked(href) => Some(Msg::Link(href)),
                })
                .expect("create the Blitz view"),
            ),
            Engine::Litehtml => View::Litehtml(
                HtmlView::new(ui, html, || Msg::Frame, |event| match event {
                    HtmlViewEvent::LinkClicked(href) => Some(Msg::Link(href)),
                })
                .expect("create the litehtml view"),
            ),
        }
    }

    pub fn load(&self, html: String) {
        match self {
            View::Blitz(v) => v.load(page(Engine::Blitz, html)),
            View::Litehtml(v) => v.load(html),
        }
    }

    pub fn is_ready(&self) -> bool {
        match self {
            View::Blitz(v) => v.is_ready(),
            View::Litehtml(v) => v.is_ready(),
        }
    }

    pub fn set_scroll(&self, y: f32) {
        match self {
            View::Blitz(v) => v.set_scroll(y),
            View::Litehtml(v) => v.set_scroll(y),
        }
    }

    pub fn scroll(&self) -> f32 {
        match self {
            View::Blitz(v) => v.scroll(),
            View::Litehtml(v) => v.scroll(),
        }
    }

    pub fn invalidate(&self) {
        match self {
            View::Blitz(v) => v.invalidate(),
            View::Litehtml(v) => v.invalidate(),
        }
    }

    /// Frames painted with part of the page missing so far (litehtml paints
    /// a whole frame or the previous one, so it has none).
    pub fn incomplete_frames(&self) -> u64 {
        match self {
            View::Blitz(v) => v.tile_stats().incomplete,
            View::Litehtml(_) => 0,
        }
    }

    pub fn hwnd(&self) -> Hwnd {
        match self {
            View::Blitz(v) => v.control().hwnd(),
            View::Litehtml(v) => v.control().hwnd(),
        }
    }

    pub fn fill(&self) -> LayoutItem {
        match self {
            View::Blitz(v) => v.fill(1),
            View::Litehtml(v) => v.fill(1),
        }
    }
}

/// The page as esMail's reading pane would hand it to the engine.
fn page(engine: Engine, html: String) -> String {
    match engine {
        Engine::Blitz => format!("{COLLAPSED_BORDER_FIX}{html}"),
        Engine::Litehtml => html,
    }
}
