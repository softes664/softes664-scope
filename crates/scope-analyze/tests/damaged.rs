// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Damaged inputs (TOR-TXCAP-012): the `tx_100` table, as it is damaged and with its CRC renewed
//! after it, and a capture of the `tx_100` records in either byte order, changed at random (seeded
//! splitmix64: a byte replaced, the file cut, bytes inserted), the same with two pauses in it, also
//! with its frames, stamps and marks changed, the same again with two sub-VLs and UDP checksums and
//! the fields of its datagrams changed, and edge files built on them (files of 0 bytes, no frame, a
//! board frame cut or with odd lengths). Every run ends with a report of the tool's output
//! form (the last line `PASS` or `FAIL`, or one `ERROR` line), its exit status matching, never with
//! a panic.

#[path = "common/pcapng.rs"]
mod agent_capture;
mod common;

use std::ffi::OsString;
use std::fs;
use std::io;
use std::ops::Range;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::{LazyLock, mpsc};
use std::thread;
use std::time::Duration;

use agent_capture::{AgentCapture, COMMENT, Order, Packet, Value};
use common::{Run, Scratch, binary, form_error, output, run_args};
use scope_analyze::run::run;
use scope_decode::crc::crc32;
use scope_decode::frame::{
    IP_CHECKSUM, IP_DST, IP_FLAGS_FRAG, IP_ID, IP_SRC, IP_TOTAL_LEN, UDP_CHECKSUM, UDP_DST,
    UDP_LENGTH, UDP_SRC,
};
use scope_decode::table::{
    H_PORT_COUNT, H_TOTAL_SIZE, HEADER_LEN, P_SRC_UDP, P_SUB_VL, PORT_LEN, V_SUB_VL_COUNT, VL_LEN,
};

const TABLE: &[u8] = include_bytes!("../../../tests/data/tx_100.table.bin");
/// The `tx_100` records, a classic pcap file.
const CLASSIC: &[u8] = include_bytes!("../../../tests/data/tx_100.pcap");

/// A capture of the capture agent of the `tx_100` records in each of [`Order::BOTH`]:
/// little-endian, big-endian.
static CAPTURES: LazyLock<[Vec<u8>; 2]> =
    LazyLock::new(|| Order::BOTH.map(|order| AgentCapture::of_classic(order, CLASSIC).bytes()));

/// The [`marked`] capture in each of [`Order::BOTH`].
static MARKED: LazyLock<[Vec<u8>; 2]> =
    LazyLock::new(|| Order::BOTH.map(|order| marked(order).bytes()));

/// The [`datagrams`] capture in each of [`Order::BOTH`].
static DATAGRAMS: LazyLock<[AgentCapture; 2]> = LazyLock::new(|| Order::BOTH.map(datagrams));

/// The big-endian capture of the first three records alone, so that most damage hits the fields of
/// its blocks. They are those of another station: a run refuses three frames of the End System.
static SMALL: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut capture = AgentCapture::of_classic(Order::Big, CLASSIC);
    capture.packets.truncate(3);
    for packet in &mut capture.packets {
        packet.data[6] = 0;
    }
    capture.bytes()
});

/// The records of `tx_100`, each a frame of the End System, that are lost in [`marked`].
const LOST: [Range<usize>; 2] = [400..407, 800..860];

/// The capture of the `tx_100` records in byte order `order` with two pauses: the records of
/// [`LOST`] are gone, and the next one carries their number as its mark.
fn marked(order: Order) -> AgentCapture {
    with_losses(AgentCapture::of_classic(order, CLASSIC))
}

/// `capture`, one of the `tx_100` records, without those of [`LOST`], each loss marked.
fn with_losses(mut capture: AgentCapture) -> AgentCapture {
    for lost in LOST.iter().rev() {
        let losses = u32::try_from(lost.len()).unwrap();
        capture.packets[lost.end].mark(losses);
        capture.packets.drain(lost.clone());
    }
    total_the_marks(&mut capture);
    capture
}

/// The losses marked on `packet`.
fn losses(packet: &Packet) -> u32 {
    let mark = packet.options.iter().find(|option| option.code == COMMENT);
    let Some(Value::Bytes(text)) = mark.map(|option| &option.value) else {
        return 0;
    };
    let text = std::str::from_utf8(text).unwrap();
    text.rsplit('=').next().unwrap().parse().unwrap()
}

