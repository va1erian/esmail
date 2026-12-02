//! A page as Blitz holds it, and drawing horizontal bands of it ("tiles")
//! into RGBA pixels with `vello_cpu`.

use std::sync::Arc;

use anyrender::{ImageRenderer, PaintScene};
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{BaseDocument, DocumentConfig, FontContext};
use blitz_html::HtmlDocument;
use blitz_traits::net::NetProvider;
use blitz_traits::shell::{ColorScheme, ShellProvider, Viewport};
use kurbo::{Affine, Rect};
use peniko::{Color, Fill};

use crate::fixes;

/// Parses `html` and lays it out for a viewport `width`×`height` device
/// pixels at `scale` device pixels per CSS pixel.
///
/// Blitz 0.3.0-beta.2 does not rebuild table boxes a `@media` rule restyled
/// when the viewport changes, so a document resized across a breakpoint keeps
/// its old layout: it is built at its real width, and built again when the
/// width changes.
pub(crate) fn document(
    html: &str,
    (width, height): (u32, u32),
    scale: f32,
    fonts: FontContext,
    net: Arc<dyn NetProvider>,
    shell: Arc<dyn ShellProvider>,
) -> BaseDocument {
    let config = DocumentConfig {
        viewport: Some(viewport(width, height, scale)),
        base_url: Some("about:blank".to_string()),
        net_provider: Some(net),
        shell_provider: Some(shell),
        font_ctx: Some(fonts),
        ..DocumentConfig::default()
    };
    let mut doc = HtmlDocument::from_html(&as_html(html), config).into_inner();
    doc.add_user_agent_stylesheet(fixes::COLLAPSED_BORDERS);
    doc
}

/// A viewport `width`×`height` device pixels at `scale` device pixels per CSS
/// pixel. Mail is designed for a light page; the host themes it by stylesheet.
pub(crate) fn viewport(width: u32, height: u32, scale: f32) -> Viewport {
    Viewport::new(width, height, scale, ColorScheme::Light)
}

/// Blitz parses a page as XML when it starts like XHTML (an XML declaration,
/// an XHTML doctype, `<html xmlns>`), and one stray `&` in a mail then empties
/// the page. Mail is always served as `text/html`; a leading comment keeps
/// Blitz on its HTML parser and changes nothing else.
fn as_html(html: &str) -> std::borrow::Cow<'_, str> {
    let start = html.trim_start_matches('\u{feff}').trim_start();
    if start.starts_with("<?xml") || start.starts_with("<!DOCTYPE") || start.starts_with("<html") {
        format!("<!-- text/html -->{html}").into()
    } else {
        html.into()
    }
}

/// The page's height in CSS pixels.
pub(crate) fn content_height(doc: &BaseDocument) -> f32 {
    doc.try_root_element().map_or(0.0, |root| {
        let layout = root.final_layout();
        layout
            .size
            .height
            .max(layout.scrollable_overflow_rect.bottom)
    })
}

/// Draws tiles, keeping the rasteriser's buffers between them.
pub(crate) struct TileRaster {
    renderer: VelloCpuImageRenderer,
    size: (u32, u32),
}

impl TileRaster {
    pub(crate) fn new() -> TileRaster {
        TileRaster {
            renderer: VelloCpuImageRenderer::new(1, 1),
            size: (1, 1),
        }
    }

    /// The band of the page `width`×`height` device pixels whose top edge is
    /// `top` device pixels down the page, over `background` (RGB), as RGBA
    /// rows. Leaves the document scrolled to the band's top.
    pub(crate) fn draw(
        &mut self,
        doc: &mut BaseDocument,
        (width, height): (u32, u32),
        top: u32,
        background: [u8; 3],
    ) -> Vec<u8> {
        if self.size != (width, height) {
            self.renderer.resize(width, height);
            self.size = (width, height);
        }
        let scale = doc.viewport().scale_f64();
        // Blitz paints from the document's scroll position and culls to
        // `width`×`height` below it, so the band is "the viewport scrolled to
        // its top". Its pixel offset in CSS pixels is not always a whole
        // number; Blitz multiplies it back by the same scale.
        doc.set_viewport_scroll(blitz_dom::Point {
            x: 0.0,
            y: top as f64 / scale,
        });
        // `render` leaves the frame's commands in the render context: without
        // this each tile replays every earlier one, and pictures the image
        // cache has since evicted make vello_cpu panic.
        self.renderer.reset();
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        self.renderer.render_to_vec(
            |scene| {
                let [r, g, b] = background;
                scene.fill(
                    Fill::NonZero,
                    Affine::IDENTITY,
                    Color::from_rgb8(r, g, b),
                    None,
                    &Rect::new(0.0, 0.0, width as f64, height as f64),
                );
                blitz_paint::paint_scene(scene, doc, scale, width, height, 0, 0);
            },
            &mut pixels,
        );
        pixels
    }
}
