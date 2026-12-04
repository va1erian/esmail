//! The reading pane on lazywebview (`win32ui-webview`).

use std::cell::Cell;
use std::hash::{BuildHasher, RandomState};
use std::rc::Rc;

use lazywebview::ColorScheme;
use win32ui::prelude::*;
use win32ui_webview::{WebView, WebViewEvent};

use esmail_win32::core_glue::links::{ATTACHMENT_SCHEME, RECONNECT_SCHEME};

use super::super::Msg;
use super::ImageFetcher;

/// esMail's own link schemes, which the header block and notices use.
const INTERNAL_SCHEMES: [&str; 2] = [ATTACHMENT_SCHEME, RECONNECT_SCHEME];

pub struct BodyView {
    view: WebView<Msg>,
    links: InternalLinks,
}

impl BodyView {
    /// Creates the view, empty until the first `load`; frames arrive as
    /// `Msg::Frame` and clicked links as `Msg::Link`.
    pub fn new(ui: &mut Ui<Msg>) -> win32ui::Result<BodyView> {
        let links = InternalLinks::default();
        let carrier = links.clone();
        let view = WebView::new(
            ui,
            String::new(),
            || Msg::Frame,
            move |event| match event {
                WebViewEvent::LinkClicked(href) => Some(Msg::Link(carrier.restore(href))),
            },
        )?;
        Ok(BodyView { view, links })
    }

    /// Shows `html`. `own_links` is the part esMail wrote itself and which
    /// comes first in `html` (the header block, or a whole notice): only its
    /// internal links are carried, never a message's text.
    pub fn load(&self, html: String, own_links: &str) {
        self.view.load(self.links.carry(html, own_links));
    }

    pub fn set_background(&self, color: Color) {
        self.view.set_background(color);
    }

    /// What `@media (prefers-color-scheme)` sees: dark only when esMail shows
    /// the page on its dark palette, so a message shown as written (on white)
    /// keeps its light design.
    pub fn set_dark(&self, dark: bool) {
        self.view.set_color_scheme(if dark { ColorScheme::Dark } else { ColorScheme::Light });
    }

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

/// Carries esMail's own links through the view, which only reports clicks on
/// `http`, `https`, `mailto` and `tel` links. Until win32ui-webview lets the
/// host vet the schemes itself, an internal link is sent in as a `tel:` link
/// behind a random prefix and turned back on the way out, so
/// `core_glue::links::classify` still decides every click.
///
/// The sanitiser keeps `tel:` links in a message, so the prefix must not be
/// guessable: it is drawn anew for every page. A page's CSS could leak its own
/// prefix through a remote image request, but a page cannot change itself
/// (there is no script), and every later page has another. A carried link
/// that is not restored stays `tel:`, which `classify` refuses.
#[derive(Clone, Default)]
struct InternalLinks {
    /// The current page's random part; shared with the view's event handler.
    token: Rc<Cell<u64>>,
}

impl InternalLinks {
    fn prefix(&self) -> String {
        format!("tel:esmail-{:016x}/", self.token.get())
    }

    /// `html` with the internal links of its leading `own_links` part behind a
    /// fresh prefix.
    fn carry(&self, mut html: String, own_links: &str) -> String {
        self.token.set(RandomState::new().hash_one(0u8));
        let prefix = self.prefix();
        for scheme in INTERNAL_SCHEMES {
            let href = format!("href=\"{scheme}:");
            let own = own_links.matches(&href).count();
            if own > 0 {
                html = html.replacen(&href, &format!("href=\"{prefix}{scheme}:"), own);
            }
        }
        html
    }

    /// The link a clicked `href` stands for.
    fn restore(&self, href: String) -> String {
        match href.strip_prefix(&self.prefix()) {
            Some(internal) => internal.to_string(),
            None => href,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use esmail_win32::core_glue::links::{LinkAction, classify, reconnect_href, save_href};

    fn hrefs(html: &str) -> Vec<String> {
        html.split("href=\"").skip(1).map(|rest| rest[..rest.find('"').unwrap()].to_string()).collect()
    }

    #[test]
    fn internal_links_survive_the_round_trip() {
        let links = InternalLinks::default();
        let own = format!("<a href=\"{}\">Save</a><a href=\"{}\">Reconnect</a>", save_href(2), reconnect_href(1));
        let carried = hrefs(&links.carry(own.clone(), &own));
        assert!(carried.iter().all(|href| href.starts_with("tel:")), "{carried:?}");
        assert_eq!(classify(&links.restore(carried[0].clone())), LinkAction::SaveAttachment(2));
        assert_eq!(classify(&links.restore(carried[1].clone())), LinkAction::Reconnect(1));
    }

    #[test]
    fn only_esmails_own_links_are_carried() {
        let links = InternalLinks::default();
        let own = format!("<a href=\"{}\">Save</a>", save_href(0));
        let body = format!("<p>a mail quoting href=\"{}\"</p><a href=\"https://example.com/\">x</a>", save_href(0));
        let html = links.carry(format!("{own}{body}"), &own);
        assert!(html.ends_with(&body), "{html}");
        assert_eq!(links.restore("https://example.com/".to_string()), "https://example.com/");
    }

    #[test]
    fn the_prefix_of_an_earlier_page_is_refused() {
        let links = InternalLinks::default();
        let own = format!("<a href=\"{}\">Open</a>", save_href(0));
        let first = hrefs(&links.carry(own.clone(), &own)).remove(0);
        links.carry(own.clone(), &own);
        assert!(matches!(classify(&links.restore(first)), LinkAction::Refuse(_)));
    }
}
