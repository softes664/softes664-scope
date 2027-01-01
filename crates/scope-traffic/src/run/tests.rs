// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Refusals of a run, each with its line and without a file, and the files of tables that send on one
//! network. The tables are the "mixed" one with a fault.

use scope_decode::rules::RuleKind;
use scope_decode::table::{
    DIR_RX, E_TIME, H_CRC, H_HEADER_SIZE, H_TOTAL_SIZE, H_VERSION, H_VL_OFF, HEADER_LEN, MODE_SAP,
    NETWORK_B, P_NAME, P_VL, PORT_LEN, V_LMAX, VL_LEN, table_crc,
};
use tempfile::TempDir;

use super::*;

#[path = "../../../scope-file/tests/common/table.rs"]
#[expect(dead_code, reason = "tests/analyzer.rs has a use for the rest")]
mod table;

use table::{Records, mixed, tx_port, tx_vl};

/// Offset of the first port record of [`mixed`], which has three VL records.
const PORTS: usize = HEADER_LEN + 3 * VL_LEN;
/// Offset of its first schedule entry; it has six ports.
const ENTRIES: usize = PORTS + 6 * PORT_LEN;

/// A folder with the inputs of a run, and an empty folder `out` in it for its files.
struct Bench(TempDir);

impl Bench {
    /// With the table `table` and the scenario file `scenario`.
    fn new(table: &[u8], scenario: Option<&str>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("t.bin"), table).unwrap();
        if let Some(text) = scenario {
            fs::write(dir.path().join("s.toml"), text).unwrap();
        }
        fs::create_dir(dir.path().join("out")).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.path().join(name).to_str().unwrap().to_owned()
    }

    /// A run of one period into `out/x`.
    fn args(&self) -> Args {
        let scenario = self.path("s.toml");
        Args {
            table: self.path("t.bin"),
            scenario: Path::new(&scenario).exists().then_some(scenario),
            periods: 1,
            out: self.path("out/x"),
        }
    }

    /// The names in `out`, sorted.
    fn files(&self) -> Vec<String> {
        let names = fs::read_dir(self.path("out")).unwrap();
        let names = names.map(|e| e.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }

    /// The line of the refusal of `args`, which leaves nothing in `out` but `there` and prints nothing.
    fn refusal(&self, args: &Args, there: &[&str]) -> String {
        let mut out = Vec::new();
        let line = run(args, &mut out).expect_err("a refusal");
        assert_eq!(out, b"", "{line}");
        assert_eq!(self.files(), there, "{line}");
        assert!(!line.contains(char::is_control), "{line}");
        line
    }
}

/// Checks that the table `bytes` is refused with `line`.
fn refused(bytes: &[u8], line: &str) {
    let bench = Bench::new(bytes, None);
    assert_eq!(bench.refusal(&bench.args(), &[]), line);
}

/// [`mixed`] at 100 Mb/s with `bytes` from offset `at` on, and with its CRC-32 made anew.
fn written(at: usize, bytes: &[u8]) -> Vec<u8> {
    let mut b = mixed().table(100);
    b[at..at + bytes.len()].copy_from_slice(bytes);
    let crc = table_crc(&b);
    b[H_CRC..H_CRC + 4].copy_from_slice(&crc.to_be_bytes());
    b
}

#[test]
fn a_file_that_cannot_be_read_as_a_table_is_refused() {
    refused(b"", "table: not a configuration table");
    refused(
        &written(H_VERSION, &[0, 5]),
        "table: format version 5, expected 6",
    );
    let whole = mixed().table(100);
    refused(
        &whole[..whole.len() - 1],
        "table: its records run past the end of the file",
    );
}

#[test]
fn a_departure_from_the_form_is_refused_with_its_record() {
    let mut crc = mixed().table(100);
    let right = table_crc(&crc);
    crc[H_CRC..H_CRC + 4].copy_from_slice(&(right ^ 1).to_be_bytes());
    let line = format!("table: crc32 0x{:08x}, computed 0x{right:08x}", right ^ 1);
    refused(&crc, &line);

    let len = mixed().table(100).len();
    let size = u32::try_from(len).unwrap() + 8;
    refused(
        &written(H_TOTAL_SIZE, &size.to_be_bytes()),
        &format!(
            "table: total_size {size}, but the records take {len} bytes and the file has {len}"
        ),
    );
    refused(
        &written(H_HEADER_SIZE, &[0, 65]),
        "table: header_size 65, expected 64",
    );
    refused(
        &written(H_VL_OFF, &[0, 0, 0, 60]),
        "table: vl_off 60 and port_off 112 are not where the records have to begin",
    );
    refused(&written(27, &[1]), "table: reserved byte 27 is not 0");
    refused(
        &written(HEADER_LEN + VL_LEN + V_LMAX, &[0, 63]),
        "table: VL record 1: lmax 63 is not allowed",
    );
    refused(
        &written(PORTS + P_VL, &[0, 3]),
        "table: port record 0: vl_index 3 names no VL record",
    );
    refused(
        &written(PORTS + PORT_LEN + P_NAME, b" "),
        "table: port record 1: its name is not 1 to 31 printable characters, then bytes 0",
    );
    refused(
        &written(ENTRIES + E_TIME, &128_000u32.to_be_bytes()),
        "table: schedule entry 0: time 128000 us is not in the period",
    );
}