/// Makes the totals of `capture` those of its marks.
fn total_the_marks(capture: &mut AgentCapture) {
    let total = capture.packets.iter().map(losses).sum();
    capture.set_totals(total, 0);
}

/// The frames the End System sends in a period of the `tx_100` table.
const PERIOD_FRAMES: usize = 56;

/// The marked capture changed as seed `seed` gives, still in the form of a capture: 1 to 4 times a
/// loss marked where none was, a mark gone, frames gone without a mark, a frame of another VL, the
/// frames from one on later by up to 2 s, those after a pause by up to 2 hours, in place of all
/// marks one every one to three periods, or a frame twice.
fn changed(seed: u64) -> AgentCapture {
    let mut r = SplitMix64(seed);
    let mut capture = marked(Order::BOTH[r.below_len(2)]);
    for _ in 0..=r.below(4) {
        let packets = &mut capture.packets;
        let at = r.below_len(packets.len());
        match r.below(8) {
            0 if losses(&packets[at]) == 0 => packets[at].mark(1 + u32::from(r.byte())),
            0 => {}
            1 => {
                let marked = packets.iter_mut().find(|packet| losses(packet) > 0);
                if let Some(packet) = marked {
                    packet.options.remove(0);
                }
            }
            2 => {
                let end = packets.len().min(at + 1 + r.below_len(40));
                packets.drain(at..end);
            }
            3 => packets[at].data[5] = r.byte() % 32,
            4 => {
                let by_ns = r.below(2_000_000_000);
                packets[at..].iter_mut().for_each(|p| p.stamp += by_ns);
            }
            5 => {
                let by_ns = r.below(7_200_000_000_000);
                let after = packets.iter().rposition(|packet| losses(packet) > 0);
                let after = after.unwrap_or(at);
                packets[after..].iter_mut().for_each(|p| p.stamp += by_ns);
            }
            6 => {
                let apart = PERIOD_FRAMES + r.below_len(2 * PERIOD_FRAMES);
                for packet in packets.iter_mut().filter(|packet| losses(packet) > 0) {
                    packet.options.remove(0);
                }
                let marked = packets.len().saturating_sub(PERIOD_FRAMES);
                let marked = packets[..marked].iter_mut().step_by(apart);
                marked.for_each(|packet| packet.mark(1));
            }
            _ => packets.insert(at, packets[at].clone()),
        }
    }
    // The counters are taken after the last frame.
    capture.statistics.stamp = capture.packets.last().unwrap().stamp;
    total_the_marks(&mut capture);
    capture
}

/// The index of VL 19 of `tx_100`, whose messages take two frames, and of its port, the last one.
const FRAGMENTED: usize = 2;

/// The UDP source port of the second port of VL 19 in [`two_sub_vls`].
const SECOND_PORT: [u8; 2] = 1103_u16.to_be_bytes();

/// The `tx_100` table with a second port on VL 19, of sub-VL 1: a copy of the first after it, but
/// for its UDP source port.
fn two_sub_vls() -> Vec<u8> {
    let mut table = TABLE.to_vec();
    table[HEADER_LEN + VL_LEN * FRAGMENTED + V_SUB_VL_COUNT] = 2;
    let ports = HEADER_LEN + VL_LEN * (FRAGMENTED + 1);
    let end = ports + PORT_LEN * (FRAGMENTED + 1);
    let mut port = table[end - PORT_LEN..end].to_vec();
    port[P_SRC_UDP..P_SRC_UDP + 2].copy_from_slice(&SECOND_PORT);
    port[P_SUB_VL] = 1;
    table.splice(end..end, port);
    table[H_PORT_COUNT + 1] += 1;
    let total = u32::try_from(table.len()).unwrap();
    table[H_TOTAL_SIZE..H_TOTAL_SIZE + 4].copy_from_slice(&total.to_be_bytes());
    with_crc(table)
}

