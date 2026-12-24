// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The End System of a capture, and a port without a link.

use super::*;

#[test]
fn ports_of_two_end_systems_are_refused() {
    let env = Env::new("cap0=idle;pa=idle");
    let server = env.serve();
    let mut c = server.connect();
    for (ports, names) in [
        (["cap0", "pa"], "es-1 and es-2"),
        (["pb", "cap0"], "es-2 and es-1"),
    ] {
        let msg = error_msg(c.cmd(&start_line(&ports)), "start");
        assert_eq!(msg, format!("the ports belong to two End Systems: {names}"));
    }
    assert!(env.files().is_empty(), "{:?}", env.files());
}

#[test]
fn a_port_without_link_starts_and_the_file_names_the_end_system() {
    let env = Env::new("pa=idle;pb=idle");
    let server = env.serve();
    let mut c = server.connect();
    env.set_sys("pa", "operstate", "down");
    let file = started_file(c.cmd(&start_line(&["pa", "pb"])));
    assert!(file.ends_with("Z-es-2.scope.pcapng"), "{file}");
    assert!(matches!(c.cmd(&stop_line(&file)), Event::Stopped(_)));
    let meta = env.capture(&file).meta.unwrap();
    assert_eq!(meta.board.as_deref(), Some("es-2"));
}
