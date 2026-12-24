// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `pack` and `info`: the summary of the trio and of packed files, warnings, other traffic,
//! and the drops and the A/B skew of our own capture file.

use scope_core::frame::{SRC_NET_AT, SRC_NET_B};
use scope_core::model::{LbSource, Meta, Net};
use scope_file::blocks::{self, ClockOffsets, Stats};
use scope_file::pcapng::{self, Writer};

use super::*;

/// A scratch directory with a copy of the `tx_100` trio; returns the copied `.pcap`.
fn trio(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli")
        .join(name);
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    for e in ["pcap", "table.bin", "console.log"] {
        fs::copy(
            data().join(format!("tx_100.{e}")),
            d.join(format!("tx_100.{e}")),
        )
        .unwrap();
    }
    d.join("tx_100.pcap")
}

/// The `info` summary of `tx_100` (values of `tx_100.reference.json`; the offset is the first
/// frame's stamp minus its lateness, 1570 ns).
fn tx100_summary(path: &Path, end_system: &str) -> String {
    format!(
        "\
file: {}
end system: {end_system}
speed: 100 Mb/s
timer: 3000 ticks/ms
periods: 40
allowed jitter: A 196960 ns, B 40000 ns
Lb (board): A 195000 ns, B 38000 ns
late_max (board): A 9666 ns, B 0 ns
channel A (pcap): 2240 frames
  fit: entry 0, offset 1796919295070272702 ns, drift −0.16 ppm, spread 1570 ns
  VL 17: 640 frames, 640 slots, BAG 8 ms, Lmax 128
  VL 18: 320 frames, 320 slots, BAG 16 ms, Lmax 256
  VL 19: 1280 frames, 1280 slots, BAG 4 ms, Lmax 1518
warnings: 1
  lost frames unknown: the file has no counts: 1
",
        path.display()
    )
}

#[test]
fn pack_then_info_prints_the_summary() {
    let pcap = trio("pack_info");
    let out = pcap.with_file_name("tx_100.scope.pcapng");
    scope()
        .arg("pack")
        .arg(&pcap)
        .assert()
        .success()
        .stdout(predicate::str::contains("tx_100.scope.pcapng"))
        .stdout(predicate::str::contains("2240 frames"));
    scope()
        .arg("info")
        .arg(&out)
        .assert()
        .success()
        .stdout(tx100_summary(&out, "-"));
}

#[test]
fn info_on_the_trio_prints_the_same_summary() {
    let pcap = data().join("tx_100.pcap");
    scope()
        .arg("info")
        .arg(&pcap)
        .assert()
        .success()
        .stdout(tx100_summary(&pcap, "-"));
}

#[test]
fn pack_with_end_system_and_output_name() {
    let pcap = trio("end-system");
    let out = pcap.with_file_name("run1.scope.pcapng");
    scope()
        .arg("pack")
        .arg(&pcap)
        .args(["--end-system", "es-2", "-o"])
        .arg(&out)
        .assert()
        .success();
    scope()
        .arg("info")
        .arg(&out)
        .assert()
        .success()
        .stdout(tx100_summary(&out, "es-2"));
}

