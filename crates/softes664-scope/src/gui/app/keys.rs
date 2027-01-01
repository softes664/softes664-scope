// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The viewer's global keys: taken out of the input before egui sees them (so egui moves no
//! focus on Tab or the arrows) and applied to the markers and the search at the start of the
//! next pass.

use egui::{Event, Key, Modifiers, RawInput};

use super::App;
use crate::gui::markers::{self, Which};
use crate::gui::timeline as tl;

/// A global key the viewer acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GlobalKey {
    /// `1` / `2`: put the marker at the pointer.
    Place(Which),
    /// `←` / `→`: move the active marker to the previous / next frame edge of its row.
    Step { forward: bool },
    /// `Tab`: the other marker becomes active.
    SwitchActive,
    /// `Esc`: close the search bar when it is open, else clear the markers.
    Escape,
    /// ⌘F (Ctrl+F): open the search bar with the keyboard in its field.
    Find,
    /// ⌘G / ⇧⌘G (Ctrl+G / Shift+Ctrl+G): the next / previous match of the last search.
    FindNext { back: bool },
    /// `↓` or `N` / `↑` or `⇧N`: the next / previous line of the faults that the analyzer found.
    NextFault { back: bool },
}

/// The global key of a key event, or `None` for a key left to egui. With egui's `command`
/// modifier (⌘ on macOS, Ctrl elsewhere) only F and G are taken; other keys with ⌘, Ctrl or
/// Alt stay with egui, and so do shifted ones except Tab and N.
fn global_key(key: Key, m: Modifiers) -> Option<GlobalKey> {
    if m.command && !m.alt {
        return match key {
            Key::F if !m.shift => Some(GlobalKey::Find),
            Key::G => Some(GlobalKey::FindNext { back: m.shift }),
            _ => None,
        };
    }
    if m.alt || m.ctrl || m.command || m.mac_cmd {
        return None;
    }
    let k = match key {
        Key::Tab => GlobalKey::SwitchActive,
        Key::N => GlobalKey::NextFault { back: m.shift },
        _ if m.shift => return None,
        Key::Num1 => GlobalKey::Place(Which::M1),
        Key::Num2 => GlobalKey::Place(Which::M2),
        Key::ArrowLeft => GlobalKey::Step { forward: false },
        Key::ArrowRight => GlobalKey::Step { forward: true },
        Key::ArrowDown => GlobalKey::NextFault { back: false },
        Key::ArrowUp => GlobalKey::NextFault { back: true },
        Key::Escape => GlobalKey::Escape,
        _ => return None,
    };
    Some(k)
}

/// Moves the global key events of `raw` into `pending`: presses (repeats included) are queued,
/// releases dropped; every other event stays in `raw`.
pub(super) fn take_keys(raw: &mut RawInput, pending: &mut Vec<GlobalKey>) {
    raw.events.retain(|e| {
        let Event::Key {
            key,
            pressed,
            modifiers,
            ..
        } = e
        else {
            return true;
        };
        let Some(k) = global_key(*key, *modifiers) else {
            return true;
        };
        if *pressed {
            pending.push(k);
        }
        false
    });
}

/// Drops the repeats of a held Esc from `raw`, so that one press closes one thing. `held` is kept
/// between the passes: the system's events do not tell a repeat from a press here.
pub(super) fn drop_held_escape(raw: &mut RawInput, held: &mut bool) {
    raw.events.retain(|e| match e {
        Event::Key {
            key: Key::Escape,
            pressed,
            ..
        } => {
            let repeat = *pressed && *held;
            *held = *pressed;
            !repeat
        }
        // the release goes to another window
        Event::WindowFocused(false) => {
            *held = false;
            true
        }
        _ => true,
    });
}

impl App {
    /// Applies the search keys [`take_keys`] queued for this pass; the marker keys wait for
    /// [`Self::apply_marker_keys`]. Call it before the widgets are drawn.
    pub(super) fn apply_search_keys(&mut self) {
        let mut rest = Vec::new();
        for k in std::mem::take(&mut self.pending_keys) {
            match k {
                GlobalKey::Escape if self.search.open => self.search.open = false,
                GlobalKey::Find => self.open_search(),
                GlobalKey::FindNext { back } => self.search_step(back),
                k => rest.push(k),
            }
        }
        self.pending_keys = rest;
    }

    /// Applies the marker keys left by [`Self::apply_search_keys`]; drops them when a text
    /// field has the keyboard now. Call it after the widgets are drawn, so that a field that
    /// took the keyboard in this pass counts.
    pub(super) fn apply_marker_keys(&mut self, ctx: &egui::Context) {
        let keys = std::mem::take(&mut self.pending_keys);
        if keys.is_empty() || ctx.text_edit_focused() {
            return;
        }
        for k in keys {
            match k {
                GlobalKey::Place(which) => self.place_at_pointer(ctx, which),
                GlobalKey::Step { forward } => self.step_active(forward),
                GlobalKey::SwitchActive => {
                    if !self.markers.is_empty() {
                        self.markers.toggle_active();
                    }
                }
                GlobalKey::Escape => self.markers.clear(),
                GlobalKey::NextFault { back } => self.fault_step(back),
                GlobalKey::Find | GlobalKey::FindNext { .. } => {}
            }
        }
        // the timeline of this pass shows the markers as they were
        ctx.request_repaint();
    }