/// The [`marked`] capture in byte order `order` as an End System of the table [`two_sub_vls`] sends
/// it: every second message of VL 19 is one of its second port, the frames of the two take turns,
/// and each datagram has its UDP checksum.
fn datagrams(order: Order) -> AgentCapture {
    let mut capture = AgentCapture::of_classic(order, CLASSIC);
    let vl_id = |packet: &Packet| packet.data[5];
    let of_vl = |id: u8| {
        let all = capture.packets.iter().enumerate();
        let of_it: Vec<usize> = all
            .filter(|(_, packet)| vl_id(packet) == id)
            .map(|(i, _)| i)
            .collect();
        of_it
    };
    let (one_frame, two_frames) = ([of_vl(17), of_vl(18)].concat(), of_vl(19));
    for i in one_frame {
        set_udp_checksum(&mut capture.packets, &[i]);
    }
    for four in two_frames.as_chunks::<4>().0 {
        capture.packets[four[2]].data[UDP_SRC].copy_from_slice(&SECOND_PORT);
        set_udp_checksum(&mut capture.packets, &four[..2]);
        set_udp_checksum(&mut capture.packets, &four[2..]);
        // The frames change places, their sequence numbers and stamps stay.
        let mut first_ends = capture.packets[four[1]].data.clone();
        let second_begins = &mut capture.packets[four[2]].data;
        std::mem::swap(
            first_ends.last_mut().unwrap(),
            second_begins.last_mut().unwrap(),
        );
        std::mem::swap(&mut first_ends, second_begins);
        capture.packets[four[1]].data = first_ends;
    }
    with_losses(capture)
}

/// Sets the UDP checksum of the datagram whose fragments are the `parts` of `packets`, in order:
/// the one's complement sum over the addresses, the protocol, the UDP length and the datagram.
fn set_udp_checksum(packets: &mut [Packet], parts: &[usize]) {
    let first = &mut packets[parts[0]].data;
    first[UDP_CHECKSUM].fill(0);
    let mut summed = first[IP_SRC.start..IP_DST.end].to_vec();
    summed.extend([0, 17]);
    summed.extend(&first[UDP_LENGTH]);
    for &part in parts {
        let data = &packets[part].data;
        let total = u16::from_be_bytes(data[IP_TOTAL_LEN].try_into().unwrap());
        summed.extend(&data[UDP_SRC.start..14 + usize::from(total)]);
    }
    let sum = ones_complement(&summed);
    let sum = if sum == 0 { 0xFFFF } else { sum };
    packets[parts[0]].data[UDP_CHECKSUM].copy_from_slice(&sum.to_be_bytes());
}

/// The capture of [`datagrams`] changed as seed `seed` gives, still in the form of a capture: 1 to
/// 12 times a field that makes a datagram of frames drawn, a byte of its data, the end of a frame,
/// or a frame in place of another; the IPv4 header checksum of three in four then set right.
fn changed_datagrams(seed: u64) -> AgentCapture {
    let mut r = SplitMix64(seed);
    let mut capture = DATAGRAMS[r.below_len(2)].clone();
    let packets = &mut capture.packets;
    for _ in 0..=r.below(12) {
        let at = r.below_len(packets.len());
        let other = packets[(at + 1 + r.below_len(6)).min(packets.len() - 1)]
            .data
            .clone();
        let data = &mut packets[at].data;
        // A frame changed before may end within the fields.
        if data.len() < UDP_CHECKSUM.end {
            continue;
        }
        match r.below(9) {
            0 => data[IP_FLAGS_FRAG.start] ^= 0x20,
            1 => data[IP_FLAGS_FRAG.end - 1] ^= 1 << r.below(8),
            2 => data[IP_ID].copy_from_slice(other.get(IP_ID).unwrap_or(&[0, 0])),
            3 => {
                // The length of the frame goes with its total length.
                let total = 20 + u16::from(r.byte() >> r.below(8)) * 6;
                data[IP_TOTAL_LEN].copy_from_slice(&total.to_be_bytes());
                data.resize(14 + 46.max(usize::from(total) + 1), r.byte());
            }
            4 => data[UDP_LENGTH.end - 1] = r.byte(),
            5 => data[UDP_CHECKSUM.start + r.below_len(2)] = r.byte(),
            6 => data[IP_SRC.start + r.below_len(UDP_DST.end - IP_SRC.start)] = r.byte(),
            7 => data.truncate(r.below_len(data.len())),
            _ => *data = other,
        }
        if data.len() >= IP_DST.end && r.below(4) > 0 {
            set_ip_checksum(data, 20);
        }
    }
    capture
}

/// How long one run in process may take.
const DEADLINE: Duration = Duration::from_secs(10);

/// splitmix64, arithmetic modulo 2^64.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// `next()` modulo `n`, `n` at least 1.
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    /// [`Self::below`] for a size or an offset.
    fn below_len(&mut self, n: usize) -> usize {
        usize::try_from(self.below(u64::try_from(n).unwrap())).unwrap()
    }

    /// [`Self::below`]`(256)` as a byte.
    fn byte(&mut self) -> u8 {
        u8::try_from(self.below(256)).unwrap()
    }
}

