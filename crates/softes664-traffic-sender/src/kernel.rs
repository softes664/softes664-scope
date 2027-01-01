// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the kernel and tc(8) say, read from their text and bytes, and what they are told: the packet
//! sockets, the qdiscs of a port, the ethtool structures (`linux/ethtool.h`) and the statistics of a driver.
//!
//! An answer of another form is an error that says what it was.

use serde::{Deserialize, Serialize};

use crate::host::{ClockReading, LinkSettings, PacketSocket, Qdisc};

mod statistics;

pub use statistics::{
    Statistic, statistics_count, statistics_count_request, statistics_names_request,
};

/// The most words of a mask in the link settings: the kernel tells their number in a signed byte.
const MOST_MASK_WORDS: usize = 127;
/// The words of the link settings before their three masks.
const LINK_WORDS: usize = 12;
/// The room for a request to ethtool and its answer, in words: the largest is that of the link
/// settings.
pub const ETHTOOL_WORDS: usize = LINK_WORDS + 3 * MOST_MASK_WORDS;

/// A request to ethtool, over which the kernel writes its answer.
pub type EthtoolWords = [u32; ETHTOOL_WORDS];

/// The places of the transmit ring of a sending, in which its frames wait for their times: the most that igb
/// has (`IGB_MAX_TXD`). A frame with a launch time takes two.
const RING: u32 = 4096;

/// The settings of a port that ethtool has, a structure each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    /// How many queues it has (`struct ethtool_channels`).
    Channels,
    /// How many frames wait in the card (`struct ethtool_ringparam`). One that is switched off takes it
    /// without a restart (`igb_set_ringparam`).
    Ring,
    /// Its speed (`struct ethtool_link_settings`).
    Link,
    /// Whether pause frames count (`struct ethtool_pauseparam`).
    Pause,
    /// Energy-Efficient Ethernet (`struct ethtool_eee`).
    Eee,
}

impl Part {
    /// All of them, in the order in which they are set.
    pub const ALL: [Part; 5] = [
        Part::Channels,
        Part::Ring,
        Part::Link,
        Part::Pause,
        Part::Eee,
    ];

    /// The command that reads it: `ETHTOOL_GCHANNELS`, `ETHTOOL_GRINGPARAM`, `ETHTOOL_GLINKSETTINGS`,
    /// `ETHTOOL_GPAUSEPARAM`, `ETHTOOL_GEEE`.
    fn get(self) -> u32 {
        match self {
            Part::Channels => 0x3C,
            Part::Ring => 0x10,
            Part::Link => 0x4C,
            Part::Pause => 0x12,
            Part::Eee => 0x44,
        }
    }

    /// The command that sets it. Each follows on that which reads.
    fn set(self) -> u32 {
        self.get() + 1
    }

    /// Its name for people.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Part::Channels => "number of queues",
            Part::Ring => "transmit ring",
            Part::Link => "speed",
            Part::Pause => "pause frames",
            Part::Eee => "EEE",
        }
    }
}

/// The command that restarts a card (`linux/ethtool.h`).
const ETHTOOL_NWAY_RST: u32 = 0x9;
/// `AUTONEG_DISABLE`.
const AUTONEG_DISABLE: u8 = 0;
/// `DUPLEX_FULL`.
const DUPLEX_FULL: u8 = 1;
/// `SPEED_UNKNOWN`, also as drivers with 16 bits for the speed give it.
const SPEEDS_UNKNOWN: [u32; 2] = [u32::MAX, 0xFFFF];

/// The sockets of `text`, the file `/proc/net/packet`.
///
/// # Errors
/// The line that is not of its form.
pub fn packet_sockets(text: &str) -> Result<Vec<PacketSocket>, String> {
    // `sk RefCnt Type Proto Iface R Rmem User Inode`, under a line of these names (`packet_seq_show`).
    let line = |line: &str| {
        let mut fields = line.split_ascii_whitespace().skip(3);
        let protocol = u16::from_str_radix(fields.next()?, 16).ok()?;
        let interface = fields.next()?.parse().ok()?;
        Some(PacketSocket {
            protocol,
            interface,
        })
    };
    text.lines()
        .skip(1)
        .map(|text| line(text).ok_or_else(|| format!("a line is no packet socket: {text:?}")))
        .collect()
}