/// [`mixed`] at 100 Mb/s after `edit`.
fn edited(edit: impl FnOnce(&mut Records)) -> Vec<u8> {
    let mut records = mixed();
    edit(&mut records);
    records.table(100)
}

#[test]
fn a_broken_rule_is_refused_with_its_record() {
    type Edit = fn(&mut Records);
    let cases: [(Edit, &str); 11] = [
        (
            |r| r.vls[2].vl_id = 33,
            "VL record 2: its vl_id is that of VL record 0",
        ),
        (
            |r| {
                r.ports[4].dir = DIR_RX;
                r.ports[4].src_udp = 0;
            },
            "port record 4: its direction is not that of its VL record 1",
        ),
        (
            |r| r.ports[0].max_msg = 82,
            "port record 0: max_msg 82 of a sampling port, one frame of its VL holds 81",
        ),
        (
            |r| r.ports[1].partition = 6,
            "port record 1: partition 6, but src_partition of its VL is 5",
        ),
        (
            |r| r.ports[1].sub_vl = 2,
            "port record 1: sub_vl 2, but sub_vl_count of its VL is 2",
        ),
        (
            |r| r.ports[3] = tx_port("AGAIN", 0, 3003, 20),
            "port record 3: the VL, source UDP port and destination of port record 2",
        ),
        (
            |r| {
                r.ports.pop();
            },
            "VL record 2: a transmit VL without a transmit port",
        ),
        (
            |r| {
                let port = &mut r.ports[5];
                (port.mode, port.dst_udp, port.dst_kind) = (MODE_SAP, 0, 0);
            },
            "port record 5: a transmit SAP port",
        ),
        (
            |r| r.entries[1].time_us = 0,
            "schedule entry 1: time 0 us is not above 0 us of the entry before it",
        ),
        (
            |r| {
                r.entries.pop();
            },
            "VL record 0: 15 TX entries, expected 16",
        ),
        (
            |r| r.entries[0].time_us = 1,
            "schedule entry 3: 7999 us after the entry before it of its VL, less than the BAG of 8000 us",
        ),
    ];
    for (edit, line) in cases {
        refused(&edited(edit), &format!("table: {line}"));
    }
    // a receive VL that an entry sends on
    let kind = RuleKind::EntryNotTransmit(4);
    let place = scope_decode::table::TablePlace::Entry(7);
    assert_eq!(
        words::broken_rule(&scope_decode::rules::RuleDiagnostic { place, kind }),
        "table: schedule entry 7: sends on VL record 4, which is no transmit VL"
    );
}

#[test]
fn entries_that_overlap_on_the_wire_are_refused() {
    let table = edited(|r| {
        let last = r.vls.len() - 1;
        r.entries.retain(|e| usize::from(e.vl) != last);
        r.send(2, 1);
    });
    refused(
        &table,
        "table: network B: frame 0 of VL 33 at 0 ns is still on the wire when the next one starts, \
         frame 0 of VL 291 at 1000 ns",
    );
}

#[test]
fn a_table_that_sends_nothing_is_refused() {
    let receives = Records {
        vls: vec![scope_decode::table::VlDef {
            dir: DIR_RX,
            sub_vl_count: 0,
            src_partition: 0,
            rx_slots: 1,
            integrity: 1,
            redundancy: 2,
            ..tx_vl(40, 256)
        }],
        ports: Vec::new(),
        entries: vec![scope_decode::table::Entry {
            time_us: 0,
            vl: scope_decode::table::NO_VL,
            action: scope_decode::table::ACT_RX,
        }],
    };
    refused(&receives.table(100), "table: no transmit VL");
}

#[test]
fn a_scenario_that_does_not_fit_is_refused() {
    let cases = [
        ("format = ", "scenario: line 1: "),
        ("", "scenario: format is missing"),
        (
            "net = \"A\"\nvl = 99\nnth = 0",
            "scenario: change 1: VL 99 is no transmit VL of the table",
        ),
        ("net = \"B\"\nvl = 34\nnth = 0", "scenario: change 1: "),
        (
            "net = \"A\"\nvl = 33\nnth = 16",
            "scenario: change 1: network A has no frame 16 of VL 33",
        ),
    ];
    for (text, begin) in cases {
        let drop = format!("format = 1\n[[change]]\nkind = \"drop\"\n{text}\n");
        let text = if text.starts_with("net") { &drop } else { text };
        let bench = Bench::new(&mixed().table(100), Some(text));
        let line = bench.refusal(&bench.args(), &[]);
        assert!(line.starts_with(begin), "{line}");
    }
}

