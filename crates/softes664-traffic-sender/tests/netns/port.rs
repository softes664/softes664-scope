// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The calls that read and change a port, as far as an interface without a card has them. They need
//! the `/sys` of the namespace.

use std::path::PathBuf;

use softes664_traffic_sender::host::Host as _;
use softes664_traffic_sender::kernel::{self, Part, Statistic};
use softes664_traffic_sender::sys::Linux;

use crate::calls::ethtool;
use crate::{OWN, PEER, Pair};

const GROUP: &str = "port";

#[test]
#[ignore = "run by tools/test-traffic-netns.sh"]
fn a_port_is_switched_off_and_on() {
    let (_pair, mut host) = Pair::new(GROUP);
    for on in [true, false, true] {
        host.set_on(OWN, on).unwrap();
        assert_eq!(host.is_on(OWN), Ok(on));
        assert_eq!(host.has_link(OWN), Ok(on));
    }
}

#[test]
#[ignore = "run by tools/test-traffic-netns.sh"]
fn the_queues_are_set_as_they_were_read() {
    let (_pair, mut host) = Pair::new(GROUP);
    assert_eq!(host.most_transmit_queues(OWN), Ok(2));
    let two = host.ethtool(OWN, Part::Channels).unwrap();
    // Behind the command: the most of rx, tx, other and combined, then what there is.
    let mut one = two.clone();
    one[6] = 1;
    for words in [&one, &two] {
        host.set_ethtool(OWN, Part::Channels, words).unwrap();
        assert_eq!(&host.ethtool(OWN, Part::Channels).unwrap(), words);
    }
}

/// The link settings are there with the masks of this kernel; veth has no EEE and no clock.
#[test]
#[ignore = "run by tools/test-traffic-netns.sh"]
fn what_a_port_does_not_have_is_an_error() {
    let (_pair, mut host) = Pair::new(GROUP);
    let link = host.link_settings(OWN).unwrap();
    assert!(link.fixed && link.full_duplex && link.speed_mbps.is_some());
    let words = host.ethtool(OWN, Part::Link).unwrap();
    assert!(host.set_ethtool(OWN, Part::Link, &words).is_err());
    assert!(host.ethtool(OWN, Part::Eee).is_err());
    assert!(host.clock_rate(OWN).is_err());
    assert!(host.set_clock_rate(OWN, 0).is_err());
}

/// The statistics of a real driver, as the count of a card is read. This one has the index of the other end among
/// them, and no count of the frames that were sent.
#[test]
#[ignore = "run by tools/test-traffic-netns.sh"]
fn a_statistic_is_read_by_its_name() {
    let (_pair, mut host) = Pair::new(GROUP);
    let mut words = kernel::statistics_count_request();
    ethtool(OWN, &mut words);
    let count = kernel::statistics_count(&words).unwrap();
    let mut words = kernel::statistics_names_request(count);
    ethtool(OWN, &mut words);
    let peer = Statistic::find("peer_ifindex", &words, count).unwrap();
    let mut words = peer.request();
    ethtool(OWN, &mut words);
    let index = host.index(PEER).unwrap().unwrap();
    assert_eq!(peer.value(&words), Ok(index.into()));

    // Asked for one fewer than there are, it gives none or all, by its version, and no error.
    let mut words = peer.request();
    words[1] = count - 1;
    ethtool(OWN, &mut words);
    assert!([0, count].contains(&words[1]), "{}", words[1]);

    let why = Linux::new(PathBuf::new()).frames_sent(OWN).unwrap_err().why;
    assert!(why.contains("tx_packets 0 times"), "{why}");
}
