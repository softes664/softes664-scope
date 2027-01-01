// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Command-line behaviour on a board run's folder layout (`<case>.bin.pcap`, `tables/<case>.bin`,
//! `<case>.bin.log`).

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;

/// The binary with a deadline: a hung child is killed and fails its test instead of stalling the
/// suite.
fn scope() -> Command {
    let mut c = Command::cargo_bin("softes664-scope").expect("binary built");
    c.timeout(std::time::Duration::from_secs(60));
    c.env("SCOPE_NO_WINDOW", "1");
    c
}

/// `tests/data` of the repo.
fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data")
}

/// An empty scratch directory for one test, apart per feature set: runs with and without the
/// GUI may go at once.
fn scratch(name: &str) -> PathBuf {
    let set = if cfg!(feature = "gui") {
        "gui"
    } else {
        "no-gui"
    };
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli_run")
        .join(set)
        .join(name);
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// The `tx_100` trio copied into `dir` in the run folder layout; returns the copied pcap.
fn run_folder(dir: &Path) -> PathBuf {
    let pcap = dir.join("tx_100.bin.pcap");
    fs::copy(data().join("tx_100.pcap"), &pcap).unwrap();
    fs::create_dir_all(dir.join("tables")).unwrap();
    fs::copy(
        data().join("tx_100.table.bin"),
        dir.join("tables/tx_100.bin"),
    )
    .unwrap();
    fs::copy(
        data().join("tx_100.console.log"),
        dir.join("tx_100.bin.log"),
    )
    .unwrap();
    pcap
}

/// The stdout of `info PATH`.
fn info(path: &Path) -> String {
    let out = scope().arg("info").arg(path).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// The lines of an `info` summary but the first, which names the file.
fn after_the_name(summary: &str) -> &str {
    summary.split_once('\n').expect("lines").1
}

#[test]
fn pack_reads_the_run_folder_layout() {
    let dir = scratch("pack_run_folder");
    let pcap = run_folder(&dir);
    let out = scope().arg("pack").arg(&pcap).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    // the files found are named
    let said = String::from_utf8_lossy(&out.stdout);
    for f in ["tables/tx_100.bin", "tx_100.bin.log"] {
        let f = dir.join(f);
        assert!(said.contains(&*f.to_string_lossy()), "{f:?} not in {said}");
    }
    let packed = dir.join("tx_100.scope.pcapng");
    assert!(packed.is_file());

    let packed_info = info(&packed);
    let trio = info(&data().join("tx_100.pcap"));
    assert_eq!(after_the_name(&packed_info), after_the_name(&trio));
    assert_eq!(packed_info.matches("  VL ").count(), 3, "{packed_info}");
}

/// The stdout of `info --json PATH`, parsed.
fn info_json(path: &Path) -> serde_json::Value {
    let out = scope().args(["info", "--json"]).arg(path).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    serde_json::from_slice(&out.stdout).expect("info --json prints JSON")
}

/// `n` ns as the text summary writes it: U+2212 on a negative value only.
fn ns_text(n: i64) -> String {
    format!("{}{} ns", scope_core::text::sign(n < 0), n.unsigned_abs())
}

/// A JSON value per network as the text writes it: `A x ns, B -`, or `-` when both are null.
fn per_net_text(v: &serde_json::Value) -> String {
    let one = |n: &str| v[n].as_i64().map_or_else(|| "-".to_owned(), ns_text);
    if v["A"].is_null() && v["B"].is_null() {
        "-".into()
    } else {
        format!("A {}, B {}", one("A"), one("B"))
    }
}

/// A JSON integer or string as the text writes it, `-` for null.
fn or_dash(v: &serde_json::Value, unit: &str) -> String {
    match v {
        serde_json::Value::Null => "-".into(),
        serde_json::Value::String(s) => s.clone(),
        n => format!("{n}{unit}"),
    }
}

/// The `drops:` line the text has for the JSON `drops`, `None` when it has none.
fn drops_line(drops: &serde_json::Value) -> Option<String> {
    let list = drops.as_array()?;
    if list.iter().all(|i| i["drops"].is_null()) {
        return Some("drops: unknown\n".into());
    }
    let part = |i: &serde_json::Value| {
        let name = i["net"].as_str().or_else(|| i["iface"].as_str());
        let n = i["drops"].as_u64();
        let n = n.map_or_else(|| "unknown".into(), |n| n.to_string());
        format!("{} {n}", name.expect("a name"))
    };
    let parts: Vec<String> = list.iter().map(part).collect();
    Some(format!("drops: {}\n", parts.join(", ")))
}

/// Asserts that the text summary `t` holds `line`.
fn has(t: &str, line: &str) {
    assert!(t.contains(line), "{line:?} not in {t}");
}

/// Checks that the JSON channel `ch`, its VLs and its other traffic appear as such in the text summary `t`.
fn assert_channel_matches_text(ch: &serde_json::Value, t: &str) {
    has(
        t,
        &format!(
            "channel {} ({}): {} frames\n",
            ch["net"].as_str().unwrap_or("unknown"),
            or_dash(&ch["iface"], ""),
            ch["frames"]
        ),
    );
    for vl in ch["vls"].as_array().expect("vls is an array") {
        let head = format!("  VL {}: {} frames", vl["vl"], vl["frames"]);
        if vl["bag_ns"].is_null() {
            assert!(vl["lmax"].is_null(), "{vl}");
            has(t, &format!("{head}\n"));
        } else {
            has(
                t,
                &format!(
                    "{head}, BAG {} ms, Lmax {}\n",
                    vl["bag_ns"].as_i64().expect("bag_ns") / 1_000_000,
                    vl["lmax"]
                ),
            );
        }
    }
    let other = ch["other"].as_array().expect("other is an array");
    let count = |o: &serde_json::Value| o["frames"].as_u64().expect("frames");
    let part = |o: &serde_json::Value| format!("{} {}", or_dash(&o["proto"], ""), count(o));
    let parts: Vec<String> = other.iter().map(part).collect();
    let total: u64 = other.iter().map(count).sum();
    if other.is_empty() {
        assert!(!t.contains("other traffic"), "{t}");
    } else {
        let list = parts.join(", ");
        has(t, &format!("  other traffic: {total} frames ({list})\n"));
    }
    // no sample has a frame that cannot be parsed or one of the capture host
    assert_eq!(
        (&ch["unparsed"], &ch["host_frames"]),
        (&0.into(), &0.into())
    );
    assert!(!t.contains("not parsed"), "{t}");
    assert!(!t.contains("capture host"), "{t}");
}

/// Checks that every value of the JSON summary `j` appears as such in the text summary `t`,
/// null ones as the text writes an unknown value.
fn assert_json_matches_text(j: &serde_json::Value, t: &str) {
    assert_eq!(j["schema"], 2);
    let mut keys: Vec<&str> = j.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    let mut all = [
        "file",
        "board",
        "speed_mbps",
        "timer_ticks_per_ms",
        "periods",
        "schema",
        "lb_ns",
        "lb_source",
        "late_max_ns",
        "drops",
        "clocks",
        "channels",
        "facts",
        "results",
    ];
    all.sort_unstable();
    assert_eq!(keys, all);
    has(t, &format!("file: {}\n", or_dash(&j["file"], "")));
    has(t, &format!("end system: {}\n", or_dash(&j["board"], "")));
    has(
        t,
        &format!("speed: {}\n", or_dash(&j["speed_mbps"], " Mb/s")),
    );
    has(
        t,
        &format!(
            "timer: {}\n",
            or_dash(&j["timer_ticks_per_ms"], " ticks/ms")
        ),
    );
    has(t, &format!("periods: {}\n", or_dash(&j["periods"], "")));
    for (name, key) in [
        (
            if j["lb_source"] == "manual" {
                "Lb (manual)"
            } else {
                "Lb (board)"
            },
            "lb_ns",
        ),
        ("late_max (board)", "late_max_ns"),
    ] {
        has(t, &format!("{name}: {}\n", per_net_text(&j[key])));
    }
    match drops_line(&j["drops"]) {
        Some(line) => has(t, &line),
        None => assert!(!t.contains("drops: "), "{t}"),
    }
    // each sample is of one network
    assert!(j["clocks"].is_null() && !t.contains("clocks"), "{t}");
    let chans = j["channels"].as_array().expect("channels is an array");
    assert_ne!(chans.len(), 0, "{j}");
    for ch in chans {
        assert_channel_matches_text(ch, t);
    }
    // neither sample lacks anything, and only a recording has results
    for (key, line) in [("facts", "fact: "), ("results", "result ")] {
        assert_eq!(j[key], serde_json::json!([]));
        assert!(!t.contains(line), "{t}");
    }
}

#[test]
fn info_json_of_our_file_matches_the_text() {
    let path = data().join("sabre_tx100.scope.pcapng");
    let j = info_json(&path);
    assert_json_matches_text(&j, &info(&path));
    assert_eq!(j["board"], "sabre");
    assert_eq!(j["lb_source"], "manual");
    assert_eq!(j["lb_ns"]["A"], serde_json::Value::Null);
    assert_eq!(
        j["drops"],
        serde_json::json!([{"iface": "sabre", "net": "A", "frames": 2319, "drops": 0,
            "link_losses": null, "damaged": null}])
    );
}

#[test]
fn info_json_of_a_trio_matches_the_text() {
    let path = data().join("tx_100.pcap");
    let j = info_json(&path);
    assert_json_matches_text(&j, &info(&path));
    assert_eq!(j["drops"], serde_json::Value::Null);
    assert_eq!(j["lb_source"], "console");
    assert_eq!(j["board"], serde_json::Value::Null);
    assert_eq!(j["channels"][0]["vls"].as_array().unwrap().len(), 3);
}

#[test]
fn info_json_of_the_trio_holds_the_reference_figures() {
    let r: serde_json::Value =
        serde_json::from_slice(&fs::read(data().join("tx_100.reference.json")).unwrap()).unwrap();
    let j = info_json(&data().join("tx_100.pcap"));
    assert_eq!(j["speed_mbps"], r["run"]["speed"]);
    assert_eq!(j["timer_ticks_per_ms"], r["run"]["tpm"]);
    assert_eq!(j["periods"], r["run"]["periods"]);
    assert_eq!(j["lb_ns"]["A"], r["run"]["lb_ns"]);
    assert_eq!(j["late_max_ns"]["A"], r["run"]["late_max_ns"]);
    let ch = &j["channels"][0];
    assert_eq!(ch["frames"], r["run"]["frames"]);
    let table = [
        (17, 8_000_000, 128),
        (18, 16_000_000, 256),
        (19, 4_000_000, 1518),
    ];
    let vls = ch["vls"].as_array().unwrap();
    assert_eq!(vls.len(), r["vls"].as_array().unwrap().len());
    for ((vl, want), (id, bag, lmax)) in vls.iter().zip(r["vls"].as_array().unwrap()).zip(table) {
        assert_eq!(vl["vl"], want["vl_id"]);
        assert_eq!(vl["vl"], id);
        assert_eq!(vl["frames"], want["frames"]);
        assert_eq!(vl["bag_ns"], bag);
        assert_eq!(vl["lmax"], lmax);
    }
}

#[test]
fn info_json_on_a_missing_file_fails_naming_it() {
    let path = scratch("info_json_missing").join("absent.scope.pcapng");
    let out = scope()
        .args(["info", "--json"])
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("absent.scope.pcapng"), "{err}");
}

#[cfg(not(feature = "gui"))]
#[test]
fn view_with_a_start_without_gui_exits_2() {
    let pcap = data().join("tx_100.pcap");
    let out = scope()
        .arg("view")
        .arg(&pcap)
        .args(["--at", "5", "--vl", "17", "--net", "A"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("built without GUI"),
        "{out:?}"
    );
}

// `view --at` with a frame to pick starts the window, so the tests only take the paths that end
// before any window shows; the deadline of `scope()` ends one that ever does.

/// `view [PATH] FLAGS` ends before a window with `code`, its stderr containing each of `say`.
#[cfg(feature = "gui")]
fn view_fails(path: Option<&Path>, flags: &[&str], code: i32, say: &[&str]) {
    let out = scope().arg("view").args(path).args(flags).output().unwrap();
    assert_eq!(out.status.code(), Some(code), "{out:?}");
    let err = String::from_utf8_lossy(&out.stderr);
    for s in say {
        assert!(err.contains(s), "{s:?} not in {err}");
    }
}

// Every test here runs with `SCOPE_NO_WINDOW` (see `scope`), so a start that would reach the
// window ends with exit 3 instead of opening it on the screen of whoever runs the tests.
#[cfg(feature = "gui")]
#[test]
fn view_that_would_open_the_window_exits_3_under_scope_no_window() {
    let pcap = data().join("tx_100.pcap");
    view_fails(Some(&pcap), &[], 3, &["SCOPE_NO_WINDOW"]);
    view_fails(
        Some(&pcap),
        &["--at", "5", "--vl", "17"],
        3,
        &["SCOPE_NO_WINDOW"],
    );
    view_fails(None, &[], 3, &["SCOPE_NO_WINDOW"]);
}

#[cfg(feature = "gui")]
#[test]
fn view_at_an_unknown_vl_or_net_exits_2_naming_what_is_present() {
    let pcap = data().join("tx_100.pcap");
    let p = Some(pcap.as_path());
    view_fails(p, &["--at", "5", "--vl", "99"], 2, &["VL 99", "VL 17"]);
    view_fails(
        p,
        &["--at", "5", "--net", "B"],
        2,
        &["network B", "present: A"],
    );
    // a negative time, with either minus, gets through to the pick
    for at in ["-0.25", "\u{2212}0.25"] {
        view_fails(p, &["--at", at, "--vl", "99"], 2, &["VL 99"]);
    }
}

#[cfg(feature = "gui")]
#[test]
fn view_argument_errors_exit_2() {
    let pcap = data().join("tx_100.pcap");
    let p = Some(pcap.as_path());
    // --at needs a path; --vl and --net without --at are a query; junk times and networks are
    // refused
    view_fails(None, &["--at", "5"], 2, &["required", "<PATH>"]);
    view_fails(p, &["--vl", "99"], 2, &["VL 99", "VL 17"]);
    view_fails(p, &["--net", "B"], 2, &["network B", "present: A"]);
    view_fails(p, &["--at", "1e3"], 2, &["1e3"]);
    view_fails(p, &["--at", "5", "--net", "C"], 2, &["`C`"]);
}

#[cfg(feature = "gui")]
#[test]
fn view_at_on_a_missing_file_keeps_exit_1() {
    let path = scratch("view_at_missing").join("absent.scope.pcapng");
    view_fails(Some(&path), &["--at", "5"], 1, &["absent.scope.pcapng"]);
}

/// A classic pcap (Ethernet, µs stamps) of one ARP frame.
#[cfg(feature = "gui")]
fn arp_only_pcap(path: &Path) {
    let mut b = 0xa1b2_c3d4_u32.to_le_bytes().to_vec();
    b.extend_from_slice(&2_u16.to_le_bytes());
    b.extend_from_slice(&4_u16.to_le_bytes());
    for v in [0_u32, 0, 65_535, 1] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    let mut frame = vec![0xff_u8; 6];
    frame.extend_from_slice(&[0x02, 0, 0, 0, 0, 0x20, 0x08, 0x06]);
    frame.resize(60, 0);
    for v in [1_u32, 0, 60, 60] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&frame);
    fs::write(path, b).unwrap();
}

#[cfg(feature = "gui")]
#[test]
fn view_at_with_no_vl_frame_exits_2() {
    let pcap = scratch("view_at_arp").join("arp.pcap");
    arp_only_pcap(&pcap);
    view_fails(Some(&pcap), &["--at", "0"], 2, &["no VL frame"]);
}

/// `info PATH --find QUERY [--json]`: the output, ending with `code`.
fn info_find(path: &Path, query: &str, json: bool, code: i32) -> std::process::Output {
    let mut c = scope();
    c.arg("info").arg(path).args(["--find", query]);
    if json {
        c.arg("--json");
    }
    let out = c.output().unwrap();
    assert_eq!(out.status.code(), Some(code), "{out:?}");
    out
}

#[test]
fn info_find_json_lists_the_matches() {
    let path = data().join("sabre_tx100.scope.pcapng");
    let out = info_find(&path, "vl 17", true, 0);
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert_eq!(j["schema"], 2);
    assert_eq!(j["query"], "vl 17");
    assert_eq!(j["count"], 640);
    let all = j["matches"].as_array().unwrap();
    assert_eq!(all.len(), 640);
    let m = all[0].as_object().unwrap();
    let mut keys: Vec<&str> = m.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "channel", "frame", "kind", "len", "net", "proto", "sn", "t_ns", "vl"
        ]
    );
    assert_eq!(m["kind"], "vl");
    assert_eq!(m["vl"], 17);
    assert_eq!(m["net"], "A");
    assert_eq!(m["proto"], serde_json::Value::Null);
    assert!(m["sn"].is_u64() && m["len"].is_u64(), "{m:?}");
    assert!(
        all.windows(2)
            .all(|w| w[0]["t_ns"].as_i64() <= w[1]["t_ns"].as_i64())
    );
}

