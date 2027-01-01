// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `info` and `pack` on the recordings of a capture as they lie in its folder.

use scope_core::frame::{SRC_NET_AT, SRC_NET_B};
use scope_core::model::Net;
use softes664_capture_agent::pcapng::{
    Packet, Section, Totals, enhanced_packet, first_blocks, statistics,
};

use scope_core::judgement::Dictionary;
use sha2::{Digest, Sha256};

use super::*;

/// The recording of `net` with the first 60 frames of the sample. The link of B was lost once before
/// the 31st, which is not there, and once after the last frame, with 3 damaged frames.
fn recording_of(net: Net) -> Vec<u8> {
    let sample = scope_file::pcap::read(&fs::read(data().join("tx_100.pcap")).unwrap()).unwrap();
    let ch = sample.channel;
    let lossy = net == Net::B;
    let mut file = first_blocks(&Section {
        interface: if lossy { "cap1" } else { "cap0" },
        card: "8086:1521",
        system: "Linux 7.0",
        set_up: "softes664-capture/1 card=8086:1521 mode=adapter stamp_acc_ns=1 timebase_ppb=2 \
                 evidence=T agent=0 config_sha256=0",
    })
    .unwrap();
    let frames = ch.stamps.iter().zip(&ch.ranges).take(60).enumerate();
    for (i, (&stamp, range)) in frames.filter(|(i, _)| !lossy || *i != 30) {
        let mut frame = ch.data[range.clone()].to_vec();
        if lossy {
            frame[SRC_NET_AT] = SRC_NET_B;
        }
        let packet = Packet {
            number: 1,
            stamp_ns: stamp.try_into().unwrap(),
            tag: None,
            data: &frame,
            losses: u32::from(lossy && i == 31),
        };
        enhanced_packet(&packet, &mut file).unwrap();
    }
    let (losses, damaged) = if lossy { (2, 3) } else { (0, 0) };
    let totals = Totals {
        stamp_ns: 1,
        card_drops: 0,
        socket_drops: 0,
        losses,
        damaged,
    };
    file.extend(statistics(&totals).unwrap());
    file
}

/// The capture `run` in the folder `name`: the recordings of A and B, the note and the table. Gives
/// the paths of the recordings, that of B with `end` after its name.
fn capture(name: &str, end: &str) -> [PathBuf; 2] {
    let dir = tempdir(name);
    let a = dir.join("run-A.pcapng");
    let b = dir.join(format!("run-B.pcapng{end}"));
    fs::write(&a, recording_of(Net::A)).unwrap();
    fs::write(&b, recording_of(Net::B)).unwrap();
    let note = test_data::note(&[(Net::A, "cap0"), (Net::B, "cap1")]);
    fs::write(dir.join("run.capture.json"), note).unwrap();
    fs::copy(data().join("tx_100.table.bin"), dir.join("run.table.bin")).unwrap();
    [a, b]
}

/// What `info` with `args` prints for `path`, whose name is replaced by `FILE`.
fn info(path: &Path, args: &[&str]) -> String {
    let out = scope().arg("info").arg(path).args(args).output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{args:?}: {err}");
    let text = String::from_utf8(out.stdout).unwrap();
    text.replace(path.to_str().unwrap(), "FILE")
}

#[test]
fn info_says_the_same_of_either_recording() {
    let [a, b] = capture("recording_info", "");
    for args in [
        &[][..],
        &["--json"],
        &["--find", "vl 17"],
        &["--find", "vl 17", "--json"],
    ] {
        let text = info(&a, args);
        assert_eq!(text, info(&b, args), "{args:?}");
        assert!(!text.is_empty(), "{args:?}");
    }
    let text = info(&a, &[]);
    for line in [
        "file: FILE\n",
        "end system: es-1\n",
        "drops: A 0, B 0\n",
        "link lost: A 0, B 2 (3 damaged frames)\n",
        "channel A (cap0): 60 frames\n",
        "channel B (cap1): 59 frames\n",
    ] {
        assert!(text.contains(line), "{line:?} not in {text}");
    }
    let json: serde_json::Value = serde_json::from_str(&info(&a, &["--json"])).unwrap();
    assert_eq!(
        json["drops"],
        serde_json::json!([
            {"iface": "cap0", "net": "A", "frames": 60, "drops": 0, "link_losses": 0, "damaged": 0},
            {"iface": "cap1", "net": "B", "frames": 59, "drops": 0, "link_losses": 2, "damaged": 3}
        ])
    );
    assert_eq!(
        json["facts"],
        serde_json::json!([
            {"key": "link_lost", "net": "B", "text": "link lost 2 times"},
            {"key": "clocks_apart", "net": null, "text": "clocks of A and B not aligned"},
        ])
    );
}

