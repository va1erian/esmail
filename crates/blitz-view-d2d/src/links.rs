//! The page's links as geometry, so the widget answers clicks and the hand
//! cursor on the UI thread without asking the engine.

/// An `<a href>` and the boxes it covers (one per line for an inline link),
/// as `[left, top, right, bottom]` in CSS pixels from the page's top-left.
pub(crate) struct Link {
    pub(crate) href: String,
    pub(crate) rects: Vec<[f32; 4]>,
}

/// Every link on a page.
#[derive(Default)]
pub(crate) struct LinkTable {
    links: Vec<Link>,
}

impl LinkTable {
    pub(crate) fn new(links: Vec<Link>) -> LinkTable {
        LinkTable { links }
    }

    /// The link under the page point `(x, y)` (CSS pixels). A link nested in
    /// another comes later in tree order, so the last match is the innermost.
    pub(crate) fn href_at(&self, x: f32, y: f32) -> Option<&str> {
        self.links
            .iter()
            .rev()
            .find(|link| {
                link.rects
                    .iter()
                    .any(|&[l, t, r, b]| (l..r).contains(&x) && (t..b).contains(&y))
            })
            .map(|link| link.href.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_innermost_link_under_a_point_wins() {
        let table = LinkTable::new(vec![
            Link { href: "outer".into(), rects: vec![[0.0, 0.0, 100.0, 100.0]] },
            Link { href: "inner".into(), rects: vec![[10.0, 10.0, 20.0, 20.0], [0.0, 50.0, 5.0, 60.0]] },
        ]);
        assert_eq!(table.href_at(15.0, 15.0), Some("inner"));
        assert_eq!(table.href_at(2.0, 55.0), Some("inner"));
        assert_eq!(table.href_at(50.0, 15.0), Some("outer"));
        assert_eq!(table.href_at(150.0, 15.0), None);
    }
}
