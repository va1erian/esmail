//! Text selection on the engine's document, through Blitz's selection API.
//! Blitz paints the highlight itself; the widget only reports the pointer.

use blitz_dom::{BaseDocument, NodeId};

/// A change to the selection, at page points in CSS pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Select {
    /// A press: one click places the caret (or, with `extend`, moves the
    /// selection's far end there), two select the word, three the paragraph.
    Press {
        x: f32,
        y: f32,
        clicks: u8,
        extend: bool,
    },
    /// A drag: moves the selection's far end to the point.
    DragTo { x: f32, y: f32 },
    /// The whole page's text.
    All,
}

/// Applies `select` to `doc`; returns whether the selection may have changed.
pub(crate) fn apply(doc: &mut BaseDocument, select: Select) -> bool {
    match select {
        Select::Press {
            x,
            y,
            clicks,
            extend,
        } => match doc.find_text_position(x, y) {
            Some((node, offset)) if extend && doc.has_text_selection() => {
                doc.update_selection_focus(node, offset);
                true
            }
            Some((node, offset)) => {
                let (start, end) = match clicks {
                    1 => (offset, offset),
                    2 => text_of(doc, node).map_or((offset, offset), |t| word_at(t, offset)),
                    _ => (0, text_of(doc, node).map_or(offset, str::len)),
                };
                doc.set_text_selection(node, start, node, end);
                true
            }
            None => {
                let had = doc.has_text_selection();
                doc.clear_text_selection();
                had
            }
        },
        Select::DragTo { x, y } => match doc.find_text_position(x, y) {
            Some((node, offset)) => {
                // Most moves stay within a character: no need to repaint.
                let before = doc.get_text_selection_ranges();
                doc.update_selection_focus(node, offset);
                doc.get_text_selection_ranges() != before
            }
            None => false,
        },
        Select::All => {
            let Some((first, last)) = text_bounds(doc) else {
                return false;
            };
            let end = text_of(doc, last).map_or(0, str::len);
            doc.set_text_selection(first, 0, last, end);
            true
        }
    }
}

/// The selected text, one line per block (Blitz's own
/// `get_selected_text` joins blocks with spaces), or `None` when nothing is
/// selected.
pub(crate) fn selected_text(doc: &BaseDocument) -> Option<String> {
    let lines: Vec<&str> = doc
        .get_text_selection_ranges()
        .into_iter()
        .filter_map(|(node, start, end)| text_of(doc, node)?.get(start..end))
        .collect();
    let text = lines.join("\n");
    (!text.trim().is_empty()).then_some(text)
}

/// The laid-out text of the inline root `node`.
fn text_of(doc: &BaseDocument, node: NodeId) -> Option<&str> {
    let layout = doc
        .get_node(node)?
        .element_data()?
        .inline_layout_data
        .as_ref()?;
    Some(&layout.text)
}

/// The first and last inline roots holding text, in layout order (which
/// includes the anonymous blocks Blitz wraps loose text in).
fn text_bounds(doc: &BaseDocument) -> Option<(NodeId, NodeId)> {
    let mut stack = vec![doc.try_root_element()?.id];
    let (mut first, mut last) = (None, None);
    while let Some(id) = stack.pop() {
        let node = doc.get_node(id)?;
        if node.flags.is_inline_root() {
            if text_of(doc, id).is_some_and(|t| !t.trim().is_empty()) {
                first.get_or_insert(id);
                last = Some(id);
            }
            continue;
        }
        if let Some(children) = node.layout_children.borrow().as_ref() {
            stack.extend(children.iter().rev());
        }
    }
    first.zip(last)
}

/// The byte range of the word around byte `offset` of `text`: a run of
/// letters and digits, or failing that the single character there.
fn word_at(text: &str, offset: usize) -> (usize, usize) {
    let offset = (0..=offset.min(text.len()))
        .rev()
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(0);
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '\'' || c == '’';
    let start = text[..offset]
        .char_indices()
        .rev()
        .take_while(|&(_, c)| is_word(c))
        .last()
        .map_or(offset, |(i, _)| i);
    let end = text[offset..]
        .char_indices()
        .find(|&(_, c)| !is_word(c))
        .map_or(text.len(), |(i, _)| offset + i);
    if start == end {
        let next = text[offset..].chars().next().map_or(0, char::len_utf8);
        return (offset, offset + next);
    }
    (start, end)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use blitz_traits::shell::DummyShellProvider;

    use super::{Select, apply, selected_text, word_at};
    use crate::net::Images;
    use crate::{fonts, raster};

    const PAGE: &str = "<!doctype html><body style='margin:0;font:20px Arial'>\
        <p style='margin:0'>First paragraph here</p>\
        <p style='margin:0'>Second words</p></body>";

    fn page() -> blitz_dom::BaseDocument {
        let mut doc = raster::document(
            PAGE,
            (400, 200),
            1.0,
            fonts::context(),
            Images::new().provider(0),
            Arc::new(DummyShellProvider),
        );
        doc.resolve(0.0);
        doc
    }

    fn press(x: f32, y: f32, clicks: u8) -> Select {
        Select::Press {
            x,
            y,
            clicks,
            extend: false,
        }
    }

    #[test]
    fn dragging_selects_across_paragraphs() {
        let mut doc = page();
        assert!(apply(&mut doc, press(1.0, 10.0, 1)));
        assert_eq!(selected_text(&doc), None);
        assert!(apply(&mut doc, Select::DragTo { x: 60.0, y: 32.0 }));
        let text = selected_text(&doc).unwrap();
        assert_eq!(text, "First paragraph here\nSecon");
    }

    #[test]
    fn clicks_select_a_word_then_a_paragraph_and_ctrl_a_everything() {
        let mut doc = page();
        apply(&mut doc, press(60.0, 10.0, 2));
        assert_eq!(selected_text(&doc).as_deref(), Some("paragraph"));
        apply(&mut doc, press(60.0, 10.0, 3));
        assert_eq!(selected_text(&doc).as_deref(), Some("First paragraph here"));
        apply(&mut doc, Select::All);
        let all = selected_text(&doc).unwrap();
        assert!(
            all.starts_with("First") && all.ends_with("here\nSecond words"),
            "{all:?}"
        );
    }

    #[test]
    fn pressing_outside_text_clears_the_selection() {
        let mut doc = page();
        apply(&mut doc, Select::All);
        assert!(apply(&mut doc, press(300.0, 150.0, 1)));
        assert_eq!(selected_text(&doc), None);
    }

    #[test]
    fn a_word_is_its_letters_and_digits() {
        let text = "Taux 4,8/5 aujourd’hui.";
        assert_eq!(&text[word_from(text, 2)], "Taux");
        assert_eq!(&text[word_from(text, 5)], "4");
        let at = text.find("jour").unwrap();
        assert_eq!(&text[word_from(text, at)], "aujourd’hui");
    }

    #[test]
    fn between_words_the_character_there_is_selected() {
        assert_eq!(word_at("a  b", 2), (2, 3));
        assert_eq!(word_at("ab", 2), (0, 2));
        assert_eq!(word_at("", 0), (0, 0));
    }

    fn word_from(text: &str, offset: usize) -> std::ops::Range<usize> {
        let (start, end) = word_at(text, offset);
        start..end
    }
}
