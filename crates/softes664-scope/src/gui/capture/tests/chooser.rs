// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! "From this computer…": the file chooser's answer comes later, and counts only while the place
//! it was asked for is still there.

use super::*;
use crate::gui::capture::form::Action;
use crate::gui::chooser::tests::{StandIn, show};
use crate::gui::chooser::{Chooser, What};

/// The open dialog, ready to start with a table of the capture machine, with its chooser.
struct Desk {
    ctx: egui::Context,
    d: Dialog,
    chooser: Chooser,
    screen: StandIn,
}

impl Desk {
    fn new() -> Self {
        let screen = StandIn::default();
        let mut d = Dialog::new();
        d.show_window();
        d.m = ready();
        Self {
            ctx: egui::Context::default(),
            d,
            chooser: screen.chooser(),
            screen,
        }
    }

    fn act(&mut self, action: Action) {
        self.d.act(&self.ctx, &mut self.chooser, action);
    }

    /// A pass of the dialog, and of the viewer after it.
    fn pass(&mut self) {
        let (d, chooser) = (&mut self.d, &mut self.chooser);
        let mut out = self.ctx.run_ui(egui::RawInput::default(), |ui| {
            let ctx = ui.ctx().clone();
            d.ui(&ctx, chooser);
        });
        out.textures_delta.clear();
        if let Some((what, file)) = self.chooser.answer() {
            assert_eq!(what, What::Table);
            self.d.table_chosen(file.as_deref());
        }
        show(&mut self.chooser, &self.ctx);
    }

    /// "From this computer…" pressed: the chooser is open.
    fn ask(&mut self) {
        self.act(Action::TableHere);
        self.pass();
        assert_eq!(self.screen.shown(), [What::Table]);
    }

    /// The user chooses the `tx_100` table; the table the dialog has then.
    fn choose(&mut self) -> Option<ChosenTable> {
        self.screen.choose(Some(&data("tx_100.table.bin")));
        self.pass();
        self.d.m.table.clone()
    }
}

#[test]
fn the_chosen_table_is_taken() {
    let mut desk = Desk::new();
    desk.ask();
    // what leaves the place as it is does not matter: a channel, a click on the same End System
    desk.act(Action::Toggle(Network::B));
    desk.act(Action::EndSystem("es-1".into()));
    let table = desk.choose().unwrap();
    assert_eq!(table.name, "tx_100.table.bin");
    assert_eq!(table.origin, Origin::Here);
    assert!(table.good().is_some());
}

#[test]
fn without_a_choice_the_table_stays() {
    let ends: [fn(&StandIn); 2] = [|s| s.choose(None), StandIn::fail];
    for end in ends {
        let mut desk = Desk::new();
        let before = desk.d.m.table.clone();
        desk.ask();
        end(&desk.screen);
        desk.pass();
        assert_eq!(desk.d.m.table, before);
        desk.ask();
    }
}

/// Something that happens to the dialog.
type Event = fn(&mut Desk);

/// What can happen while the chooser is open, so that the table is no longer asked for.
#[test]
fn an_answer_whose_place_is_gone_is_dropped() {
    let gone: [(&str, Event); 8] = [
        ("closed", |k| k.d.open = false),
        ("closed and opened again", |k| {
            k.d.open = false;
            k.pass();
            k.d.show_window();
        }),
        ("disconnected", |k| k.act(Action::Disconnect)),
        ("disconnected and connected again", |k| {
            k.act(Action::Disconnect);
            k.d.m.connect().unwrap();
            answer(&mut k.d.m, nothing());
        }),
        ("connection lost", |k| k.d.m.worker_gone()),
        ("another End System", |k| {
            k.act(Action::EndSystem("es-2".into()));
        }),
        ("started", |k| k.act(Action::Start)),
        ("started and refused", |k| {
            k.act(Action::Start);
            k.d.m.on(Report::Refused(error("no")));
        }),
    ];
    let mut kept = Vec::new();
    for (how, happens) in gone {
        let mut desk = Desk::new();
        desk.ask();
        happens(&mut desk);
        desk.pass();
        let before = desk.d.m.table.clone();
        if desk.choose() != before {
            kept.push(how);
        }
        // the next chooser's answer counts again
        desk.d.m = ready();
        desk.d.show_window();
        desk.ask();
        assert_eq!(desk.choose().unwrap().origin, Origin::Here, "{how}");
    }
    assert!(kept.is_empty(), "taken although {kept:?}");
}