#[test]
fn pack_has_no_board_flag() {
    let pcap = trio("board");
    scope()
        .arg("pack")
        .arg(&pcap)
        .args(["--board", "es-2"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--board"));
    assert!(!pcap.with_file_name("tx_100.scope.pcapng").exists());
}

#[test]
fn pack_with_table_and_log_given() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cli/given");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let pcap = dir.join("run.pcap");
    fs::copy(data().join("tx_100.pcap"), &pcap).unwrap();
    scope()
        .arg("pack")
        .arg(&pcap)
        .arg("--table")
        .arg(data().join("tx_100.table.bin"))
        .arg("--log")
        .arg(data().join("tx_100.console.log"))
        .assert()
        .success();
    let out = dir.join("run.scope.pcapng");
    scope()
        .arg("info")
        .arg(&out)
        .assert()
        .success()
        .stdout(tx100_summary(&out, "-"));
}

#[test]
fn pack_refuses_an_existing_output_without_force() {
    let pcap = trio("force");
    let out = pcap.with_file_name("tx_100.scope.pcapng");
    fs::write(&out, b"keep me").unwrap();
    scope()
        .arg("pack")
        .arg(&pcap)
        .assert()
        .code(1)
        .stderr(predicate::str::contains("tx_100.scope.pcapng"))
        .stderr(predicate::str::contains("--force"));
    assert_eq!(fs::read(&out).unwrap(), b"keep me");
    scope()
        .arg("pack")
        .arg(&pcap)
        .arg("--force")
        .assert()
        .success();
    scope()
        .arg("info")
        .arg(&out)
        .assert()
        .success()
        .stdout(tx100_summary(&out, "-"));
}

#[test]
fn pack_and_info_with_a_wrong_table_version_warn_naming_the_file() {
    // a bad table does not stop the frames: warned, packed as it is, shown without slots
    let pcap = trio("bad_table");
    let table = pcap.with_file_name("tx_100.table.bin");
    let mut t = fs::read(&table).unwrap();
    t[5] = 3;
    fs::write(&table, t).unwrap();
    scope()
        .arg("info")
        .arg(&pcap)
        .assert()
        .success()
        .stdout(predicate::str::contains("channel A (pcap): 2240 frames"))
        .stdout(predicate::str::contains(
            "table unusable: table format version 3, expected 5: 1",
        ))
        .stdout(predicate::str::contains("tx_100.table.bin)"));
    scope()
        .arg("pack")
        .arg(&pcap)
        .assert()
        .success()
        .stderr(predicate::str::contains("tx_100.table.bin"))
        .stderr(predicate::str::contains("version 3"));
    let out = pcap.with_file_name("tx_100.scope.pcapng");
    scope()
        .arg("info")
        .arg(&out)
        .assert()
        .success()
        .stdout(predicate::str::contains("channel A (pcap): 2240 frames"))
        .stdout(predicate::str::contains("version 3"))
        .stdout(predicate::str::contains("tx_100.scope.pcapng)"));
}

/// The `info` summary of `tx_100`'s frames with its table and no console log.
fn no_console_summary(path: &Path) -> String {
    format!(
        "\
file: {}
end system: -
speed: 100 Mb/s
timer: -
periods: -
allowed jitter: A 196960 ns, B 40000 ns
Lb (board): -
late_max (board): -
channel A (pcap): 2240 frames
  fit: entry 0, offset 1796919295070272702 ns, drift −0.16 ppm, spread 1570 ns
  VL 17: 640 frames, 640 slots, BAG 8 ms, Lmax 128
  VL 18: 320 frames, 320 slots, BAG 16 ms, Lmax 256
  VL 19: 1280 frames, 1280 slots, BAG 4 ms, Lmax 1518
warnings: 2
  no console log: 1
  lost frames unknown: the file has no counts: 1
",
        path.display()
    )
}

/// `tx_100`'s frames as another program saves them in a pcapng, `run.pcapng` in the empty folder
/// `name`, with `extra` after the section header.
fn plain_pcapng(name: &str, extra: &[u8]) -> PathBuf {
    let src = scope_file::trio::read(&data().join("tx_100.pcap"), None, None).unwrap();
    let file = src.write_to(Vec::new()).unwrap();
    let word = |p: usize| u32::from_le_bytes(file[p..p + 4].try_into().unwrap());
    let mut pos = word(4) as usize;
    let mut plain = [&file[..pos], extra].concat();
    while pos < file.len() {
        let end = pos + word(pos + 4) as usize;
        if word(pos) != blocks::BLOCK_TYPE {
            plain.extend_from_slice(&file[pos..end]);
        }
        pos = end;
    }
    let path = tempdir(name).join("run.pcapng");
    fs::write(&path, plain).unwrap();
    path
}

/// `pack CAPTURE --table (tx_100's) -o OUT`.
fn pack_with_table(capture: &Path, out: &Path) -> assert_cmd::assert::Assert {
    scope()
        .arg("pack")
        .arg(capture)
        .arg("--table")
        .arg(data().join("tx_100.table.bin"))
        .arg("-o")
        .arg(out)
        .assert()
}

/// `info FILE` prints the summary without a console log.
#[track_caller]
fn assert_no_console_summary(file: &Path) {
    let out = scope().arg("info").arg(file).assert().success();
    out.stdout(no_console_summary(file));
}

#[test]
fn pack_takes_a_pcapng_of_another_program() {
    let pcapng = plain_pcapng("plain_pcapng", &[]);
    let out = pcapng.with_file_name("out.scope.pcapng");
    pack_with_table(&pcapng, &out)
        .success()
        .stderr(
            "softes664-scope pack: warning: no console log\n\
             softes664-scope pack: warning: lost frames unknown: the file has no counts\n",
        )
        .stdout(predicate::str::ends_with(": 2240 frames\n"));
    assert_no_console_summary(&out);
}

#[test]
fn pack_or_a_table_beside_the_pcap_give_the_slots_without_a_console_log() {
    let pcap = tempdir("pcap_and_table").join("run.pcap");
    fs::copy(data().join("tx_100.pcap"), &pcap).unwrap();
    let out = pcap.with_file_name("run.scope.pcapng");
    pack_with_table(&pcap, &out).success();
    assert_no_console_summary(&out);
    let beside = pcap.with_file_name("run.table.bin");
    fs::copy(data().join("tx_100.table.bin"), beside).unwrap();
    assert_no_console_summary(&pcap);
}

#[test]
fn pack_view_and_info_refuse_frames_in_other_blocks() {
    for block_type in [pcapng::PB, pcapng::SPB] {
        let block = blocks::wrap(block_type, &[0; 24]);
        let path = plain_pcapng("pack_other_blocks", &block);
        let out = path.with_file_name("out.scope.pcapng");
        let text = format!(
            "{}: frames in a block type that is not read ({block_type}); save the capture as pcap\n",
            path.display()
        );
        pack_with_table(&path, &out)
            .code(1)
            .stdout("")
            .stderr(format!("softes664-scope pack: {text}"));
        assert!(!out.exists());
        let commands: &[&str] = if cfg!(feature = "gui") {
            &["info", "view"]
        } else {
            &["info"]
        };
        for command in commands {
            scope()
                .arg(command)
                .arg(&path)
                .assert()
                .code(1)
                .stdout("")
                .stderr(predicate::str::ends_with(text.as_str()));
        }
    }
}

/// The blocks that make a file ours are the reader's (`tests/roundtrip.rs` of `scope-file`).
#[test]
fn pack_refuses_our_own_files() {
    let meta = blocks::meta_tlvs(&Meta::default(), &[]);
    let path = plain_pcapng("pack_ours", &blocks::block(blocks::KIND_META, &meta));
    let out = path.with_file_name("out.scope.pcapng");
    pack_with_table(&path, &out)
        .code(1)
        .stdout("")
        .stderr(format!(
            "softes664-scope pack: {} is a capture file already\n",
            path.display()
        ));
    assert!(!out.exists());
}

#[test]
fn info_lists_the_warnings() {
    let pcap = trio("warnings");
    fs::remove_file(pcap.with_file_name("tx_100.console.log")).unwrap();
    scope()
        .arg("info")
        .arg(&pcap)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "allowed jitter: A 196960 ns, B 40000 ns\nLb (board): -\nlate_max (board): -\n",
        ))
        .stdout(predicate::str::contains(
            "warnings: 2\n  no console log: 1\n  \
             lost frames unknown: the file has no counts: 1\n",
        ));
}