#[test]
fn inputs_that_are_not_there_are_refused() {
    let bench = Bench::new(&mixed().table(100), None);
    let none = bench.path("none");
    let args = Args {
        table: none.clone(),
        ..bench.args()
    };
    let line = bench.refusal(&args, &[]);
    assert!(line.starts_with(&format!("table {none}: ")), "{line}");
    let args = Args {
        scenario: Some(none.clone()),
        ..bench.args()
    };
    let line = bench.refusal(&args, &[]);
    assert!(line.starts_with(&format!("scenario {none}: ")), "{line}");
    let args = Args {
        out: format!("{none}/x"),
        ..bench.args()
    };
    let line = bench.refusal(&args, &[]);
    let first = format!("{none}/x-A.traffic.pcapng: ");
    assert!(line.starts_with(&first), "{line}");
}

#[test]
fn a_file_that_exists_is_refused_and_kept() {
    for name in ["x-A.traffic.pcapng", "x-B.traffic.pcapng", "x.changes.txt"] {
        let bench = Bench::new(&mixed().table(100), None);
        let path = bench.path(&format!("out/{name}"));
        fs::write(&path, "mine").unwrap();
        let line = bench.refusal(&bench.args(), &[name]);
        assert_eq!(line, format!("{path}: exists already"));
        assert_eq!(fs::read(&path).unwrap(), b"mine");
    }
}

#[test]
fn the_files_hold_the_frames_in_the_order_of_their_times_with_the_wrong_fcs_marked() {
    let scenario = "format = 1\n[[change]]\nkind = \"fcs_bad\"\nnet = \"both\"\nvl = 33\nnth = 3\n";
    let bytes = mixed().table(100);
    let bench = Bench::new(&bytes, Some(scenario));
    run(&bench.args(), &mut Vec::new()).unwrap();
    let changes = Changes::read(scenario.as_bytes()).unwrap();
    let planned = generate(&judged(&bytes).unwrap(), 1, Some(&changes)).unwrap();
    // in a period 16 frames of VL 33 on both, 8 of VL 34 on A and 4 of VL 291 on B
    for (net, count) in [(Net::A, 24), (Net::B, 20)] {
        let file = fs::read(bench.path(&format!("out/x-{}.traffic.pcapng", net.name()))).unwrap();
        let frames = traffic::read(&file).unwrap().frames;
        assert_eq!(frames.len(), count);
        assert!(frames.is_sorted_by(|a, b| a.t_ns < b.t_ns));
        let marked: Vec<_> = frames.iter().filter(|f| f.bad_fcs).collect();
        assert_eq!((marked.len(), marked[0].t_ns), (1, 24_000_000));
        let of_net = planned.planned.iter().filter(|p| p.net == net);
        let want: Vec<_> = of_net.map(|p| (p.t_ns, &p.bytes, p.bad_fcs)).collect();
        let held = frames.iter();
        let held: Vec<_> = held
            .map(|f| (f.t_ns.cast_signed(), &f.bytes, f.bad_fcs))
            .collect();
        assert_eq!(held, want);
    }
}

/// [`mixed`] with its VL 291 alone, which is sent on B.
fn only_b() -> Vec<u8> {
    let mut r = Records {
        vls: vec![tx_vl(291, 1518)],
        ports: vec![tx_port("ONLY_B", 0, 3006, 8192)],
        entries: Vec::new(),
    };
    r.vls[0].networks = NETWORK_B;
    r.send(0, 0);
    r.table(100)
}

#[test]
fn a_network_without_a_transmit_vl_has_no_file_and_no_line() {
    let bench = Bench::new(&only_b(), None);
    let mut out = Vec::new();
    run(&bench.args(), &mut out).unwrap();
    assert_eq!(bench.files(), ["x-B.traffic.pcapng", "x.changes.txt"]);
    let out = String::from_utf8(out).unwrap();
    let roles: Vec<&str> = out.lines().filter_map(|l| l.split(' ').next()).collect();
    assert_eq!(roles, ["tool", "table", "scenario", "traffic-B", "changes"]);

    // a file of another run in its place would pass for one of this run
    let bench = Bench::new(&only_b(), None);
    let old = bench.path("out/x-A.traffic.pcapng");
    fs::write(&old, "mine").unwrap();
    let line = bench.refusal(&bench.args(), &["x-A.traffic.pcapng"]);
    assert_eq!(line, format!("{old}: exists already"));
}

#[test]
fn a_network_whose_frames_are_all_left_out_has_a_file_without_a_frame() {
    let drop = "format = 1\n[[change]]\nkind = \"drop\"\nnet = \"B\"\nvl = 291\nnth = 0\ncount = \"rest\"\n";
    let bench = Bench::new(&only_b(), Some(drop));
    run(&bench.args(), &mut Vec::new()).unwrap();
    let file = fs::read(bench.path("out/x-B.traffic.pcapng")).unwrap();
    let traffic = traffic::read(&file).unwrap();
    assert_eq!((traffic.net, traffic.frames.len()), (Net::B, 0));
}

/// An output that is closed.
struct Closed;

impl Write for Closed {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn an_output_that_cannot_be_written_leaves_no_file() {
    let bench = Bench::new(&mixed().table(100), None);
    let line = run(&bench.args(), &mut Closed).unwrap_err();
    assert!(line.starts_with("standard output: "), "{line}");
    assert_eq!(bench.files(), [""; 0]);
}