/// The table or the capture changed as seed `seed` gives, the kind of change `seed` mod 3: a byte
/// replaced, the file cut, 1 to 64 bytes inserted.
fn damage_file(base: &[u8], seed: u64) -> Vec<u8> {
    let mut r = SplitMix64(seed);
    let mut out = base.to_vec();
    let n = base.len();
    match seed % 3 {
        0 => {
            let o = r.below_len(n);
            out[o] = r.byte();
        }
        1 => out.truncate(r.below_len(n)),
        _ => {
            let k = 1 + r.below_len(64);
            let o = r.below_len(n + 1);
            let bytes: Vec<u8> = (0..k).map(|_| r.byte()).collect();
            out.splice(o..o, bytes);
        }
    }
    out
}

/// The two input files of one run.
#[derive(Clone)]
struct Files {
    table: Vec<u8>,
    capture: Vec<u8>,
}

impl Files {
    /// The `tx_100` files.
    fn tx100() -> Files {
        Files {
            table: TABLE.to_vec(),
            capture: CAPTURES[0].clone(),
        }
    }
}

/// Which file a variant damages.
#[derive(Debug, Clone, Copy)]
enum Which {
    Table,
    /// The table, its CRC-32 written again after the damage.
    TableCrc,
    /// The little-endian capture.
    Little,
    /// The big-endian capture.
    Big,
    /// The capture of three records.
    Small,
    /// The capture with two pauses, little-endian for an even seed.
    Marked,
    /// The capture with two pauses, changed by [`changed`].
    Changed,
    /// The table with two sub-VLs on a VL and its capture, changed by [`changed_datagrams`].
    Datagrams,
}

impl Which {
    const ALL: [Which; 8] = [
        Which::Table,
        Which::TableCrc,
        Which::Little,
        Which::Big,
        Which::Small,
        Which::Marked,
        Which::Changed,
        Which::Datagrams,
    ];

    /// The `tx_100` files with this one damaged by seed `seed`.
    fn damaged(self, seed: u64) -> Files {
        let mut f = Files::tx100();
        match self {
            Which::Table => f.table = damage_file(TABLE, seed),
            Which::TableCrc => f.table = with_crc(damage_file(TABLE, seed)),
            Which::Little => f.capture = damage_file(&CAPTURES[0], seed),
            Which::Big => f.capture = damage_file(&CAPTURES[1], seed),
            Which::Small => f.capture = damage_file(&SMALL, seed),
            Which::Marked => f.capture = damage_file(&MARKED[usize::from(seed % 2 == 1)], seed),
            Which::Changed => f.capture = changed(seed).bytes(),
            Which::Datagrams => {
                f.table = two_sub_vls();
                f.capture = changed_datagrams(seed).bytes();
            }
        }
        f
    }
}

/// `table` with the CRC-32 at byte 12 that of its bytes from 16 on (HLR-CFG-004), when it holds
/// both.
fn with_crc(mut table: Vec<u8>) -> Vec<u8> {
    if let Some((head, rest)) = table.split_at_mut_checked(16) {
        head[12..].copy_from_slice(&crc32(rest).to_be_bytes());
    }
    table
}

/// The output and exit status of a run in process on `args`, the files read by `read`.
fn in_process(args: &[OsString], read: impl FnMut(&Path) -> io::Result<Vec<u8>>) -> (Vec<u8>, u8) {
    let report = run(args, read);
    let mut out = Vec::new();
    report.write(&mut out).unwrap();
    (out, report.status())
}

/// A run in process on `files`.
fn run_files(files: &Files) -> (Vec<u8>, u8) {
    let args = run_args("table.bin", "capture.pcapng");
    in_process(&args, |path| match path.to_str() {
        Some("table.bin") => Ok(files.table.clone()),
        Some("capture.pcapng") => Ok(files.capture.clone()),
        _ => Err(io::ErrorKind::NotFound.into()),
    })
}

/// How the runs of one file ended: by status, then the problems found, each naming its seed.
#[derive(Default)]
struct Tally {
    status: [u32; 3],
    problems: Vec<String>,
}

