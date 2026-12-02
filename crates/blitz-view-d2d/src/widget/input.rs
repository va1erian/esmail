//! The widget's mouse and keyboard: scrolling, selecting, copying and
//! following links. Selection runs on the engine, which repaints the tiles.

use std::time::{Duration, Instant};

use win32ui::{CursorShape, Input, Key, Modifiers, MouseButton, WidgetCx};

use super::BlitzWidget;
use crate::engine::Command;
use crate::selection::Select;
use crate::view::BlitzHtmlViewEvent;

/// How many device-independent pixels one wheel notch scrolls.
const WHEEL_LINE_DIP: f32 = 60.0;
/// How many device-independent pixels one arrow-key press scrolls.
const KEY_LINE_DIP: f32 = 40.0;
/// How far the pointer may move while pressed and still make a click.
const DRAG_SLOP_DIP: f32 = 3.0;
/// The longest gap between the clicks of a double or triple click.
const MULTI_CLICK: Duration = Duration::from_millis(500);

/// A press of the left button, in client device-independent pixels.
#[derive(Clone, Copy)]
pub(super) struct Press {
    x: f32,
    y: f32,
    at: Instant,
    /// One, two or three for a single, double or triple click.
    clicks: u8,
    /// Whether the pointer has moved past [`DRAG_SLOP_DIP`]: a drag selects
    /// and is not a click.
    dragged: bool,
    /// Whether the button is still down.
    held: bool,
}

impl BlitzWidget {
    pub(super) fn handle_input(&self, input: Input, cx: &mut WidgetCx<BlitzHtmlViewEvent>) {
        match input {
            Input::MouseWheel {
                delta,
                horizontal: false,
                ..
            } => {
                self.scroll_by(-delta as f32 / 120.0 * WHEEL_LINE_DIP);
                cx.invalidate();
            }
            Input::MouseDown {
                x,
                y,
                button: MouseButton::Left,
                modifiers,
            } => {
                cx.focus();
                cx.capture();
                self.press_at(x, y, modifiers, false);
            }
            Input::MouseDoubleClick {
                x,
                y,
                button: MouseButton::Left,
                modifiers,
            } => {
                cx.focus();
                cx.capture();
                self.press_at(x, y, modifiers, true);
            }
            Input::MouseMove { x, y, .. } => self.pointer_moved(x, y, cx),
            Input::MouseUp {
                x,
                y,
                button: MouseButton::Left,
                ..
            } => {
                // Before releasing capture, which reports CaptureChanged and
                // so clears `held`: an up without our own press is no click.
                let Some(mut press) = self.press.get().filter(|p| p.held) else {
                    return;
                };
                cx.release_capture();
                press.held = false;
                self.press.set(Some(press));
                if !press.dragged
                    && press.clicks == 1
                    && let Some(href) = self.href_at(x, y)
                {
                    cx.emit(BlitzHtmlViewEvent::LinkClicked(href));
                }
            }
            Input::CaptureChanged => {
                if let Some(mut press) = self.press.get() {
                    press.held = false;
                    self.press.set(Some(press));
                }
            }
            Input::MouseLeave => {
                if !self.press.get().is_some_and(|p| p.held) {
                    cx.cursor(CursorShape::Arrow);
                }
            }
            Input::KeyDown { key, modifiers, .. } => {
                if modifiers.ctrl && key == Key::C {
                    self.copy();
                } else if modifiers.ctrl && key == Key::A {
                    let _ = self.tx.send(Command::Select(Select::All));
                } else if self.scroll_key(key) {
                    cx.invalidate();
                }
            }
            _ => {}
        }
    }

    /// Starts a selection, counting the clicks of a double or triple click.
    /// Windows reports the second click as a double click by its own timing,
    /// which wins over ours; the third comes as a plain press.
    fn press_at(&self, x: i32, y: i32, modifiers: Modifiers, double: bool) {
        let (x, y) = self.client_point(x, y);
        let now = Instant::now();
        let clicks = match self.press.get() {
            Some(last)
                if now.duration_since(last.at) < MULTI_CLICK
                    && (last.x - x).abs() <= DRAG_SLOP_DIP
                    && (last.y - y).abs() <= DRAG_SLOP_DIP =>
            {
                last.clicks % 3 + 1
            }
            _ => 1,
        };
        let clicks = if double { clicks.max(2) } else { clicks };
        self.press.set(Some(Press {
            x,
            y,
            at: now,
            clicks,
            dragged: false,
            held: true,
        }));
        let (x, y) = self.page_point(x, y);
        let extend = modifiers.shift && clicks == 1;
        let _ = self.tx.send(Command::Select(Select::Press {
            x,
            y,
            clicks,
            extend,
        }));
    }

    fn pointer_moved(&self, x: i32, y: i32, cx: &mut WidgetCx<BlitzHtmlViewEvent>) {
        let (x, y) = self.client_point(x, y);
        let Some(mut press) = self.press.get().filter(|p| p.held) else {
            let (px, py) = self.page_point(x, y);
            let over_link = self
                .layout
                .borrow()
                .as_ref()
                .and_then(|l| l.links.href_at(px, py))
                .is_some();
            cx.cursor(if over_link {
                CursorShape::Hand
            } else {
                CursorShape::Arrow
            });
            return;
        };
        if !press.dragged
            && ((press.x - x).abs() > DRAG_SLOP_DIP || (press.y - y).abs() > DRAG_SLOP_DIP)
        {
            press.dragged = true;
            self.press.set(Some(press));
        }
        if !press.dragged {
            return;
        }
        // Dragging past the top or bottom edge scrolls on.
        let viewport = self.viewport_height.get();
        if y < 0.0 {
            self.scroll_by(y);
        } else if y > viewport {
            self.scroll_by(y - viewport);
        }
        let (x, y) = self.page_point(x, y.clamp(0.0, viewport));
        let _ = self.tx.send(Command::Select(Select::DragTo { x, y }));
        cx.cursor(CursorShape::IBeam);
        cx.invalidate();
    }

    fn copy(&self) {
        self.receive();
        let layout = self.layout.borrow();
        if let Some(text) = layout.as_ref().and_then(|l| l.selection.as_deref()) {
            let _ = win32ui::clipboard::set_text(self.clipboard_owner, text);
        }
    }

    /// A client point in device pixels, in device-independent pixels.
    fn client_point(&self, x: i32, y: i32) -> (f32, f32) {
        let scale = self.scale.get();
        (x as f32 / scale, y as f32 / scale)
    }

    /// The page point (CSS pixels) under a client point in DIPs.
    fn page_point(&self, x: f32, y: f32) -> (f32, f32) {
        (x, y + self.scroll.get())
    }

    fn href_at(&self, x: i32, y: i32) -> Option<String> {
        let (x, y) = self.client_point(x, y);
        let (x, y) = self.page_point(x, y);
        let layout = self.layout.borrow();
        layout.as_ref()?.links.href_at(x, y).map(str::to_string)
    }

    fn scroll_key(&self, key: Key) -> bool {
        let page = self.viewport_height.get();
        let delta = if key == Key::DOWN {
            KEY_LINE_DIP
        } else if key == Key::UP {
            -KEY_LINE_DIP
        } else if key == Key::PAGE_DOWN || key == Key::SPACE {
            page
        } else if key == Key::PAGE_UP {
            -page
        } else if key == Key::HOME {
            -self.scroll.get()
        } else if key == Key::END {
            self.max_scroll() - self.scroll.get()
        } else {
            return false;
        };
        self.scroll_by(delta);
        true
    }
}
