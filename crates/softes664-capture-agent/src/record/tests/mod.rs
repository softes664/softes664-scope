// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Whole recordings on the simulated host: known frames, a run from the request to its end, and
//! the capture it leaves, read by the block walk of the tests and judged by the text of
//! TOR-CAPAG-012.

mod bounds;
mod ends;
mod file;
mod frames;
mod late;
mod losses;
mod readings;
mod reads;
mod sample;
mod settled;

use std::cell::{Ref, RefCell};
use std::fs;
use std::ops::Range;
use std::rc::Rc;

use super::*;
use crate::config::cases::CFG_1;
use crate::pcapng::walk::{self, Block};
use crate::request::Mode;
use crate::sim::{BOOT_ID, Call, Counts, Event, Host, MS};

/// A microsecond.
const US: u64 = 1_000;
/// A second.
const S: u64 = 1_000 * MS;
/// The ready point, from which on these tests send frames: a set-up on a link that is there, with
/// its wait of 1 s, is over well before it.
const READY: u64 = 2 * S;

/// Something done to the host.
type Change = fn(&mut Host);

/// The end of a run and what it left.
struct Run {
    end: End,
    host: Rc<RefCell<Host>>,
}

/// Runs the recorder on `host` for `mode` with the configuration file `config`.
fn run_with(host: Host, mode: Option<Mode>, config: &str) -> Run {
    let (mut sim, mut file, host) = host.run();
    let end = with_request(mode, config, |request| run(request, &mut sim, &mut file));
    Run { end, host }
}

/// Runs the recorder on `host` in mode adapter with CFG-1.
fn record(host: Host) -> Run {
    run_with(host, Some(Mode::Adapter), CFG_1)
}

/// Gives `work` a request for `mode` whose configuration file holds `config`.
fn with_request<T>(mode: Option<Mode>, config: &str, work: impl FnOnce(&Request) -> T) -> T {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("capag.conf");
    fs::write(&path, config).unwrap();
    work(&Request {
        interface: "p1a".to_owned(),
        config: path,
        output: folder.path().join("x1.pcapng"),
        mode,
    })
}

impl Run {
    fn host(&self) -> Ref<'_, Host> {
        self.host.borrow()
    }

    fn calls(&self) -> Vec<Call> {
        self.host().calls()
    }

    /// The times at which the calls that `is_it` finds began.
    fn times(&self, is_it: impl Fn(&Call) -> bool) -> Vec<u64> {
        let host = self.host();
        let found = host.log.iter().filter(|(_, call)| is_it(call));
        found.map(|(at_ns, _)| *at_ns).collect()
    }

    /// The capture of a completed recording: exit status 0, no line, the file whole and closed.
    fn recorded(&self) -> Capture {
        assert_eq!(self.end, End::Recorded);
        assert_eq!((self.end.status(), self.end.line()), (0, None));
        let capture = self.capture();
        assert!(capture.statistics.is_some(), "no statistics block");
        assert_eq!(capture.unfinished, 0, "bytes behind the last block");
        capture
    }

    /// The capture left by an abort: exit status 1, one line with `words`, no statistics block, the
    /// file closed.
    fn aborted(&self, words: &[&str]) -> Capture {
        let capture = self.aborted_with_any_file(words);
        assert_eq!(capture.statistics, None);
        capture
    }

    /// As [`Run::aborted`], for a file that could not be cut back.
    fn aborted_with_any_file(&self, words: &[&str]) -> Capture {
        assert_eq!(self.end.status(), 1, "{:?}", self.end);
        let line = self.end.line().unwrap();
        assert!(line.contains(": aborted: "), "{line}");
        assert!(!line.contains('\n'), "{line}");
        for word in words {
            assert!(line.contains(word), "{word:?} is not in {line:?}");
        }
        self.capture()
    }

    /// The capture in the file, which has to be closed exactly once.
    fn capture(&self) -> Capture {
        let closes = self.times(|call| *call == Call::Close);
        assert_eq!(closes.len(), 1, "closed once");
        assert!(!self.host().has_unused_troubles(), "a trouble did not come");
        Capture::of(self.host().written())
    }

    /// Whether the run was over before the stop request came.
    fn ended_before_the_stop(&self) -> bool {
        !self.host().stop
    }
}

/// An Enhanced Packet Block.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Packet {
    stamp_ns: u64,
    data: Vec<u8>,
    /// Its `opt_comment`.
    mark: Option<String>,
}