#[test]
fn info_counts_the_other_traffic_of_the_bench_capture() {
    // sabre_tx100: ARP and TFTP frames are other traffic, not unparsed
    scope()
        .arg("info")
        .arg(data().join("sabre_tx100.scope.pcapng"))
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "warnings: 79\n  other traffic: 79 (ARP 6, TFTP 73)\n",
        ))
        .stdout(predicate::str::contains("unparsed").not());
}

#[test]
fn info_on_a_missing_file_names_it() {
    scope()
        .args(["info", "absent.scope.pcapng"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("absent.scope.pcapng"));
}

#[test]
fn info_without_path_is_an_error() {
    scope().arg("info").assert().failure();
}

/// Our captured file: `tx_100`'s frames on interface `cap0` (A), an idle `port2` (B), and a
/// `stats` block with `drops` (empty: tag 2 absent).
fn captured(name: &str, drops: Vec<u64>) -> PathBuf {
    let src = scope_file::trio::read(&data().join("tx_100.pcap"), None, None).unwrap();
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli")
        .join(name);
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    let out = d.join("cap.scope.pcapng");
    let meta = Meta {
        from_trio: false,
        ..src.meta.clone()
    };
    let mut w = Writer::create(
        &out,
        &meta,
        &[Some(Net::A), Some(Net::B)],
        src.table_bytes.as_deref(),
    )
    .unwrap();
    w.add_interface("cap0").unwrap();
    w.add_interface("port2").unwrap();
    let ch = &src.channels[0];
    for (s, r) in ch.stamps.iter().zip(&ch.ranges) {
        w.write_frame(0, *s, &ch.data[r.clone()]).unwrap();
    }
    w.finish(&Stats {
        frames: vec![2240, 0],
        drops,
        stop_utc_ns: None,
        clocks: None,
    })
    .unwrap();
    out
}

#[test]
fn info_prints_the_drops_of_our_file() {
    let f = captured("drops5", vec![0, 5]);
    scope()
        .arg("info")
        .arg(&f)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "late_max (board): A 9666 ns, B 0 ns\ndrops: A 0, B 5\n",
        ))
        .stdout(predicate::str::contains("  dropped 5 frames: 1 (B)\n"));
}

