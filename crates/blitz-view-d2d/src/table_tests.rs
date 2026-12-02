//! How the vendored blitz-dom lays out the tables of real mail (see
//! vendor/blitz-dom/ESMAIL-PATCHES.md).

use std::sync::Arc;

use blitz_dom::BaseDocument;
use blitz_traits::shell::DummyShellProvider;

use crate::net::Images;
use crate::{fonts, raster};

const STYLE: &str = "<style>body{margin:0;font:16px Arial} td{padding:0} \
                     table{border-spacing:0}</style>";

fn page(body: &str, width: u32) -> BaseDocument {
    let html = format!("<!doctype html>{STYLE}{body}");
    let mut doc = raster::document(
        &html,
        (width, 800),
        1.0,
        fonts::context(),
        Images::new().provider(0),
        Arc::new(DummyShellProvider),
    );
    doc.resolve(0.0);
    doc
}

/// The box of the element `#id`: its left and top edges from the page's
/// top-left corner, and its width.
fn place(doc: &BaseDocument, id: &str) -> (f32, f32, f32) {
    let node = doc.query_selector(&format!("#{id}")).unwrap().unwrap();
    let mut node = doc.get_node(node).unwrap();
    let width = node.final_layout().size.width;
    let (mut x, mut y) = (0.0, 0.0);
    loop {
        let at = node.final_layout().location;
        (x, y) = (x + at.x, y + at.y);
        match node.layout_parent.get() {
            Some(parent) => node = doc.get_node(parent).unwrap(),
            None => return (x, y, width),
        }
    }
}

#[test]
fn block_cells_stack_even_with_whitespace_between() {
    let doc = page(
        "<style>td{display:block}</style><table><tr>\n<td id=a>AAA</td>\n<td id=b>BBB</td>\n</tr></table>",
        600,
    );
    let (a, b) = (place(&doc, "a"), place(&doc, "b"));
    assert_eq!(a.0, b.0);
    assert!(b.1 > a.1, "{a:?} {b:?}");
}

#[test]
fn inline_block_cells_sit_side_by_side() {
    let doc = page(
        "<style>td{display:inline-block}</style><table><tr><td id=a>AAA</td><td id=b>BBB</td></tr></table>",
        600,
    );
    let (a, b) = (place(&doc, "a"), place(&doc, "b"));
    assert_eq!(a.1, b.1);
    assert!(b.0 > a.0, "{a:?} {b:?}");
}

#[test]
fn a_rowspan_covers_the_rows_stacked_blocks_add() {
    let doc = page(
        "<style>.b{display:block}</style><table><tr><td id=x rowspan=2>XXXX</td>\
         <td class=b id=a>AAA</td><td class=b id=b>BBB</td></tr><tr><td id=y>YYY</td></tr></table>",
        600,
    );
    let (x, a, b, y) = (place(&doc, "x"), place(&doc, "a"), place(&doc, "b"), place(&doc, "y"));
    assert!(a.0 > x.0 && b.0 == a.0 && b.1 > a.1, "{x:?} {a:?} {b:?}");
    // The next row's cell is beside the spanning cell, not under it.
    assert!(y.0 > x.0, "{x:?} {y:?}");
}

#[test]
fn a_table_is_as_wide_as_its_content_needs() {
    let doc = page(
        "<table id=t width=600 align=center><tr><td><table id=i width=640><tr><td>x</td></tr></table></td></tr></table>",
        800,
    );
    assert_eq!(place(&doc, "t").2, 640.0);
}

#[test]
fn a_fixed_layout_table_keeps_its_width() {
    let doc = page(
        "<table id=t style='table-layout:fixed;width:100px'><tr><td>AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA</td></tr></table>",
        600,
    );
    assert_eq!(place(&doc, "t").2, 100.0);
}