/// The Interface Statistics Block.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Statistics {
    stamp_ns: u64,
    /// `isb_ifdrop`.
    card_drops: u64,
    /// `isb_osdrop`.
    socket_drops: u64,
    /// `opt_comment`.
    totals: String,
}

/// A clock block.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Clocked {
    /// The packets that lie before it in the file.
    behind: usize,
    /// Its timestamp, the clock of the card.
    card_ns: u64,
    /// The clocks of the host before and after.
    before_ns: u64,
    after_ns: u64,
    link_down: bool,
}

/// A capture in the form of TOR-CAPAG-012; one that ends an abort may lack its last blocks.
#[derive(Debug)]
struct Capture {
    /// `shb_os`.
    system: String,
    /// The `opt_comment` of the Interface Description Block.
    set_up: String,
    packets: Vec<Packet>,
    clocked: Vec<Clocked>,
    statistics: Option<Statistics>,
    /// The bytes behind the last whole block.
    unfinished: usize,
}

/// The bytes that the whole blocks of `file` have.
fn whole_bytes(file: &[u8]) -> usize {
    whole_bytes_of(file, usize::MAX)
}

/// The bytes that the first `most` whole blocks of `file` have.
fn whole_bytes_of(file: &[u8], most: usize) -> usize {
    let mut at = 0;
    for _ in 0..most {
        let Some(head) = file.get(at..at + 8) else {
            break;
        };
        let total = u32::from_le_bytes(head[4..].try_into().unwrap());
        let end = at + usize::try_from(total).unwrap();
        if end > file.len() || total == 0 {
            break;
        }
        at = end;
    }
    at
}

impl Capture {
    /// Reads `file` and asserts its form.
    fn of(file: &[u8]) -> Capture {
        let whole = whole_bytes(file);
        let mut blocks = walk::walk(&file[..whole]).unwrap();
        let is_clocked = |block: &Block| block.kind == 5 && block.codes() == [1];
        let has_end = blocks
            .last()
            .is_some_and(|block| block.kind == 5 && !is_clocked(block));
        let statistics = has_end.then(|| Capture::statistics(&blocks.pop().unwrap()));
        assert!(blocks.len() >= 2, "the first two blocks: {blocks:?}");
        let mut packets = Vec::new();
        let mut clocked = Vec::new();
        for block in blocks.split_off(2) {
            if is_clocked(&block) {
                clocked.push(Capture::clocked(&block, packets.len()));
            } else {
                packets.push(Capture::packet(&block));
            }
        }
        let (section, interface) = (&blocks[0], &blocks[1]);

        assert_eq!(section.kind, 0x0A0D_0D0A);
        let head = [0x1A2B_3C4D, 0x0000_0001, u32::MAX, u32::MAX];
        assert_eq!([0, 4, 8, 12].map(|at| section.word(at)), head);
        assert_eq!((section.codes(), section.list_ended), (vec![4, 3], true));
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(
            section.text(4),
            format!("softes664-capture-agent {version}")
        );

        assert_eq!(interface.kind, 1);
        assert_eq!([0, 4].map(|at| interface.word(at)), [1, 0]);
        let codes = vec![2, 15, 9, 1];
        assert_eq!((interface.codes(), interface.list_ended), (codes, true));
        assert_eq!(interface.text(2), "p1a");
        assert_eq!(interface.text(15), "8086:1521");
        assert_eq!(interface.options[2].1, [9]);

        let capture = Capture {
            system: section.text(3),
            set_up: interface.text(1),
            packets,
            clocked,
            statistics,
            unfinished: file.len() - whole,
        };
        capture.assert_clocked();
        capture
    }

    /// Reads the clock block `block`, behind `behind` packets, and asserts its form.
    fn clocked(block: &Block, behind: usize) -> Clocked {
        assert_eq!((block.word(0), block.list_ended), (0, true));
        let text = block.text(1);
        let fields: Vec<&str> = text.split(' ').collect();
        let [marker, before, after, link, boot] = fields[..] else {
            panic!("{text}");
        };
        assert_eq!(marker, "softes664-clock/1");
        assert_eq!(boot, format!("boot={BOOT_ID}"));
        let number = |field: &str, key: &str| field.strip_prefix(key).unwrap().parse().unwrap();
        Clocked {
            behind,
            card_ns: block.stamp(4),
            before_ns: number(before, "before_ns="),
            after_ns: number(after, "after_ns="),
            link_down: match link {
                "link=up" => false,
                "link=down" => true,
                _ => panic!("{text}"),
            },
        }
    }