#[test]
fn info_prints_no_drops_as_zero_without_a_warning() {
    let f = captured("drops0", vec![0, 0]);
    scope()
        .arg("info")
        .arg(&f)
        .assert()
        .success()
        .stdout(predicate::str::contains("\ndrops: A 0, B 0\n"))
        .stdout(predicate::str::contains("dropped").not());
}

#[test]
fn info_prints_unknown_drops_without_the_drops_tag() {
    let f = captured("drops_absent", Vec::new());
    scope()
        .arg("info")
        .arg(&f)
        .assert()
        .success()
        .stdout(predicate::str::contains("\ndrops: unknown\n"))
        .stdout(predicate::str::contains(
            "warnings: 1\n  lost frames unknown: the file has no counts: 1\n",
        ));
}

/// A file that holds an Lb typed in by hand: shown as such, and nothing is judged by it.
#[test]
fn info_shows_an_lb_typed_in_by_hand_as_manual() {
    let f = both_networks("manual_lb", Some(steady_clocks()), |_| Some(3_500));
    scope()
        .arg("info")
        .arg(&f)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "allowed jitter: A 196960 ns, B 196960 ns\n\
             Lb (manual): A 195000 ns, B 38000 ns\n\
             late_max (board): -\n",
        ));
}

/// B's port clock minus A's in the files of [`both_networks`], ns.
const AHEAD: i64 = 2_000_000;

/// The same offset of B's clock read at the start and at the stop, 200 ns either way.
fn steady_clocks() -> ClockOffsets {
    ClockOffsets {
        start: vec![0, AHEAD],
        stop: vec![0, AHEAD],
        error_ns: 200,
    }
}