/// A run in process on `files` on a thread of its own, under `catch_unwind` and [`DEADLINE`]: its
/// output and status, or why it gave none (a panic, no end in time; such a thread is left behind).
fn run_in_time(files: Files) -> Result<(Vec<u8>, u8), &'static str> {
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let ran = panic::catch_unwind(AssertUnwindSafe(|| run_files(&files)));
        let _ = send.send(ran);
    });
    match receive.recv_timeout(DEADLINE) {
        Ok(Ok(out)) => Ok(out),
        Ok(Err(_)) => Err("panic"),
        Err(_) => Err("no end within the deadline"),
    }
}

/// Seeds 1 to 100 of each of [`Which`], in process, each under [`run_in_time`]; a panic, a run
/// past the deadline or a report out of form fails the test with its file and seed.
#[test]
fn tor_txcap_012_damaged_files_end_with_a_verdict_or_an_input_error() {
    let mut tallies = Vec::new();
    for which in Which::ALL {
        let mut tally = Tally::default();
        for seed in 1..=100 {
            match run_in_time(which.damaged(seed)) {
                Err(e) => tally.problems.push(format!("{which:?} seed {seed}: {e}")),
                Ok((out, status)) => {
                    if let Some(e) = form_error(&out, status) {
                        tally.problems.push(format!("{which:?} seed {seed}: {e}"));
                    } else {
                        tally.status[usize::from(status)] += 1;
                    }
                }
            }
        }
        tallies.push((which, tally));
    }
    for (which, tally) in &tallies {
        assert!(tally.problems.is_empty(), "{which:?}: {:?}", tally.problems);
    }
    // The damage reaches the decoders and what follows them: of each file some variants are
    // refused, but of the datagrams, and of all but the table whose CRC is left some are taken.
    for (which, tally) in &tallies {
        let [passed, failed, refused] = tally.status;
        let taken = passed + failed;
        let in_form = matches!(which, Which::Datagrams);
        assert!(refused > 0 || in_form, "{which:?} {:?}", tally.status);
        let crc_left = matches!(which, Which::Table);
        assert!(taken > 0 || crc_left, "{which:?} {:?}", tally.status);
    }
}

/// The output of a run on the `tx_100` table and `capture`, which must end in form; `what` names
/// the capture.
fn text_of(what: &str, capture: Vec<u8>) -> String {
    let table = TABLE.to_vec();
    let ran = run_in_time(Files { table, capture });
    let (out, status) = ran.unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_eq!(form_error(&out, status), None, "{what}");
    String::from_utf8(out).unwrap()
}

/// The whole captures with marks are placed with their two pauses.
#[test]
fn tor_txcap_012_the_captures_with_marks_are_placed() {
    for file in MARKED.iter() {
        let text = text_of("whole", file.clone());
        let pauses = text.lines().filter(|l| l.starts_with("value pause "));
        let ends: Vec<&str> = pauses.filter_map(|l| l.split(" entries=").nth(1)).collect();
        assert_eq!(ends, ["7", "60"], "{text}");
        assert!(!text.contains("FAIL TOR-TXCAP-050 "), "{text}");
    }
}

/// Whether the output `text` has a line of each of `uids`.
fn fails_all(text: &str, uids: &[&str]) -> bool {
    let fails = |uid| text.contains(&format!("\nFAIL TOR-TXCAP-{uid} "));
    uids.iter().all(fails)
}

/// Whether the run of the output `text` took no placement (TOR-TXCAP-114): a pause has no size.
fn is_not_placed(text: &str) -> bool {
    let mut pauses = text.lines().filter(|l| l.starts_with("value pause "));
    pauses.any(|l| l.ends_with(" entries=none"))
}

/// An end of a run on a changed capture.
struct End {
    /// Its name.
    name: &'static str,
    /// Whether the run of an output ended so.
    is_reached: fn(&str) -> bool,
    /// The least number of the seeds that must reach it.
    least_seeds: u32,
}