/// The qdiscs of `text`, what `tc qdisc show dev PORT` prints: a line for each, and for some, as mqprio,
/// more lines that begin with a blank.
///
/// # Errors
/// The line that is not of its form.
pub fn qdiscs(text: &str) -> Result<Vec<Qdisc>, String> {
    let line = |line: &str| {
        let mut words = line.split_ascii_whitespace();
        if words.next()? != "qdisc" {
            return None;
        }
        let kind = words.next()?.to_owned();
        let handle = words.next().filter(|handle| handle.ends_with(':'))?;
        Some(Qdisc {
            kind,
            handle: handle.to_owned(),
        })
    };
    text.lines()
        .enumerate()
        .filter(|(at, text)| *at == 0 || !text.starts_with([' ', '\t']))
        .map(|(_, text)| line(text).ok_or_else(|| format!("a line is no qdisc: {text:?}")))
        .collect()
}

/// The request that reads `part` of a port. That of the link settings has no masks: the kernel
/// answers it with the number of words it wants for one ([`link_request`]).
#[must_use]
pub fn read_request(part: Part) -> EthtoolWords {
    let mut words = [0; ETHTOOL_WORDS];
    words[0] = part.get();
    words
}

/// The request that restarts the card of a port. For this igb begins anew as after a change of a setting,
/// not only with the auto-negotiation that the command is named for (`igb_nway_reset`).
#[must_use]
pub fn restart_request() -> EthtoolWords {
    let mut words = [0; ETHTOOL_WORDS];
    words[0] = ETHTOOL_NWAY_RST;
    words
}

/// The request that reads the link settings, by the `answer` to one without masks.
///
/// # Errors
/// The answer has no number of words, which the kernel gives as a negative one.
pub fn link_request(answer: &EthtoolWords) -> Result<EthtoolWords, String> {
    let [.., told] = answer[3].to_ne_bytes();
    let words = told.cast_signed().checked_neg().filter(|&words| words > 0);
    let words = words.ok_or_else(|| format!("the kernel tells {told:#04x} words of a mask"))?;
    let mut request = read_request(Part::Link);
    request[3] = u32::from_ne_bytes([0, 0, 0, words.cast_unsigned()]);
    Ok(request)
}

/// The words of the structure of `part` that `words` begins with; `None` when it is no whole one.
#[must_use]
pub fn structure(part: Part, words: &[u32]) -> Option<&[u32]> {
    let length = match part {
        Part::Channels | Part::Ring => 9,
        Part::Pause => 4,
        Part::Eee => 10,
        Part::Link => {
            let [.., mask_words] = words.get(3)?.to_ne_bytes();
            let mask_words = usize::from(mask_words);
            if !(1..=MOST_MASK_WORDS).contains(&mask_words) {
                return None;
            }
            LINK_WORDS + 3 * mask_words
        }
    };
    words.get(..length)
}

/// The request that sets `part` of a port to `words`, a whole structure of it and nothing more.
#[must_use]
pub fn write_request(part: Part, words: &[u32]) -> Option<EthtoolWords> {
    let whole = structure(part, words).filter(|whole| whole.len() == words.len())?;
    let mut request = [0; ETHTOOL_WORDS];
    request[..whole.len()].copy_from_slice(whole);
    request[0] = part.set();
    Some(request)
}

