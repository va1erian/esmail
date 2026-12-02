//! The reading pane: the message as esMail renders it (sanitised HTML with a
//! header block), laid out and painted by a Blitz web view (`xui-blitz`).
//!
//! Everything the window asks of the pane goes through [`Reader`], so the
//! engine behind it can change without touching the rest of the app. One view
//! shows every message: a new message is a new page in it.
//!
//! Nothing remote is ever loaded. The app installs no `xui_blitz::Fetcher`,
//! and without one a view opens only `data:`, `file:` and `about:` URLs: a
//! tracking pixel or remote style sheet in a message simply does not load,
//! and only the inline (`cid:` rewritten to `data:`) pictures appear.

use std::cell::Cell;

use esmail::imap::MailHeader;
use esmail::render::Attachment;
use esmail_glue::reading::{self, Appearance, Palette};
use xui_blitz::{BlitzView, BlitzViewEvent};
use xui_core::app::Ui;
use xui_core::backend::{Result, WidgetId};
use xui_core::geometry::Size;
use xui_core::layout::Constraints;
use xui_core::widget::Placeable;
use xui_core::{Color, Rect};

use super::Msg;
use super::blitz_fixes::COLLAPSED_BORDER_FIX;

/// Relative links in a message resolve against nothing.
const BASE_URL: &str = "about:blank";

/// The view in the pane the window layout places.
pub struct Reader {
    view: BlitzView<Msg>,
    appearance: Appearance,
    /// Whether the current page is a message whose load has not finished yet
    /// (the moment the message is fully on screen, logged as `render`).
    awaiting_load: Cell<bool>,
}

impl Reader {
    pub fn new(ui: &Ui<Msg>) -> Result<Reader> {
        let palette = if ui.theme().is_dark {
            Palette::DARK
        } else {
            Palette::LIGHT
        };
        let appearance = Appearance {
            palette,
            original_colours: false,
        };
        // Links, `mailto:` included, come back to the app: it decides.
        let view = BlitzView::builder(
            || Msg::ReaderFrame,
            |event| match event {
                BlitzViewEvent::LinkClicked(href) | BlitzViewEvent::LaunchUrl { url: href, .. } => {
                    Some(Msg::Link(href))
                }
                BlitzViewEvent::CopyRequested(text) => Some(Msg::Copy(text)),
                BlitzViewEvent::LoadingChanged(false) => Some(Msg::Loaded),
                _ => None,
            },
        )
        .background(Color::hex(palette.background))
        .html(reading::notice("Select a message to read it.", None, &palette))
        .build(ui, Rect::default())?;
        Ok(Reader {
            view,
            appearance,
            awaiting_load: Cell::new(false),
        })
    }

    /// Shows a fetched message.
    pub fn show_message(&self, header: &MailHeader, body: &str, attachments: &[Attachment]) {
        // As esMail's other frontend: the palette's colours unless the message
        // brings its own backgrounds, which then sit on white.
        let themed = self.appearance.themes_body(body);
        let palette = self.appearance.palette;
        let document = reading::document(header, body, attachments, &palette, themed);
        self.load(
            self.appearance.page_background(themed),
            format!("{COLLAPSED_BORDER_FIX}{document}"),
        );
        self.awaiting_load.set(true);
    }

    pub fn show_notice(&self, text: &str) {
        let palette = self.appearance.palette;
        self.load(palette.background, reading::notice(text, None, &palette));
        self.awaiting_load.set(false);
    }

    fn load(&self, background: u32, html: String) {
        self.view.set_background(Color::hex(background));
        self.view.set_scroll(0.0);
        self.view.load_html(html, BASE_URL);
    }

    /// The engine has a new frame for the pane.
    pub fn update(&self) {
        self.view.update();
    }

    /// The view finished a load: whether it is the message that has just been
    /// shown, for the first time.
    pub fn message_loaded(&self) -> bool {
        self.awaiting_load.replace(false)
    }
}

impl Placeable<Msg> for Reader {
    fn id(&self) -> WidgetId {
        self.view.id()
    }

    /// The pane takes whatever its `fill` entry gives it.
    fn measure(&self, _ui: &Ui<Msg>, _constraints: Constraints) -> Size {
        Size::new(0, 0)
    }

    /// The view's scrollbar is a child node: it follows the pane's new bounds.
    fn placed(&self, ui: &Ui<Msg>, rect: Rect) {
        Placeable::placed(&self.view, ui, rect);
    }
}