/// The counts of a recording that was set aside are not known; those of the other one are said.
#[test]
fn info_says_the_counts_of_the_port_that_has_them() {
    for path in capture("recording_info_failed", ".failed") {
        let text = info(&path, &[]);
        assert!(text.contains("drops: A 0, B unknown\n"), "{text}");
        assert!(text.contains("link lost: A 0, B unknown\n"), "{text}");
        let json: serde_json::Value = serde_json::from_str(&info(&path, &["--json"])).unwrap();
        let b = &json["drops"][1];
        assert_eq!(b["net"], "B");
        for count in ["drops", "link_losses", "damaged"] {
            assert!(b[count].is_null(), "{count}: {b}");
        }
    }
}

/// The recording of B is not here: the note names B, so nobody takes A for the whole capture.
#[test]
fn info_names_the_channel_whose_recording_is_missing() {
    let [a, b] = capture("recording_info_missing", "");
    fs::remove_file(b).unwrap();
    let text = info(&a, &[]);
    for line in ["drops: A 0, B unknown\n", "link lost: A 0, B unknown\n"] {
        assert!(text.contains(line), "{line:?} not in {text}");
    }
    let json: serde_json::Value = serde_json::from_str(&info(&a, &["--json"])).unwrap();
    let missing = serde_json::json!(
        {"iface": "cap1", "net": "B", "frames": null, "drops": null, "link_losses": null, "damaged": null}
    );
    assert_eq!(json["drops"][1], missing);
    assert_eq!(json["channels"].as_array().unwrap().len(), 1);
}

/// A result of the form `form` on the files `inputs` (role and path) with the lines `lines` after the
/// sums and the version of the analyzer.
fn result(form: u32, inputs: &[(&str, &Path)], lines: &str) -> String {
    let mut text = format!(
        "softes664-result/{form} reasons={}\n",
        Dictionary::embedded().version()
    );
    for (role, path) in inputs {
        write!(text, "sha256 {role} ").unwrap();
        for byte in Sha256::digest(fs::read(path).unwrap()) {
            write!(text, "{byte:02x}").unwrap();
        }
        text.push('\n');
    }
    text + "tool 0.5.0\n" + lines
}

const FAILED: &str = "placement fits=no\n\
    reason failure IPV4-005 TOR-TXCAP-033 frame 3 found=64 expected=1\n\
    reason failure IPV4-005 TOR-TXCAP-033 frame 4 found=64 expected=1\n\
    reason not-judged TIME-008 TOR-TXCAP-110 run frames=59 least=112\n\
    FAIL\n";
const PASSED: &str = "placement fits=yes\npart frames=0 openings=1\n\
    section frames=0 rate_ppb=0.00 spread_ns=0\nPASS\n";
const NO_VERDICT: &str = "placement fits=none\n\
    reason not-judged TIME-008 TOR-TXCAP-110 run frames=59 least=112\n\
    ERROR no stretch of frames without a pause covers two periods\n";
const DEFECT: &str = "reason input-error CAP-016 TOR-TXCAP-004 file capture\n\
    ERROR capture without its closing statistics block\n";
const COPIES_FAILED: &str = "reason failure DUAL-002 TOR-TXCAP-121 frame A 31 number=1\nFAIL\n";

/// What `info` says of the results beside the capture of `a`: the lines of the text and the JSON list.
#[track_caller]
fn results(a: &Path) -> (Vec<String>, serde_json::Value) {
    let text = info(a, &[]);
    let lines = text.lines().filter(|l| l.starts_with("result "));
    let json: serde_json::Value = serde_json::from_str(&info(a, &["--json"])).unwrap();
    (lines.map(str::to_owned).collect(), json["results"].clone())
}