    /// Asserts what holds for the clock blocks of every capture: none in mode host; in mode adapter
    /// their clocks rise, each is at most 10 us wide, and no packet behind one has a stamp further
    /// below it than the accuracy of the stamps.
    fn assert_clocked(&self) {
        if !self.set_up.contains(" mode=adapter ") {
            assert_eq!(self.clocked, []);
            return;
        }
        let accuracy = self.set_up.split("stamp_acc_ns=").nth(1).unwrap();
        let accuracy_ns: u64 = accuracy.split(' ').next().unwrap().parse().unwrap();
        for pair in self.clocked.windows(2) {
            assert!(pair[0].card_ns < pair[1].card_ns, "{pair:?}");
            assert!(pair[0].after_ns < pair[1].before_ns, "{pair:?}");
        }
        for block in &self.clocked {
            let width_ns = block.after_ns - block.before_ns;
            assert!((1..=10_000).contains(&width_ns), "{block:?}");
            let behind = &self.packets[block.behind..];
            let early = behind
                .iter()
                .find(|packet| packet.stamp_ns + accuracy_ns < block.card_ns);
            assert_eq!(early, None, "behind {block:?}");
        }
    }

    fn packet(block: &Block) -> Packet {
        assert_eq!(block.kind, 6);
        assert_eq!(block.word(0), 0, "interface");
        let bytes = u32::try_from(block.data.len()).unwrap();
        assert_eq!([12, 16].map(|at| block.word(at)), [bytes; 2]);
        // An option list is there only for a mark.
        let marked = !block.options.is_empty();
        assert_eq!(block.list_ended, marked);
        assert_eq!(block.codes(), vec![1; usize::from(marked)]);
        Packet {
            stamp_ns: block.stamp(4),
            data: block.data.clone(),
            mark: marked.then(|| block.text(1)),
        }
    }

    fn statistics(block: &Block) -> Statistics {
        assert_eq!(block.word(0), 0, "interface");
        assert_eq!((block.codes(), block.list_ended), (vec![5, 7, 1], true));
        Statistics {
            stamp_ns: block.stamp(4),
            card_drops: block.number(5).unwrap(),
            socket_drops: block.number(7).unwrap(),
            totals: block.text(1),
        }
    }

    /// The bytes of its frames.
    fn data(&self) -> Vec<&[u8]> {
        self.packets.iter().map(|p| p.data.as_slice()).collect()
    }

    /// Asserts that its frames are exactly `sent`.
    fn assert_frames(&self, sent: &[Vec<u8>]) {
        let differs = self.data().iter().zip(sent).position(|(a, b)| a != b);
        assert_eq!(differs, None, "the first frame that differs");
        assert_eq!(self.packets.len(), sent.len(), "frames in the file");
    }

    /// The places of the frames with a mark, counted from 0, and the marks.
    fn marks(&self) -> Vec<(usize, &str)> {
        let packets = self.packets.iter().enumerate();
        packets
            .filter_map(|(i, packet)| Some((i, packet.mark.as_deref()?)))
            .collect()
    }

    /// Asserts the values of the statistics block: `isb_ifdrop`, `isb_osdrop`, the text of the
    /// totals, and as its timestamp that of the last frame, 0 without one.
    #[track_caller]
    fn assert_totals(&self, card_drops: u64, socket_drops: u64, totals: &str) {
        let expected = Statistics {
            stamp_ns: self.packets.last().map_or(0, |packet| packet.stamp_ns),
            card_drops,
            socket_drops,
            totals: totals.to_owned(),
        };
        assert_eq!(self.statistics.as_ref(), Some(&expected));
    }
}

/// The totals of a recording without a loss.
const NO_LOSS: &str = "softes664-link/1 losses=0 damaged=0";

/// The frame `number` with `bytes` bytes to `destination`, `tag` behind its addresses: the frame
/// number behind the type 0x88B5, then bytes that count up from the low byte of that number.
fn known(number: u32, bytes: usize, destination: [u8; 6], tag: &[u8]) -> Vec<u8> {
    let mut frame = destination.to_vec();
    frame.extend([0x02, 0, 0, 0, 0, 0x10]);
    frame.extend(tag);
    frame.extend([0x88, 0xB5]);
    frame.extend(number.to_be_bytes());
    let pattern = (number..).map(|value| value.to_le_bytes()[0]);
    frame.extend(pattern.take(bytes - frame.len()));
    frame
}