/// What the structure `now` of `part` has to be for a sending at `speed_mbps`: at least two transmit
/// queues, else all that there can be; a transmit ring of 4096 places or the most there can be; a fixed
/// speed and full duplex; no pause frames; no EEE. It is `now` itself where that is so already.
///
/// # Panics
/// `now` is no whole structure of `part`.
#[must_use]
pub fn wanted(part: Part, now: &[u32], speed_mbps: u32) -> Vec<u32> {
    let mut words = now.to_vec();
    match part {
        Part::Channels => {
            // Behind the command: the most of rx, tx, other and combined, then what there is.
            if words[6].saturating_add(words[8]) < 2 {
                words[6] = words[2];
                words[8] = words[4];
            }
        }
        // The most of rx, mini, jumbo and tx, then what there is.
        Part::Ring => words[8] = words[8].max(RING.min(words[4])),
        Part::Link => {
            let [_, port, address, _] = words[2].to_ne_bytes();
            words[1] = speed_mbps;
            words[2] = u32::from_ne_bytes([DUPLEX_FULL, port, address, AUTONEG_DISABLE]);
        }
        // autoneg, rx_pause, tx_pause
        Part::Pause => words[1..4].fill(0),
        // eee_enabled; igb refuses a change that also changes one of the others.
        Part::Eee => words[5] = 0,
    }
    words
}

/// The transmit queues that a port can have, by its structure `channels`: those that only send and
/// those that do both.
///
/// # Panics
/// It is no whole structure.
#[must_use]
pub fn most_transmit_queues(channels: &[u32]) -> u32 {
    channels[2].saturating_add(channels[4])
}

/// The link settings, by their structure `link`.
///
/// # Panics
/// It is no whole structure.
#[must_use]
pub fn link_settings(link: &[u32]) -> LinkSettings {
    let speed = link[1];
    let [duplex, _, _, autoneg] = link[2].to_ne_bytes();
    LinkSettings {
        fixed: autoneg == AUTONEG_DISABLE,
        full_duplex: duplex == DUPLEX_FULL,
        speed_mbps: (!SPEEDS_UNKNOWN.contains(&speed)).then_some(speed),
    }
}

/// Of samples of a clock, each between two looks at another one, the one between the closest looks: the
/// clock, and the middle of the other one with the time from one look to the other. `None` without a sample.
#[must_use]
pub fn tightest(samples: &[[i64; 3]]) -> Option<ClockReading> {
    let tightest = samples
        .iter()
        .min_by_key(|[before, _, after]| after - before);
    tightest.map(|&[before, card_ns, after]| ClockReading {
        raw_ns: before + (after - before) / 2,
        card_ns,
        window_ns: after - before,
    })
}

/// The handle of the qdisc that this program sets at the root of a port.
pub const OUR_QDISC: &str = "100:";

