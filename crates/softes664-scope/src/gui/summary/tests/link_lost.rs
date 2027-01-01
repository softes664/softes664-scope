// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What a recording tells of its port: the losses of its link, and the drops of one port when those of
//! the other are not known.

use super::*;

#[test]
fn the_link_item_is_there_when_a_recording_says_it() {
    let link = |a, b| {
        let mut run = captured([Some(0); 2]);
        let ifaces = &mut run.stats.as_mut().expect("counts").ifaces;
        for (iface, count) in ifaces.iter_mut().zip([a, b]) {
            (iface.link_losses, iface.damaged) = count;
        }
        value(&run, "Link lost")
    };
    let (none, some) = ((Some(0), Some(0)), (Some(2), Some(3)));
    assert_eq!(
        link(none, some).as_deref(),
        Some("A 0 · B 2 (3 damaged frames)")
    );
    assert_eq!(link(none, none).as_deref(), Some("A 0 · B 0"));
    // a file of 0.2.0, and one without any count
    assert_eq!(link((None, None), (None, None)), None);
    assert_eq!(value(&tx100(), "Link lost"), None);
}

#[test]
fn the_known_drops_of_one_port_are_shown() {
    let drops = value(&captured([Some(4), None]), "Drops");
    assert_eq!(drops.as_deref(), Some("A 4 · B unknown"));
}
