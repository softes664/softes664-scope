// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `pack` and `info`: the summary of the trio and of packed files, and the drops and facts of our own
//! capture file.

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

/// The `info` summary of `tx_100` (values of `tx_100.reference.json`).
fn tx100_summary(path: &Path, end_system: &str) -> String {
    format!(
        "\
file: {}
end system: {end_system}
speed: 100 Mb/s
timer: 3000 ticks/ms
periods: 40
Lb (board): A 195000 ns, B 38000 ns
late_max (board): A 9666 ns, B 0 ns
channel A (pcap): 2240 frames
  VL 17: 640 frames, BAG 8 ms, Lmax 128
  VL 18: 320 frames, BAG 16 ms, Lmax 256
  VL 19: 1280 frames, BAG 4 ms, Lmax 1518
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
fn pack_and_info_say_that_a_table_has_a_wrong_version() {
    // a bad table does not stop the frames: it is packed as it is, and `pack` names its file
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
        .stdout(predicate::str::contains(format!(
            "\nfact: table unusable: table format version 3, expected 6 ({})\n",
            table.display()
        )));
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
        .stdout(predicate::str::contains("version 3"));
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
Lb (board): -
late_max (board): -
channel A (pcap): 2240 frames
  VL 17: 640 frames, BAG 8 ms, Lmax 128
  VL 18: 320 frames, BAG 16 ms, Lmax 256
  VL 19: 1280 frames, BAG 4 ms, Lmax 1518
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
fn pack_or_a_table_beside_the_pcap_give_the_vls_without_a_console_log() {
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
        .stdout(predicate::str::contains(
            "\nfact: B: 5 frames not recorded\n",
        ));
}

#[test]
fn info_prints_no_drops_as_zero_and_as_no_fact() {
    let f = captured("drops0", vec![0, 0]);
    scope()
        .arg("info")
        .arg(&f)
        .assert()
        .success()
        .stdout(predicate::str::contains("\ndrops: A 0, B 0\n"))
        .stdout(predicate::str::contains("fact: ").not());
}

#[test]
fn info_prints_unknown_drops_without_the_drops_tag() {
    let f = captured("drops_absent", Vec::new());
    scope()
        .arg("info")
        .arg(&f)
        .assert()
        .success()
        .stdout(predicate::str::contains("\ndrops: unknown\n"));
}

/// A file that holds an Lb typed in by hand: shown as such.
#[test]
fn info_shows_an_lb_typed_in_by_hand_as_manual() {
    let f = both_networks("manual_lb", Some(steady_clocks()));
    scope()
        .arg("info")
        .arg(&f)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Lb (manual): A 195000 ns, B 38000 ns\n\
             late_max (board): -\n",
        ));
}

/// B's port clock minus A's in the files of [`both_networks`], ns.
const AHEAD: i64 = 2_000_000;
/// The time from a frame there to its copy, ns.
const LATER: i64 = 3_500;

/// The same offset of B's clock read at the start and at the stop, 200 ns either way.
fn steady_clocks() -> ClockOffsets {
    ClockOffsets {
        start: vec![0, AHEAD],
        stop: vec![0, AHEAD],
        error_ns: 200,
    }
}

/// A capture of both networks as the agent writes it, every VL sent on both: `tx_100`'s frames
/// on `port1` (A) and their copies, [`LATER`], on `port2` (B), whose clock is [`AHEAD`].
fn both_networks(name: &str, clocks: Option<ClockOffsets>) -> PathBuf {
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
    for (&t, range) in ch.stamps.iter().zip(&ch.ranges) {
        let bytes = ch.data[range.clone()].to_vec();
        let mut copy = bytes.clone();
        copy[SRC_NET_AT] = SRC_NET_B;
        frames.push((t + LATER, 1, t + LATER + AHEAD, copy));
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

/// The times of A and B are put on one clock, whatever its error, and the error is said.
#[test]
fn info_says_how_well_the_clocks_agree() {
    for (name, error_ns, text, json) in [
        ("clocks_known", 200, "aligned ± 200 ns", Some(200)),
        (
            "clocks_large_error",
            9_000_000,
            "aligned ± 9.000 000 ms",
            Some(9_000_000),
        ),
        ("clocks_no_number", u64::MAX, "aligned, error unknown", None),
    ] {
        let clocks = ClockOffsets {
            error_ns,
            ..steady_clocks()
        };
        let f = both_networks(name, Some(clocks));
        let said = info(&f, &[]);
        assert!(!said.contains("fact: "), "{said}");
        let line = format!("\nclocks of A and B: {text}\n");
        assert!(said.contains(&line), "{said}");
        let j = info_json(&f);
        assert_eq!(j["facts"], serde_json::json!([]));
        assert_eq!(j["clocks"], serde_json::json!({"error_ns": json}));
        let time = |net: &str| {
            let found = info(&f, &["--find", &format!("net {net}"), "--json"]);
            let found: serde_json::Value = serde_json::from_str(&found).unwrap();
            found["matches"][0]["t_ns"].as_i64()
        };
        assert_eq!((time("A"), time("B")), (Some(0), Some(LATER)), "{name}");
    }
}

#[test]
fn info_says_when_the_clocks_are_apart() {
    let f = both_networks("clocks_missing", None);
    let text = "clocks of A and B not aligned";
    let said = info(&f, &[]);
    assert!(said.ends_with(&format!("\nfact: {text}\n")), "{said}");
    assert!(!said.contains("clocks of A and B: "), "{said}");
    let fact = serde_json::json!([{"key": "clocks_apart", "net": null, "text": text}]);
    let j = info_json(&f);
    assert_eq!(j["facts"], fact);
    assert_eq!(j["clocks"], serde_json::Value::Null);
}

/// `info` counts what a search lists.
#[test]
fn info_counts_the_other_traffic_of_the_sample() {
    let file = data().join("sabre_tx100.scope.pcapng");
    let said = info(&file, &[]);
    let line = "\n  other traffic: 79 frames (ARP 6, TFTP 73)\n";
    assert!(said.contains(line), "{said}");
    assert!(!said.contains("capture host"), "{said}");
    let channel = &info_json(&file)["channels"][0];
    let other = serde_json::json!([
        {"proto": "ARP", "frames": 6},
        {"proto": "TFTP", "frames": 73},
    ]);
    assert_eq!(channel["other"], other);
    assert_eq!(channel["host_frames"], 0);
    let found = info(&file, &["--find", "other", "--json"]);
    let found: serde_json::Value = serde_json::from_str(&found).unwrap();
    assert_eq!(found["count"], 79);
}

/// The viewer has no judgement of its own to search for.
#[test]
fn a_search_for_warnings_is_refused_with_the_words_there_are() {
    let file = data().join("sabre_tx100.scope.pcapng");
    for args in [&["--find", "warn late"][..], &["--find", "warn", "--json"]] {
        let out = scope().arg("info").arg(&file).args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let said = String::from_utf8(out.stderr).unwrap();
        let words = said.split_once("warn: unknown word; words: ");
        let words: Vec<&str> = words.expect(&said).1.trim_end().split(", ").collect();
        assert!(words.contains(&"vl") && words.contains(&"host"), "{said}");
        assert!(!words.contains(&"warn"), "{said}");
    }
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