/// The arguments of the calls of tc(8), one after the other, that give `port` the qdiscs of a sending
/// (TOR-CAPAG-041): queue 0 for the priority 3 alone, queue 1 for everything else, which goes nowhere.
///
/// The frames of the sending go past them ([`crate::launch::PRIORITY`]). `etf` is there as the switch: only
/// its `offload` has igb heed the launch times of the frames of queue 0 (`igb_offload_txtime`), and so it
/// stays over a restart of the card. It also drops a frame of another program with the priority 3, as that
/// has no launch time (`is_packet_valid`), so its `delta` is of no account.
#[must_use]
pub fn sending_qdiscs(port: &str, offload: bool) -> [Vec<&str>; 3] {
    let words = |at: &'static str, qdisc: &'static str| {
        let begin = ["qdisc", "add", "dev", port].into_iter();
        let end = qdisc
            .split(' ')
            .filter(|word| offload || *word != "offload");
        begin.chain(at.split(' ')).chain(end).collect()
    };
    [
        words(
            "root handle 100:",
            "mqprio num_tc 2 map 1 1 1 0 1 1 1 1 1 1 1 1 1 1 1 1 queues 1@0 1@1 hw 0",
        ),
        words(
            "parent 100:1",
            "etf clockid CLOCK_TAI delta 2000000 offload",
        ),
        words("parent 100:2", "pfifo limit 0"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{OWN_QDISCS, SENDING_QDISCS};

    #[test]
    fn the_packet_sockets_are_read() {
        let text = "\
sk               RefCnt Type Proto  Iface R Rmem   User   Inode
00000000a1b2c3d4 3      3    0003   4     1 0      0      51234
ffff9a3c41e5b000 3      2    88cc   0     1 0      101    2077
";
        let socket = |protocol, interface| PacketSocket {
            protocol,
            interface,
        };
        assert_eq!(
            packet_sockets(text),
            Ok(vec![socket(PacketSocket::ALL, 4), socket(0x88CC, 0)])
        );
        assert_eq!(packet_sockets(text.lines().next().unwrap()), Ok(vec![]));
        for broken in ["\n00 3 3 0003\n", "\n00 3 3 all 4 1 0 0 5\n", "\n\n"] {
            assert!(packet_sockets(broken).is_err(), "{broken:?}");
        }
    }

    #[test]
    fn the_qdiscs_are_read() {
        let read = |text: &str| -> Vec<(String, String)> {
            let read = qdiscs(text).unwrap().into_iter();
            read.map(|q| (q.kind, q.handle)).collect()
        };
        let are = |qdiscs: &[(&str, &str)]| -> Vec<(String, String)> {
            let qdiscs = qdiscs.iter();
            qdiscs.map(|&(a, b)| (a.to_owned(), b.to_owned())).collect()
        };
        assert_eq!(
            read(OWN_QDISCS),
            are(&[("mq", "0:"), ("fq_codel", "0:"), ("fq_codel", "0:")])
        );
        assert_eq!(
            read(SENDING_QDISCS),
            are(&[("mqprio", OUR_QDISC), ("etf", "800b:"), ("pfifo", "800c:")])
        );
        assert_eq!(
            read("qdisc noqueue 0: root refcnt 2 \n"),
            are(&[("noqueue", "0:")])
        );
        assert_eq!(read(""), []);
        let continued = "             mode:dcb\n";
        for broken in [
            "qdisc mq",
            "qdisc mq root",
            "class mq 0: root",
            "\n",
            " \n",
            continued,
            &format!("{continued}{SENDING_QDISCS}"),
            &format!("\n{SENDING_QDISCS}"),
            &format!("{SENDING_QDISCS}\n"),
            &format!("{SENDING_QDISCS}mode:dcb\n"),
        ] {
            assert!(qdiscs(broken).is_err(), "{broken:?}");
        }
    }

    #[test]
    fn the_tightest_sample_counts() {
        let samples = [[100, 7, 200], [300, 8, 341], [400, 9, 441]];
        let reading = |raw_ns, card_ns, window_ns| ClockReading {
            raw_ns,
            card_ns,
            window_ns,
        };
        assert_eq!(tightest(&samples), Some(reading(320, 8, 41)));
        assert_eq!(tightest(&[[-100, 7, -50]]), Some(reading(-75, 7, 50)));
        assert_eq!(tightest(&[]), None);
    }

    /// An answer of igb for the channels: the most and the present ones are both combined.
    fn channels(most: u32, now: u32) -> Vec<u32> {
        vec![0x3C, 0, 0, 1, most, 0, 0, 1, now]
    }

    /// The link settings with masks of a word each.
    fn link(speed: u32, duplex: u8, autoneg: u8) -> Vec<u32> {
        let mut words = vec![7; 15];
        words[..4].copy_from_slice(&[
            0x4C,
            speed,
            u32::from_ne_bytes([duplex, 5, 6, autoneg]),
            u32::from_ne_bytes([1, 2, 3, 1]),
        ]);
        words
    }

    #[test]
    fn the_queues_a_card_can_have_are_those_that_send() {
        assert_eq!(most_transmit_queues(&channels(4, 1)), 4);
        assert_eq!(most_transmit_queues(&[0x3C, 7, 1, 0, 4, 0, 0, 0, 0]), 5);
    }

    #[test]
    fn the_link_settings_are_asked_for_with_the_words_of_the_kernel() {
        let mut answer = read_request(Part::Link);
        assert_eq!(answer[..4], [0x4C, 0, 0, 0]);
        assert!(link_request(&answer).is_err());
        answer[3] = u32::from_ne_bytes([0, 0, 0, (-4_i8).cast_unsigned()]);
        let request = link_request(&answer).unwrap();
        assert_eq!(request[3].to_ne_bytes(), [0, 0, 0, 4]);
        assert_eq!(structure(Part::Link, &request).unwrap().len(), 24);
        assert_eq!(structure(Part::Link, &answer), None);
    }

    #[test]
    fn a_fixed_speed_and_one_that_is_not_told_are_seen() {
        let read = |speed, duplex, autoneg| {
            let settings = link_settings(&link(speed, duplex, autoneg));
            (settings.fixed, settings.full_duplex, settings.speed_mbps)
        };
        assert_eq!(read(100, 1, 0), (true, true, Some(100)));
        assert_eq!(read(1000, 1, 1), (false, true, Some(1000)));
        assert_eq!(read(u32::MAX, 0xFF, 0), (true, false, None));
        assert_eq!(read(0xFFFF, 0, 1), (false, false, None));
    }

    /// Only what has to be another one is changed, so that the driver takes the rest as its own.
    #[test]
    fn what_a_sending_needs_changes_nothing_else() {
        let same = |part, words: Vec<u32>| assert_eq!(wanted(part, &words, 100), words);
        same(Part::Channels, channels(4, 2));
        same(Part::Channels, vec![0x3C, 1, 2, 0, 0, 1, 2, 0, 0]);
        same(Part::Ring, vec![0x10, 4096, 0, 0, 4096, 256, 0, 0, 4096]);
        same(Part::Ring, vec![0x10, 512, 0, 0, 512, 256, 0, 0, 512]);
        same(Part::Link, link(100, 1, 0));
        same(Part::Pause, vec![0x12, 0, 0, 0]);
        same(Part::Eee, vec![0x44, 6, 6, 6, 1, 0, 1, 9, 0, 0]);

        let changed = |part, now: &[u32]| wanted(part, now, 100);
        assert_eq!(changed(Part::Channels, &channels(4, 1)), channels(4, 4));
        for (most, wanted) in [(4096, 4096), (512, 512)] {
            assert_eq!(
                changed(Part::Ring, &[0x10, 4096, 0, 0, most, 200, 0, 0, 256]),
                [0x10, 4096, 0, 0, most, 200, 0, 0, wanted]
            );
        }
        for now in [
            link(1000, 1, 1),
            link(10, 1, 0),
            link(100, 0, 0),
            link(u32::MAX, 0xFF, 1),
        ] {
            assert_eq!(changed(Part::Link, &now), link(100, 1, 0));
        }
        assert_eq!(changed(Part::Pause, &[0x12, 1, 0, 1]), [0x12, 0, 0, 0]);
        assert_eq!(
            changed(Part::Eee, &[0x44, 6, 6, 6, 1, 1, 1, 9, 0, 0]),
            [0x44, 6, 6, 6, 1, 0, 1, 9, 0, 0]
        );
    }

    #[test]
    fn only_a_whole_structure_is_written() {
        for (part, words, command) in [
            (Part::Channels, channels(4, 4), 0x3D),
            (Part::Ring, vec![0x10; 9], 0x11),
            (Part::Link, link(100, 1, 0), 0x4D),
            (Part::Pause, vec![0x12, 1, 1, 1], 0x13),
            (Part::Eee, vec![0x44; 10], 0x45),
        ] {
            let request = write_request(part, &words).unwrap();
            assert_eq!(request[0], command);
            assert_eq!(request[1..words.len()], words[1..]);
            assert!(request[words.len()..].iter().all(|&word| word == 0));
            assert_eq!(write_request(part, &words[1..]), None);
            assert_eq!(write_request(part, &[&words[..], &[0]].concat()), None);
        }
    }

    #[test]
    fn the_qdiscs_of_a_sending_are_told_to_tc() {
        let lines = |offload| sending_qdiscs("tx1", offload).map(|words| words.join(" "));
        let [root, etf, rest] = lines(true);
        assert_eq!(
            root,
            "qdisc add dev tx1 root handle 100: mqprio num_tc 2 \
             map 1 1 1 0 1 1 1 1 1 1 1 1 1 1 1 1 queues 1@0 1@1 hw 0"
        );
        let software = "qdisc add dev tx1 parent 100:1 etf clockid CLOCK_TAI delta 2000000";
        assert_eq!(etf, format!("{software} offload"));
        assert_eq!(rest, "qdisc add dev tx1 parent 100:2 pfifo limit 0");
        assert_eq!(lines(false), [root, software.to_owned(), rest]);
    }
}
