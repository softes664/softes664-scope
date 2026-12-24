// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The cards that were not put back, written by the agent and read by the client.

use super::*;

fn left(port: &str, fault: CardFault, error: &str) -> CardLeft {
    CardLeft {
        port: port.into(),
        fault,
        error: error.into(),
    }
}

/// The text is told on the wire, so it stays as it is.
#[test]
fn cards_left_have_their_words() {
    let cards = [
        left("eth1", CardFault::Restore, "no (os error 5)"),
        left("eth1", CardFault::SwitchOff, "gone"),
        left("eth2", CardFault::Read, "a: b"),
    ];
    assert_eq!(
        cards_left(&cards),
        "port eth1: its former setting is not back: no (os error 5); \
         port eth1: not switched off again: gone; \
         port eth2: reading the setting of its card: a: b"
    );
}

#[test]
fn cards_left_are_read_as_written() {
    let every = CardFault::ALL.map(|fault| left("eth1", fault, "Input/output error (os error 5)"));
    for card in &every {
        let one = std::slice::from_ref(card);
        assert_eq!(read_cards_left(&cards_left(one)).as_deref(), Some(one));
    }
    assert_eq!(read_cards_left(&cards_left(&every)), Some(every.to_vec()));
}

/// Nothing is read from a message when a part of it would be lost.
#[test]
fn another_message_is_not_read() {
    let good = cards_left(&[left("eth1", CardFault::Restore, "no")]);
    for message in [
        "",
        "no space left on device",
        "port eth1",
        "port eth1: no",
        "port eth1: its former setting is not back",
        "port eth1: its former setting is not back: ",
        "port : its former setting is not back: no",
        "port eth1 of es-1: its former setting is not back: no",
        "eth1: its former setting is not back: no",
        &format!("{good}; "),
        &format!("{good}; the table was lost"),
        &format!("{good}; port eth2: its fan stands still: no"),
        &format!("capture.scope.pcapng: {good}"),
    ] {
        assert_eq!(read_cards_left(message), None, "{message:?}");
    }
}