    /// Puts `which` where [`markers::place`] puts it for the pointer, in the row under it;
    /// nothing when the pointer is not over the rows of the timeline drawn last.
    fn place_at_pointer(&mut self, ctx: &egui::Context, which: Which) {
        let (Some(doc), Some(g)) = (&self.doc, self.tl_geom) else {
            return;
        };
        let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else {
            return;
        };
        if !g.tl_rect.contains(p) {
            return;
        }
        let rows = self.row_layout();
        let rows_top = g.rows_rect.top() - self.scroll_y;
        let Some(row) = tl::row_at(&rows, p.y - rows_top) else {
            return;
        };
        let pointer_ns = self.view.t_of(p.x - g.tl_left, g.width);
        let placed = markers::place(
            &doc.run,
            &doc.index,
            Some(row),
            &self.open,
            self.view,
            g.width,
            pointer_ns,
        );
        self.markers.set_placed(which, placed, Some(row));
    }

    /// Moves the active marker to the previous or next frame edge of its own row
    /// ([`markers::Markers::step_active`]; a marker with no row takes the selected frame's VL
    /// row), then pans the view so that it stays in view; nothing when it is not set or has no
    /// edge that way.
    fn step_active(&mut self, forward: bool) {
        let Some(doc) = &self.doc else { return };
        let selected = self
            .selected
            .and_then(|(c, f)| markers::vl_row_of(&doc.index, c, f));
        if let Some(e) = self
            .markers
            .step_active(&doc.run, &doc.index, selected, forward)
        {
            self.pan_to_time(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key, pressed: bool, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn global_keys_are_plain_or_shift_tab() {
        let none = Modifiers::NONE;
        assert_eq!(
            global_key(Key::Num1, none),
            Some(GlobalKey::Place(Which::M1))
        );
        assert_eq!(
            global_key(Key::Num2, none),
            Some(GlobalKey::Place(Which::M2))
        );
        assert_eq!(
            global_key(Key::ArrowLeft, none),
            Some(GlobalKey::Step { forward: false })
        );
        assert_eq!(
            global_key(Key::ArrowRight, none),
            Some(GlobalKey::Step { forward: true })
        );
        assert_eq!(global_key(Key::Tab, none), Some(GlobalKey::SwitchActive));
        assert_eq!(
            global_key(Key::Tab, Modifiers::SHIFT),
            Some(GlobalKey::SwitchActive)
        );
        assert_eq!(global_key(Key::Escape, none), Some(GlobalKey::Escape));
        assert_eq!(global_key(Key::Num1, Modifiers::SHIFT), None);
        assert_eq!(global_key(Key::Num1, Modifiers::COMMAND), None);
        assert_eq!(global_key(Key::ArrowLeft, Modifiers::ALT), None);
        assert_eq!(global_key(Key::A, none), None);
    }

    #[test]
    fn command_f_and_g_are_the_search_keys() {
        let cmd = Modifiers::COMMAND;
        let shift_cmd = Modifiers::COMMAND | Modifiers::SHIFT;
        assert_eq!(global_key(Key::F, cmd), Some(GlobalKey::Find));
        assert_eq!(
            global_key(Key::G, cmd),
            Some(GlobalKey::FindNext { back: false })
        );
        assert_eq!(
            global_key(Key::G, shift_cmd),
            Some(GlobalKey::FindNext { back: true })
        );
        assert_eq!(global_key(Key::F, shift_cmd), None);
        assert_eq!(global_key(Key::A, cmd), None);
        assert_eq!(global_key(Key::F, cmd | Modifiers::ALT), None);
        assert_eq!(global_key(Key::F, Modifiers::NONE), None);
    }

    #[test]
    fn take_keys_queues_presses_and_leaves_other_events() {
        let none = Modifiers::NONE;
        let mut raw = RawInput {
            events: vec![
                key(Key::Num1, true, none),
                Event::Text("1".to_owned()),
                key(Key::Num1, false, none),
                key(Key::A, true, none),
                key(Key::Tab, true, Modifiers::SHIFT),
                key(Key::F, true, Modifiers::COMMAND),
                key(Key::C, true, Modifiers::COMMAND),
            ],
            ..Default::default()
        };
        let mut pending = Vec::new();
        take_keys(&mut raw, &mut pending);
        assert_eq!(
            pending,
            vec![
                GlobalKey::Place(Which::M1),
                GlobalKey::SwitchActive,
                GlobalKey::Find
            ]
        );
        assert_eq!(
            raw.events,
            vec![
                Event::Text("1".to_owned()),
                key(Key::A, true, none),
                key(Key::C, true, Modifiers::COMMAND),
            ]
        );
    }
}