/// `info` ends with status 0 at a FAIL and without a verdict too: [`info`] asserts it.
#[test]
fn info_repeats_the_verdicts_of_the_results_beside_the_recordings() {
    let [a, b] = capture("recording_results", "");
    let table = a.with_file_name("run.table.bin");
    let of = |net: &str, form, capture: &Path, lines: &str| {
        let lines = format!("option net={net}\n{lines}");
        let text = result(form, &[("table", &table), ("capture", capture)], &lines);
        fs::write(a.with_file_name(format!("run-{net}.result.txt")), text).unwrap();
    };
    assert_eq!(results(&a), (Vec::new(), serde_json::json!([])));

    of("A", 1, &a, FAILED);
    of("B", 1, &b, PASSED);
    let both: [(&str, &Path); 3] = [("table", &table), ("capture-a", &a), ("capture-b", &b)];
    let copies = result(1, &both, COPIES_FAILED);
    fs::write(a.with_file_name("run-AB.result.txt"), copies).unwrap();
    let (lines, json) = results(&a);
    assert_eq!(
        lines,
        [
            "result A: FAIL, 2 faults, 1 check not made (run-A.result.txt)",
            "result B: PASS (run-B.result.txt)",
            "result AB: FAIL, 1 fault (run-AB.result.txt)",
        ]
    );
    assert_eq!(
        json,
        serde_json::json!([
            {"net": "A", "verdict": "FAIL", "error": null, "faults": 2, "checks_not_made": 1,
                "file": "run-A.result.txt"},
            {"net": "B", "verdict": "PASS", "error": null, "faults": 0, "checks_not_made": 0,
                "file": "run-B.result.txt"},
            {"net": "AB", "verdict": "FAIL", "error": null, "faults": 1, "checks_not_made": 0,
                "file": "run-AB.result.txt"},
        ])
    );

    // no verdict, a defect of a file, and a form that is not known
    of("A", 1, &a, NO_VERDICT);
    of("B", 1, &b, DEFECT);
    let newer = result(2, &both, COPIES_FAILED);
    fs::write(a.with_file_name("run-AB.result.txt"), newer).unwrap();
    let (lines, json) = results(&a);
    let (short, cut) = (
        "no stretch of frames without a pause covers two periods",
        "capture without its closing statistics block",
    );
    assert_eq!(
        lines,
        [
            format!("result A: no verdict, ERROR {short} (run-A.result.txt)"),
            format!("result B: file cannot be used, ERROR {cut} (run-B.result.txt)"),
            "result AB: FAIL, details not shown, written by a newer analyzer (run-AB.result.txt)"
                .to_owned(),
        ]
    );
    assert_eq!(
        json,
        serde_json::json!([
            {"net": "A", "verdict": "ERROR", "error": short, "faults": 0, "checks_not_made": 1,
                "file": "run-A.result.txt"},
            {"net": "B", "verdict": "ERROR", "error": cut, "faults": 0, "checks_not_made": 0,
                "file": "run-B.result.txt"},
            {"net": "AB", "verdict": "FAIL", "error": null, "faults": null,
                "checks_not_made": null, "file": "run-AB.result.txt"},
        ])
    );
}

/// A result of other files, one that is cut off, and one beside a file that is no recording.
#[test]
fn info_has_no_line_for_a_result_that_is_not_of_the_files() {
    let [a, b] = capture("recording_results_foreign", "");
    let table = a.with_file_name("run.table.bin");
    let of_a = |capture: &Path| {
        let lines = format!("option net=A\n{PASSED}");
        result(1, &[("table", &table), ("capture", capture)], &lines)
    };
    let beside = a.with_file_name("run-A.result.txt");
    let whole = of_a(&a);
    for text in [&of_a(&b), &whole[..whole.len() - 1], "no result"] {
        fs::write(&beside, text).unwrap();
        assert_eq!(results(&a), (Vec::new(), serde_json::json!([])), "{text}");
    }
    fs::write(&beside, whole).unwrap();
    assert_eq!(results(&a).0, ["result A: PASS (run-A.result.txt)"]);
    let old = a.with_file_name("run.scope.pcapng");
    fs::copy(data().join("sabre_tx100.scope.pcapng"), &old).unwrap();
    assert_eq!(results(&old), (Vec::new(), serde_json::json!([])));
}

/// `args` end with status 1, nothing on stdout and one line with `why` on stderr.
#[track_caller]
fn refused(args: &[&std::ffi::OsStr], why: &str) {
    let out = scope().args(args).output().unwrap();
    let err = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    assert!(err.contains(why), "{err}");
    assert_eq!(err.lines().count(), 1, "{err}");
}

#[test]
fn pack_refuses_a_recording_and_writes_nothing() {
    let [a, _] = capture("recording_pack", "");
    let files = || fs::read_dir(a.parent().unwrap()).unwrap().count();
    let before = files();
    let why = "run-A.pcapng is a recording; open it with softes664-scope view";
    refused(&["pack".as_ref(), a.as_os_str()], why);
    assert_eq!(files(), before);
}

#[test]
fn a_note_that_is_no_json_is_named() {
    let [a, b] = capture("recording_note", "");
    fs::write(a.with_file_name("run.capture.json"), "no note").unwrap();
    for path in [&a, &b] {
        refused(&["info".as_ref(), path.as_os_str()], "run.capture.json: ");
    }
}