/// The frame `number` of the set K1: 210 frames, counted from 0, whose lengths and destinations
/// take turns; frames 105 and 106 have a VLAN tag.
fn k1(number: u32) -> Vec<u8> {
    const LENGTHS: [usize; 7] = [60, 61, 64, 128, 512, 1024, 1514];
    const DESTINATIONS: [[u8; 6]; 3] = [
        [0x03, 0, 0, 0, 0, 0x01],
        [0x03, 0, 0, 0, 0, 0x02],
        [0x02, 0, 0, 0, 0, 0x99],
    ];
    let place = usize::try_from(number).unwrap();
    let (tag, bytes): (&[u8], usize) = match number {
        105 => (&[0x81, 0x00, 0xA0, 0x05], 1518),
        106 => (&[0x88, 0xA8, 0x60, 0x06], 64),
        _ => (&[], LENGTHS[place % 7]),
    };
    known(number, bytes, DESTINATIONS[place % 3], tag)
}

/// Frames `numbers` of the set K1.
fn k1s(numbers: Range<u32>) -> Vec<Vec<u8>> {
    numbers.map(k1).collect()
}

/// The frame `number` of the set K6: any count of frames of 1514 bytes to one destination.
fn k6(number: u32) -> Vec<u8> {
    known(number, 1514, [0x03, 0, 0, 0, 0, 0x01], &[])
}

/// Sends `frames` from `begin_ns` on, `apart_ns` apart.
fn send(host: &mut Host, begin_ns: u64, apart_ns: u64, frames: &[Vec<u8>]) {
    for (at_ns, frame) in (begin_ns..)
        .step_by(usize::try_from(apart_ns).unwrap())
        .zip(frames)
    {
        host.at(at_ns, Event::Frame(frame.clone()));
    }
}

/// Sends K1 whole from the ready point on, 1 ms apart, and gives the stop request 2 s after the
/// last frame, as TVP-CAPAG-001.
fn k1_recording(host: &mut Host) {
    send(host, READY, MS, &k1s(0..210));
    host.at(READY + 209 * MS + 2 * S, Event::Stop);
}

/// The frames of K6 sent every 250 us in `during`, with their times.
fn k6_during(during: Range<u64>) -> Vec<(u64, Vec<u8>)> {
    during.step_by(250_000).zip((0..).map(k6)).collect()
}

/// Sends `frames` at their times.
fn send_at(host: &mut Host, frames: &[(u64, Vec<u8>)]) {
    for (at_ns, frame) in frames {
        host.at(*at_ns, Event::Frame(frame.clone()));
    }
}

/// Cuts the cable at `at_ns`, `damage` being what the card counts of a frame cut in the middle, and
/// makes it whole again `open_ns` later. The first time at which the link is there again.
fn cut(host: &mut Host, at_ns: u64, open_ns: u64, damage: Counts) -> u64 {
    host.at(at_ns, Event::Counted(damage));
    host.at(at_ns, Event::Cut);
    host.at(at_ns + open_ns, Event::Plug);
    at_ns + open_ns + host.link_up_ns
}

/// The damage that the cuts of these tests make: 3 in all.
const DAMAGE: Counts = Counts {
    missed: 0,
    errors: 2,
    rfc: 1,
    rjc: 0,
};

#[test]
fn the_known_frames_are_those_of_tvp_capag() {
    let all = k1s(0..210);
    // TVP-CAPAG-041 gives the bytes of K1.
    assert_eq!(all.iter().map(Vec::len).sum::<usize>(), 102_351);
    assert_eq!(
        all[105][12..22],
        [0x81, 0, 0xA0, 5, 0x88, 0xB5, 0, 0, 0, 105]
    );
    assert_eq!(all[106][12..18], [0x88, 0xA8, 0x60, 6, 0x88, 0xB5]);
    assert_eq!(
        all[2][..21],
        [
            2, 0, 0, 0, 0, 0x99, 2, 0, 0, 0, 0, 0x10, 0x88, 0xB5, 0, 0, 0, 2, 2, 3, 4
        ]
    );
    assert_eq!(k6(7).len(), 1514);
}