/// A capture of both networks as the agent writes it, every VL sent on both: `tx_100`'s frames
/// on `port1` (A) and their copies on `port2` (B), whose clock is [`AHEAD`]. `delay` gives the
/// time from a frame, counted from 0, to its copy, ns; `None` for a copy that never came.
fn both_networks(
    name: &str,
    clocks: Option<ClockOffsets>,
    delay: impl Fn(usize) -> Option<i64>,
) -> PathBuf {
    let src = scope_file::trio::read(&data().join("tx_100.pcap"), None, None).unwrap();
    let meta = Meta {
        board: Some("synthetic".into()),
        lb_source: Some(LbSource::Manual),
        // what only a console log tells
        tpm: None,
        periods: None,
        late_max_a_ns: None,
        late_max_b_ns: None,
        from_trio: false,
        ..src.meta.clone()
    };
    let ch = &src.channels[0];
    // (time sent, interface, stamp, bytes), written in the order the frames were sent
    let mut frames: Vec<(i64, u32, i64, Vec<u8>)> = Vec::new();
    for (i, (&t, range)) in ch.stamps.iter().zip(&ch.ranges).enumerate() {
        let bytes = ch.data[range.clone()].to_vec();
        if let Some(d) = delay(i) {
            let mut copy = bytes.clone();
            copy[SRC_NET_AT] = SRC_NET_B;
            frames.push((t + d, 1, t + d + AHEAD, copy));
        }
        frames.push((t, 0, t, bytes));
    }
    frames.sort_by_key(|f| f.0);

    let out = tempdir(name).join("cap.scope.pcapng");
    let table = scope_file::synth::table_bytes();
    let nets = [Some(Net::A), Some(Net::B)];
    let mut w = Writer::create(&out, &meta, &nets, Some(&table)).unwrap();
    w.add_interface("port1").unwrap();
    w.add_interface("port2").unwrap();
    for (_, iface, stamp, bytes) in &frames {
        w.write_frame(*iface, *stamp, bytes).unwrap();
    }
    let stats = Stats {
        frames: w.frames().to_vec(),
        drops: vec![0, 0],
        stop_utc_ns: None,
        clocks,
    };
    w.finish(&stats).unwrap();
    out
}