/// The ends the changed captures reach. No run has lines of both 077 and 091: the check of 077
/// needs a pause, and with one a failure of 091 leaves it no placement to read (114). Not among
/// them are a placed run with a line of 091 and none of 095, which no seed gives, and the input
/// error of 109: Ls of the `tx_100` table is far below half of its least BAG, so a step that long
/// fails 095.
const ENDS: [End; 10] = [
    End {
        name: "110, a short segment",
        is_reached: |t| t.contains("\nERROR segment "),
        least_seeds: 4,
    },
    End {
        name: "110, no long segment",
        is_reached: |t| t.contains("\nERROR the longest segment "),
        least_seeds: 6,
    },
    End {
        name: "112",
        is_reached: |t| t.contains("\nERROR pause "),
        least_seeds: 7,
    },
    End {
        name: "099",
        is_reached: |t| t.contains("\nERROR two fitting "),
        least_seeds: 3,
    },
    End {
        name: "without a placement",
        is_reached: is_not_placed,
        least_seeds: 25,
    },
    End {
        name: "placed",
        is_reached: |t| t.contains("\nvalue opening entry="),
        least_seeds: 50,
    },
    End {
        name: "no placement fits",
        is_reached: |t| fails_all(t, &["050"]),
        least_seeds: 35,
    },
    End {
        name: "077, 094 and 095",
        is_reached: |t| fails_all(t, &["077", "094", "095"]),
        least_seeds: 30,
    },
    End {
        name: "091, 094 and 095",
        is_reached: |t| fails_all(t, &["091", "094", "095"]),
        least_seeds: 2,
    },
    End {
        name: "095 without 050",
        is_reached: |t| fails_all(t, &["095"]) && !fails_all(t, &["050"]),
        least_seeds: 10,
    },
];

/// The changed captures with marks reach each of [`ENDS`] as often as it says, and one without a
/// placement has a line of 091 and none of the checks that read a placement.
#[test]
fn tor_txcap_012_changed_captures_with_marks_reach_each_end() {
    let mut counts = [0; ENDS.len()];
    for seed in 1..=200 {
        let text = text_of(&format!("seed {seed}"), changed(seed).bytes());
        for (count, end) in counts.iter_mut().zip(&ENDS) {
            *count += u32::from((end.is_reached)(&text));
        }
        if is_not_placed(&text) {
            assert!(fails_all(&text, &["091"]), "seed {seed}: {text}");
            for uid in ["050", "077", "094", "095"] {
                assert!(!fails_all(&text, &[uid]), "seed {seed}: {text}");
            }
        }
    }
    for (count, end) in counts.iter().zip(&ENDS) {
        let least = end.least_seeds;
        assert!(*count >= least, "{}: {count} of at least {least}", end.name);
    }
}

/// The changed datagrams reach the checks of the frames: the whole capture passes, and the changed
/// ones have lines of each of these.
#[test]
fn tor_txcap_012_changed_datagrams_reach_the_checks_of_the_frames() {
    let failures = |what: &str, capture: Vec<u8>| {
        let table = two_sub_vls();
        let ran = run_in_time(Files { table, capture });
        let (out, status) = ran.unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_eq!(form_error(&out, status), None, "{what}");
        assert!(status < 2, "{what}: {status}");
        let text = String::from_utf8(out).unwrap();
        let fails = text.lines().filter(|l| l.starts_with("FAIL TOR"));
        (fails.map(str::to_owned).collect::<Vec<_>>(), status)
    };
    for whole in DATAGRAMS.iter() {
        assert_eq!(failures("whole", whole.bytes()), (Vec::new(), 0));
    }
    let uids = [32, 33, 34, 35, 36, 37, 38, 39, 40, 43, 101];
    let mut runs = uids.map(|_| 0);
    for seed in 1..=100 {
        let (lines, _) = failures(&format!("seed {seed}"), changed_datagrams(seed).bytes());
        for (count, uid) in runs.iter_mut().zip(uids) {
            let head = format!("FAIL TOR-TXCAP-{uid:03} frame ");
            *count += u32::from(lines.iter().any(|l| l.starts_with(&head)));
        }
    }
    assert!(runs.iter().all(|&count| count > 0), "{runs:?}");
}

/// Writes `files` to a new folder `name` and runs the binary on them by absolute paths; the
/// run must leave the standard error empty and give the bytes and status of the same run in
/// process. Returns the output.
fn through_binary(name: &str, files: &Files) -> Run {
    let dir = Scratch::new(&format!("damaged-{name}"));
    let path = |file: &str, bytes: &[u8]| {
        let p = dir.path().join(file);
        fs::write(&p, bytes).unwrap();
        p.to_str().unwrap().to_owned()
    };
    let args = run_args(
        &path("table.bin", &files.table),
        &path("capture.pcapng", &files.capture),
    );
    let r = output(binary().args(&args), &name);
    assert!(
        r.stderr.is_empty(),
        "{name}: {}",
        String::from_utf8_lossy(&r.stderr)
    );
    let (out, status) = in_process(&args, |p| fs::read(p));
    assert_eq!(r.stdout, out, "{name}");
    assert_eq!(r.status.code(), Some(i32::from(status)), "{name}");
    r
}