/// As in the window, time 0 is the first frame, whatever the schedule says of it.
#[test]
fn info_find_counts_the_times_from_the_first_frame() {
    for file in ["tx_100.pcap", "sabre_tx100.scope.pcapng"] {
        let out = info_find(&data().join(file), "net A", true, 0);
        let j: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
        assert_eq!(j["matches"][0]["t_ns"], 0, "{file}");
    }
}

#[test]
fn info_find_text_prints_a_line_per_match() {
    let path = data().join("sabre_tx100.scope.pcapng");
    let out = info_find(&path, "arp", false, 0);
    let text = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 6, "{text}");
    for l in lines {
        assert!(l.contains(" ms  A  ARP  "), "{l}");
    }
}

#[test]
fn info_find_errors_exit_2_with_the_reason() {
    let pcap = data().join("tx_100.pcap");
    let out = info_find(&pcap, "vl 99", true, 2);
    assert!(out.stdout.is_empty(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("VL 99"),
        "{out:?}"
    );
    let out = info_find(&pcap, "vl 17 sn 300", false, 2);
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("sn: an SN"),
        "{out:?}"
    );
    // no match is no error
    let out = info_find(&pcap, "vl 17 len >2000", true, 0);
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert_eq!(
        (j["count"].as_u64(), j["matches"].as_array().map(Vec::len)),
        (Some(0), Some(0))
    );
}

#[cfg(feature = "gui")]
#[test]
fn view_find_and_marker_errors_exit_2_before_a_window() {
    let pcap = data().join("tx_100.pcap");
    let p = Some(pcap.as_path());
    view_fails(p, &["--find", "foo"], 2, &["foo: unknown word"]);
    view_fails(p, &["--find", "vl 99"], 2, &["VL 99", "VL 17"]);
    view_fails(p, &["--find", "vl 17 len >2000"], 2, &["nothing matches"]);
    view_fails(
        p,
        &["--find", "vl 17", "--vl", "18"],
        2,
        &["vl: given twice"],
    );
    view_fails(p, &["--m1", "abc"], 2, &["abc"]);
    // the negative time is accepted: the error is the query's
    view_fails(p, &["--m1", "-5ms", "--find", "vl 99"], 2, &["VL 99"]);
    view_fails(None, &["--m1", "5"], 2, &["required", "<PATH>"]);
}