/// The stdout of `info FILE ARGS`.
fn info(file: &Path, args: &[&str]) -> String {
    let out = scope().arg("info").arg(file).args(args).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// The stdout of `info --json FILE`, parsed.
fn info_json(file: &Path) -> serde_json::Value {
    serde_json::from_str(&info(file, &["--json"])).expect("info --json prints JSON")
}

/// The A/B skew of `file`: the text between the `drops:` line and the first channel, and
/// `copy_skew` of the JSON.
fn skew_of(file: &Path) -> (String, serde_json::Value) {
    let text = info(file, &[]);
    let (_, after) = text.split_once("\ndrops: A 0, B 0\n").expect("drops");
    let (lines, _) = after.split_once("channel A ").expect("channel A");
    let j = info_json(file);
    assert_eq!(j["schema"], 1);
    let skew = j.get("copy_skew").expect("copy_skew in the JSON");
    (lines.to_owned(), skew.clone())
}

#[test]
fn info_gives_the_largest_skew_of_the_copies_and_its_error() {
    let f = both_networks("skew_within", Some(steady_clocks()), |_| Some(3_500));
    let (text, json) = skew_of(&f);
    assert_eq!(
        text,
        "A/B skew: max 3500 ns (B − A) ± 200 ns, 2240 pairs, limit 500000 ns\n"
    );
    assert_eq!(
        json,
        serde_json::json!({"measured": true, "error_ns": 200, "pairs": 2240, "over_limit": 0,
            "max_ns": 3500})
    );
}

#[test]
fn info_gives_the_skew_of_a_copy_on_b_before_a_as_negative() {
    let f = both_networks("skew_negative", Some(steady_clocks()), |_| Some(-3_500));
    let (text, json) = skew_of(&f);
    assert_eq!(
        text,
        "A/B skew: max \u{2212}3500 ns (B − A) ± 200 ns, 2240 pairs, limit 500000 ns\n"
    );
    assert_eq!(json["max_ns"], -3500);
}

#[test]
fn info_says_when_no_frame_has_both_copies() {
    let f = both_networks("skew_no_pairs", Some(steady_clocks()), |_| None);
    let (text, json) = skew_of(&f);
    assert_eq!(text, "A/B skew: no pairs\n");
    assert_eq!(
        json,
        serde_json::json!({"measured": true, "error_ns": 200, "pairs": 0, "over_limit": 0,
            "max_ns": null})
    );
}

#[test]
fn info_says_that_the_skew_is_not_measured_without_the_clock_offsets() {
    let f = both_networks("skew_no_clocks", None, |_| Some(3_500));
    let (text, json) = skew_of(&f);
    assert_eq!(text, "A/B skew: not measured (port clock offset unknown)\n");
    assert_eq!(
        json,
        serde_json::json!({"measured": false, "error_ns": null, "pairs": null,
            "over_limit": null, "max_ns": null})
    );
    let text = info(&f, &[]);
    let (_, warnings) = text.split_once("\nwarnings: ").expect("warnings");
    assert_eq!(
        warnings,
        "1\n  A/B skew not checked: no offset between the port clocks: 1\n"
    );
    assert_eq!(
        info_json(&f)["warnings"],
        serde_json::json!({"total": 1, "by_kind": {"copy_skew_unchecked": 1}})
    );
}

#[test]
fn info_warns_of_a_clock_offset_that_is_not_usable() {
    let clocks = ClockOffsets {
        error_ns: 10_001,
        ..steady_clocks()
    };
    let f = both_networks("skew_unusable", Some(clocks), |_| Some(3_500));
    let (text, json) = skew_of(&f);
    assert_eq!(text, "A/B skew: not measured (port clock offset unknown)\n");
    assert_eq!(json["measured"], false);
    let text = info(&f, &[]);
    let (_, warnings) = text.split_once("\nwarnings: ").expect("warnings");
    assert_eq!(
        warnings,
        "1\n  port clock offset not usable (error 10.001 us): 1\n"
    );
    assert_eq!(
        info_json(&f)["warnings"],
        serde_json::json!({"total": 1, "by_kind": {"clock_offset_unusable": 1}})
    );
}

#[test]
fn info_has_no_skew_when_no_vl_is_on_both_networks() {
    // two ports, the table of tx_100: its VLs are on A only
    let f = captured("skew_not_applicable", vec![0, 0]);
    let (text, json) = skew_of(&f);
    assert_eq!(text, "");
    assert_eq!(json, serde_json::Value::Null);
}

/// The file stays in `target/tmp/cli/skew_over`, a sample to open in the viewer: 40 periods on
/// both networks, the copies 3.3 to 3.7 us apart but for one on B, 0.8 ms late in period 13.
#[test]
fn info_names_the_copy_over_the_limit() {
    // the frame with SN 100 of VL 18, 1603 ms after the first one
    const STRAY: usize = 702;
    let clocks = ClockOffsets {
        start: vec![0, AHEAD - 100],
        stop: vec![0, AHEAD + 100],
        error_ns: 300,
    };
    let f = both_networks("skew_over", Some(clocks), |i| {
        let jitter = 8 * i64::try_from(i * 37 % 51).unwrap();
        Some(if i == STRAY { 803_500 } else { 3_300 + jitter })
    });
    let (text, json) = skew_of(&f);
    assert_eq!(
        text,
        "A/B skew: max 803500 ns (B − A) ± 400 ns, 2240 pairs, limit 500000 ns\n"
    );
    assert_eq!(
        json,
        serde_json::json!({"measured": true, "error_ns": 400, "pairs": 2240, "over_limit": 1,
            "max_ns": 803_500})
    );
    // the late copy is all that is wrong, and it keeps its slot
    let text = info(&f, &[]);
    let (_, warnings) = text.split_once("\nwarnings: ").expect("warnings");
    assert_eq!(
        warnings,
        "2\n  late: 1 (first: B at 1603.803470 ms)\n  \
         copies too far apart: 1 (first: B at 1603.803470 ms)\n"
    );
    assert_eq!(
        info_json(&f)["warnings"],
        serde_json::json!({"total": 2, "by_kind": {"copy_skew": 1, "late": 1}})
    );
    assert_eq!(
        info(&f, &["--find", "warn copy_skew"]),
        "1603.803470 ms  B  VL 18  SN 100  143 B  copy_skew late\n"
    );
}

#[test]
fn info_ends_quietly_when_the_reader_closed_the_pipe() {
    let file = data().join("sabre_tx100.scope.pcapng");
    for args in [&[][..], &["--json"], &["--find", "net A"]] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_softes664-scope"))
            .arg("info")
            .arg(&file)
            .args(args)
            .stdout(writer)
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
            .wait_with_output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {}", out.status);
        assert_eq!(String::from_utf8_lossy(&out.stderr), "", "{args:?}");
    }
}