/// Seeds 1 to 10 of each file through the binary.
#[test]
fn tor_txcap_012_damaged_files_through_the_binary() {
    for which in Which::ALL {
        for seed in 1..=10 {
            let name = format!("{which:?}-{seed}");
            let r = through_binary(&name, &which.damaged(seed));
            let status = u8::try_from(r.status.code().unwrap()).unwrap();
            assert_eq!(form_error(&r.stdout, status), None, "{name}");
        }
    }
}

/// The `tx_100` capture with board frame 10 (from 0) replaced by what `frame` makes of it, its
/// stamp kept. A board frame of `tx_100` is one whose source address begins with 02:00:00; each of
/// them has the address of its End System.
fn frame_10_replaced(frame: impl FnOnce(&[u8]) -> Vec<u8>) -> Vec<u8> {
    let mut capture = AgentCapture::of_classic(Order::Little, CLASSIC);
    let mut board = capture
        .packets
        .iter_mut()
        .filter(|p| p.data.get(6..9) == Some(&[0x02, 0x00, 0x00]));
    let packet = board.nth(10).unwrap();
    packet.data = frame(&packet.data);
    capture.bytes()
}

/// The one's complement of the one's complement sum of the 16-bit words of `bytes`, a zero byte
/// after an odd one (RFC 768, RFC 791).
fn ones_complement(bytes: &[u8]) -> u16 {
    let mut sum: u32 = bytes
        .chunks(2)
        .map(|w| u32::from(u16::from_be_bytes([w[0], *w.get(1).unwrap_or(&0)])))
        .sum();
    while sum > 0xFFFF {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !u16::try_from(sum).unwrap()
}

/// Sets the IPv4 header checksum of `frame` (IP header at byte 14) to the one's complement sum
/// of the `len` header bytes present.
fn set_ip_checksum(frame: &mut [u8], len: usize) {
    frame[IP_CHECKSUM].fill(0);
    let checksum = ones_complement(&frame[14..14 + len]);
    frame[IP_CHECKSUM].copy_from_slice(&checksum.to_be_bytes());
}

/// The edge files on `tx_100`, by row letter.
fn edge_files() -> Vec<(char, Files)> {
    let with = |change: &dyn Fn(&mut Files)| {
        let mut f = Files::tx100();
        change(&mut f);
        f
    };
    vec![
        ('a', with(&|f| f.table.clear())),
        ('b', with(&|f| f.capture.clear())),
        (
            'c',
            with(&|f| f.capture = AgentCapture::new(Order::Little, Vec::new()).bytes()),
        ),
        (
            'd',
            with(&|f| f.capture = frame_10_replaced(|b| b[..14].to_vec())),
        ),
        (
            'e',
            with(&|f| {
                f.capture = frame_10_replaced(|b| {
                    assert_ipv4_ihl_5(b);
                    let mut b = b[..34].to_vec();
                    b[14] = 0x4F;
                    b[16..18].copy_from_slice(&20u16.to_be_bytes());
                    set_ip_checksum(&mut b, 20);
                    b
                });
            }),
        ),
        (
            'f',
            with(&|f| {
                f.capture = frame_10_replaced(|b| {
                    assert_ipv4_ihl_5(b);
                    let mut b = b.to_vec();
                    b[16..18].fill(0);
                    let ihl = usize::from(b[14] & 0x0F) * 4;
                    set_ip_checksum(&mut b, ihl);
                    b
                });
            }),
        ),
        (
            'g',
            with(&|f| f.capture = frame_10_replaced(|b| b[..1].to_vec())),
        ),
        (
            'h',
            with(&|f| f.capture = frame_10_replaced(|_| Vec::new())),
        ),
    ]
}

/// Asserts that `frame` is IPv4 (`EtherType` 0x0800) with a header of 20 bytes (version 4, IHL 5).
fn assert_ipv4_ihl_5(frame: &[u8]) {
    assert_eq!(frame[12..14], [0x08, 0x00], "EtherType");
    assert_eq!(frame[14], 0x45, "version and IHL");
}

/// The edge files on `tx_100`, through the binary: (a) a table of 0 bytes and (b) a capture of 0
/// bytes end with an `ERROR` naming the input, status 2; (c) no frame at all, board frame 10
/// (d) cut to 14 bytes, (e) to 34 bytes with IHL 15 and total length 20, (f) whole with total
/// length 0, (g) cut to 1 byte, (h) to 0 bytes end with failure lines and `FAIL`, status 1; (d) to
/// (f) fail 032 and 033 at a frame, (g) and (h), whose frame 10 is no board frame, 040 at a frame
/// where the whole files give no such line.
#[test]
fn tor_txcap_012_the_edge_files_end_in_form() {
    let whole = through_binary("edge-whole", &Files::tx100());
    let whole = String::from_utf8(whole.stdout).unwrap();
    for (row, files) in edge_files() {
        let name = format!("edge-{row}");
        let r = through_binary(&name, &files);
        let status = u8::try_from(r.status.code().unwrap()).unwrap();
        assert_eq!(form_error(&r.stdout, status), None, "{name}");
        let text = String::from_utf8(r.stdout).unwrap();
        let last = text.lines().last().unwrap();
        match row {
            'a' | 'b' => {
                let input = if row == 'a' { "table" } else { "capture" };
                assert_eq!(r.status.code(), Some(2), "{name}: {text}");
                assert_eq!(last.split(' ').nth(1), Some(input), "{name}: {text}");
                assert!(last.starts_with("ERROR "), "{name}: {text}");
            }
            _ => {
                assert_eq!(r.status.code(), Some(1), "{name}: {text}");
                assert!(!text.contains("ERROR"), "{name}: {text}");
                assert_eq!(last, "FAIL", "{name}: {text}");
            }
        }
        let frame_lines_of: &[&str] = match row {
            'd' | 'e' | 'f' => &["032", "033"],
            'g' | 'h' => &["040"],
            _ => &[],
        };
        for uid in frame_lines_of {
            let head = format!("FAIL TOR-TXCAP-{uid} frame ");
            let new = |l: &&str| l.starts_with(&head) && !whole.lines().any(|w| w == *l);
            assert!(text.lines().any(|l| new(&l)), "{name}: {text}");
        }
    }
}

/// The output form of these tests ends each line with a line feed alone.
#[test]
fn an_output_with_a_carriage_return_is_out_of_form() {
    let good = format!(
        "tool {}\noption net=A\nERROR x\n",
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(form_error(good.as_bytes(), 2), None);
    for bad in [good.replace('\n', "\r\n"), good.replace("=A", "=\rA")] {
        assert!(form_error(bad.as_bytes(), 2).is_some(), "{bad:?}");
    }
}

/// splitmix64's reference values: the first three draws of seeds 0 and 1.
#[test]
fn splitmix64_gives_its_reference_values() {
    let first_three = |seed| {
        let mut r = SplitMix64(seed);
        [r.next(), r.next(), r.next()]
    };
    assert_eq!(
        first_three(0),
        [
            0xe220_a839_7b1d_cdaf,
            0x6e78_9e6a_a1b9_65f4,
            0x06c4_5d18_8009_454f
        ]
    );
    assert_eq!(
        first_three(1),
        [
            0x910a_2dec_8902_5cc1,
            0xbeeb_8da1_658e_ec67,
            0xf893_a2ee_fb32_555e
        ]
    );
}

/// Whether `out` is `base` with bytes inserted at one place: their common start and end cover
/// `base`.
fn is_insertion(base: &[u8], out: &[u8]) -> bool {
    let start = base.iter().zip(out).take_while(|(x, y)| x == y).count();
    let end = base
        .iter()
        .rev()
        .zip(out.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    out.len() > base.len() && start + end >= base.len()
}

/// The table and capture changes on `tx_100`, each seed's result of the shape its kind gives: the
/// byte drawn at the place drawn; the file cut shorter; 1 to 64 bytes inserted at one place.
#[test]
fn the_file_changes_have_the_shape_of_their_kind() {
    for base in [TABLE, &CAPTURES[0], &CAPTURES[1], &SMALL, &MARKED[0]] {
        for seed in 1..=100 {
            let out = damage_file(base, seed);
            let shaped = match seed % 3 {
                0 => {
                    let mut r = SplitMix64(seed);
                    let o = r.below_len(base.len());
                    let mut want = base.to_vec();
                    want[o] = r.byte();
                    out == want
                }
                1 => out.len() < base.len() && base.starts_with(&out),
                _ => (1..=64).contains(&(out.len() - base.len())) && is_insertion(base, &out),
            };
            assert!(shaped, "{} bytes, seed {seed}", base.len());
        }
    }
}
