// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Tests of the bench check on recordings made of the scenarios, with their stamps moved as a real run
//! moves them; what the analyzer says of them is made here too ([`made`]).

use super::*;
use made::judge;
use scope_core::judgement::Role;
use scope_core::text::MINUS;
use scope_file::traffic;

/// When the first period of a bench capture made here begins, ns: a clock that lags leaves no frame
/// before 0.
const LEAD_NS: i64 = 1_000_000;

/// Writes the bench capture `ID/ID.bench-A.pcapng` and `-B.pcapng` of `e` with the files beside them in
/// folder `out`, as a right run leaves it: `ID/version`, the traffic files with the sender's records, and a
/// drop at each port that got a damaged frame. Returns the path of the recording of A.
fn write_bench(out: &Path, e: &Entry) -> PathBuf {
    write_changed(out, e, |_, _, _| true, |_| ())
}

/// [`write_bench`] with each frame through `edit` (its network, its place among the frames recorded of
/// it, the frame; `false` leaves it out) and the capture changed by `change` before it is written.
fn write_changed(
    out: &Path,
    e: &Entry,
    edit: impl Fn(Net, usize, &mut Planned) -> bool,
    change: impl FnOnce(&mut Recorded<'_>),
) -> PathBuf {
    let f = e.scenario.frames().unwrap();
    let mut frames = Vec::new();
    for net in [Net::A, Net::B] {
        let of_net = f.planned.iter().filter(|p| p.net == net && !p.bad_fcs);
        for (k, p) in of_net.enumerate() {
            let mut p = p.clone();
            p.t_ns += LEAD_NS;
            if edit(net, k, &mut p) {
                frames.push(p);
            }
        }
    }
    let damaged = |net| f.planned.iter().any(|p| p.net == net && p.bad_fcs);
    let mut card_drops = [Net::A, Net::B].map(|net| u64::from(damaged(net)));
    if e.swap_ports {
        card_drops.reverse();
    }
    let mut capture = Recorded {
        swap_ports: e.swap_ports,
        card_drops,
        ..Recorded::new(frames.iter().collect(), &f.table, f.speed_mbps)
    };
    change(&mut capture);
    let dir = out.join(&e.id);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("version"), format!("{}\n", e.version)).unwrap();
    let name = format!("{}.bench", e.id);
    capture.files(&name).unwrap().write(&dir).unwrap();
    let files = scenario::port_traffic(e, &f, [7; 32]).unwrap();
    for (port, file) in ["A", "B"].into_iter().zip(files) {
        fs::write(dir.join(format!("port-{port}.traffic.pcapng")), file).unwrap();
        write_record(&dir, port);
    }
    dir.join(format!("{name}-A.pcapng"))
}

/// Writes the sender's record of the traffic file of `port` in `dir`, as after a right sending. Returns its
/// path.
fn write_record(dir: &Path, port: &str) -> PathBuf {
    let bytes = fs::read(dir.join(format!("port-{port}.traffic.pcapng"))).unwrap();
    let file = traffic::read(&bytes).unwrap();
    let record = format!(
        "softes664-sent/2 network={0} file_sha256={2} frames={1} sent={1} least_ahead_us=398912 \
         begin_raw_ns=86407100000000 fault=none\n",
        file.net.name(),
        file.frames.len(),
        traffic::hex(&traffic::sha256(&bytes))
    );
    let path = dir.join(format!("port-{port}.sent.txt"));
    fs::write(&path, record).unwrap();
    path
}

/// [`check_capture`] of the capture of `e` that [`write_changed`] writes.
fn checked(
    e: &Entry,
    edit: impl Fn(Net, usize, &mut Planned) -> bool,
    change: impl FnOnce(&mut Recorded<'_>),
) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    check_capture(e, &write_changed(dir.path(), e, edit, change), &judge)
}

/// The same with the stamps alone changed: `late` ns are added to each (network, place, planned time).
fn stamped(e: &Entry, late: impl Fn(Net, usize, i64) -> i64) -> Result<(), String> {
    let edit = |net, k, p: &mut Planned| {
        p.t_ns += late(net, k, p.t_ns);
        true
    };
    checked(e, edit, |_| ())
}

/// The jitter of frame `k` of `net`, in -1000..=1000 ns.
fn jitter(net: Net, k: usize) -> i64 {
    i64::try_from((k * 7919 + net as usize * 31) % 2001).unwrap() - 1_000
}

#[test]
fn drift_and_jitter_line_up_and_pass() {
    for id in ["FS-01", "FS-02"] {
        let late = |net, k, t: i64| t * 50 / 1_000_000 + jitter(net, k);
        stamped(&by_id(id), late).unwrap();
    }
}

/// What the bench check wants of a run holds of the analyzer itself: with the clock and the jitter of a
/// bench, and with the refusal of a recording that lacks a damaged frame.
#[test]
#[ignore = "runs the analyzer that SCOPE_REAL_ANALYZER names; run by tools/verify.sh"]
fn the_analyzer_finds_the_faults_with_the_stamps_of_a_bench() {
    let program = analyzer::program().unwrap_or_else(|err| panic!("{err}"));
    let judge = |_: &Entry, lined: &Lined<'_>, slot| analyzer::run_program(&program, lined, slot);
    let edit = |net, k, p: &mut Planned| {
        p.t_ns += p.t_ns * 2 / 1_000_000 + jitter(net, k);
        true
    };
    let mut failed = Vec::new();
    for e in catalogue()
        .iter()
        .filter(|e| e.bench.is_none() && e.result.is_some())
    {
        let dir = tempfile::tempdir().unwrap();
        let capture = write_changed(dir.path(), e, edit, |_| ());
        failed.extend(check_capture(e, &capture, &judge).err());
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn a_clock_rate_out_of_bounds_fails_naming_the_port() {
    let e = by_id("FS-02");
    for ppm in [1_000, -1_000] {
        let err = stamped(&e, |_, _, t| t * ppm / 1_000_000).unwrap_err();
        assert!(err.starts_with("FS-02 v1: cap0: "), "{err}");
        assert!(err.contains("ppm"), "{err}");
        assert_eq!(err.contains(MINUS), ppm < 0, "{err}");
    }
}

#[test]
fn networks_apart_by_more_than_the_tolerance_fail() {
    // FS-05's own fault is 100 us between A and B
    for id in ["FS-01", "FS-05"] {
        let e = by_id(id);
        for shift in [300_000, -300_000, 20_000] {
            let late = |net, _, _| if net == Net::B { shift } else { 0 };
            let err = stamped(&e, late).unwrap_err();
            assert!(err.contains("network B"), "{id} {shift}: {err}");
            assert_eq!(err.contains(MINUS), shift < 0, "{id} {shift}: {err}");
        }
    }
}

#[test]
fn one_network_on_a_faster_clock_fails() {
    // Within the bound of a rate, but 25 us apart at the end of the run.
    let late = |net, _, t: i64| if net == Net::B { t * 50 / 1_000_000 } else { 0 };
    let err = stamped(&by_id("FS-01"), late).unwrap_err();
    assert!(err.contains("network B"), "{err}");
}

#[test]
fn a_frame_6_us_off_its_line_fails_naming_it() {
    let late = |net, k, _| if (net, k) == (Net::A, 100) { 6_000 } else { 0 };
    let err = stamped(&by_id("FS-02"), late).unwrap_err();
    assert!(err.starts_with("FS-02 v1: cap0: frame 100 ("), "{err}");
    assert!(err.contains("off the recording's line"), "{err}");
}

#[test]
fn a_missing_frame_fails() {
    let edit = |net, k, _: &mut Planned| (net, k) != (Net::B, 50);
    let err = checked(&by_id("FS-02"), edit, |_| ()).unwrap_err();
    assert!(err.starts_with("FS-02 v1: cap1: "), "{err}");
    assert!(err.contains("frame 50 differs"), "{err}");
}

#[test]
fn swapped_ports_line_up_by_content() {
    let e = by_id("FS-14");
    assert!(e.swap_ports);
    stamped(&e, |_, _, _| 0).unwrap();
}

#[test]
fn a_capture_that_is_not_whole_fails_naming_what_is_missing() {
    let e = by_id("FS-02");
    let dir = tempfile::tempdir().unwrap();
    let a = write_bench(dir.path(), &e);
    let beside = |end: &str| a.with_file_name(format!("FS-02.bench{end}"));
    let without = |path: &Path| {
        let kept = fs::read(path).unwrap();
        fs::remove_file(path).unwrap();
        let m = one_failure(dir.path(), &e);
        fs::write(path, kept).unwrap();
        m
    };
    assert!(without(&beside(".table.bin")).contains("no table"));
    // one recording opens the capture, whichever it is
    for (end, net) in [("-A.pcapng", "network A"), ("-B.pcapng", "network B")] {
        let m = without(&beside(end));
        assert!(m.contains("no recording of ") && m.contains(net), "{m}");
    }
    // the agent's note has the offsets of the port clocks
    let m = without(&beside(".capture.json"));
    assert!(m.contains("port clock"), "{m}");
    // the recorder of A ended with an error
    fs::rename(&a, beside("-A.pcapng.failed")).unwrap();
    let m = one_failure(dir.path(), &e);
    assert!(
        m.contains("cap0: the count of its drops is not known"),
        "{m}"
    );
    fs::remove_file(beside("-B.pcapng")).unwrap();
    let m = one_failure(dir.path(), &e);
    assert!(m.contains("no bench capture"), "{m}");
}

#[test]
fn an_offset_of_the_port_clocks_known_too_roughly_fails() {
    let e = by_id("FS-02");
    let dir = tempfile::tempdir().unwrap();
    let a = write_bench(dir.path(), &e);
    let note = a.with_file_name("FS-02.bench.capture.json");
    let text = fs::read_to_string(&note).unwrap();
    let with_error = |ns: i64| {
        let changed = text.replace("\"error_ns\": 120", &format!("\"error_ns\": {ns}"));
        assert_ne!(changed, text);
        fs::write(&note, changed).unwrap();
    };
    with_error(10_000);
    check_capture(&e, &a, &judge).unwrap();
    with_error(10_001);
    let m = one_failure(dir.path(), &e);
    assert!(m.contains("known to 10001 ns only"), "{m}");
}

#[test]
fn an_offset_that_the_run_does_not_use_fails_whatever_its_error() {
    // the stamps agree as they are, and the offset would move those of B out of range
    let e = by_id("FS-02");
    let dir = tempfile::tempdir().unwrap();
    let a = write_bench(dir.path(), &e);
    let path = a.with_file_name("FS-02.bench.capture.json");
    let mut note: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let clocks = &mut note["clocks"];
    for read in ["first", "last"] {
        clocks[read][1] = 9_000_000_000_000_000_000_i64.into();
    }
    clocks["error_ns"] = 0.into();
    fs::write(&path, note.to_string()).unwrap();
    let m = one_failure(dir.path(), &e);
    assert!(m.contains("offset of the port clocks is not known"), "{m}");
}

#[test]
fn a_capture_with_another_table_fails() {
    let e = by_id("FS-01");
    let f = e.scenario.frames().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let a = write_bench(dir.path(), &e);
    // that of another scenario: a table all the same
    let other = by_id("FS-35").scenario.frames().unwrap().table;
    assert_ne!(other, f.table);
    fs::write(a.with_file_name("FS-01.bench.table.bin"), other).unwrap();
    let m = one_failure(dir.path(), &e);
    assert!(m.contains("not that of the scenario"), "{m}");
}

#[test]
fn the_one_file_of_an_older_run_is_no_bench_capture() {
    let e = by_id("FS-02");
    let dir = tempfile::tempdir().unwrap();
    let a = write_bench(dir.path(), &e);
    fs::rename(&a, a.with_file_name("FS-02.bench.scope.pcapng")).unwrap();
    fs::remove_file(a.with_file_name("FS-02.bench-B.pcapng")).unwrap();
    assert!(one_failure(dir.path(), &e).contains("no bench capture"));
}

#[test]
fn two_recordings_of_one_network_fail_naming_both() {
    let e = by_id("FS-01");
    let dir = tempfile::tempdir().unwrap();
    let a = write_bench(dir.path(), &e);
    fs::copy(&a, a.with_file_name("FS-01.bench-B.pcapng")).unwrap();
    let m = one_failure(dir.path(), &e);
    assert!(m.contains("both carry network A's frames"), "{m}");
}

/// The agent records whatever reaches a port: a frame to another destination, which no scenario
/// sends, is not compared, wherever it lies in the recording; the records count it.
#[test]
fn other_traffic_is_left_out() {
    let e = by_id("FS-02");
    let mut others = e.scenario.frames().unwrap().planned;
    others.retain(|p| !p.bad_fcs && p.nth.is_some_and(|n| n % 10 == 0));
    for p in &mut others {
        p.t_ns += LEAD_NS - 1;
        p.bytes[..6].copy_from_slice(&[0x01, 0x80, 0xC2, 0, 0, 0x0E]);
    }
    let dir = tempfile::tempdir().unwrap();
    // the recordings with the others in them
    let f = e.scenario.frames().unwrap();
    let mut sent = f.planned.clone();
    for p in &mut sent {
        p.t_ns += LEAD_NS;
    }
    let path = write_bench(dir.path(), &e);
    let all = sent.iter().chain(&others).collect();
    let files = Recorded::new(all, &f.table, f.speed_mbps).files("FS-02.bench");
    files.unwrap().write(path.parent().unwrap()).unwrap();
    check_capture(&e, &path, &judge).unwrap();
}

/// A judge that says of `e` what [`made`] says, with the run `of` changed by `change`.
fn judge_with(
    of: Slot,
    change: impl Fn(&Lined<'_>, &mut Vec<made::Said>),
) -> impl Fn(&Entry, &Lined<'_>, Slot) -> Result<Vec<u8>, String> {
    move |e, lined, slot| {
        let mut said = made::said(e, lined, slot);
        if slot == of {
            change(lined, &mut said);
        }
        Ok(made::result(lined, slot, said))
    }
}

#[test]
fn other_codes_than_the_catalogue_has_fail() {
    let e = by_id("FS-02");
    let dir = tempfile::tempdir().unwrap();
    let path = write_bench(dir.path(), &e);
    let fewer = judge_with(Slot::Ab, |_, said| said.clear());
    let err = check_capture(&e, &path, &fewer).unwrap_err();
    assert!(
        err.contains("AB: expected {\"DUAL-002\": 1}, found {}"),
        "{err}"
    );
    let more = judge_with(Slot::A, |_, said| said.push(("TIME-013", Place::Run)));
    let err = check_capture(&e, &path, &more).unwrap_err();
    assert!(
        err.contains("A: expected {}, found {\"TIME-013\": 1}"),
        "{err}"
    );
}

#[test]
fn the_right_count_at_the_wrong_frame_fails() {
    let e = by_id("FS-02");
    let dir = tempfile::tempdir().unwrap();
    let path = write_bench(dir.path(), &e);
    let elsewhere = judge_with(Slot::Ab, |lined, said| {
        *said = vec![("DUAL-002", made::compared(lined, Net::A, 17, 30))];
    });
    let err = check_capture(&e, &path, &elsewhere).unwrap_err();
    assert!(!err.contains("expected"), "{err}");
    assert!(
        err.contains("AB DUAL-002 at ") && err.contains("VL 17 SN 30 "),
        "{err}"
    );
}

/// The analyzer refuses a recording with a drop, and with it the comparison; the other network is judged.
#[test]
fn a_recording_with_a_drop_has_to_be_refused() {
    let e = by_id("FS-26");
    let dir = tempfile::tempdir().unwrap();
    let path = write_bench(dir.path(), &e);
    check_capture(&e, &path, &judge).unwrap();
    for slot in [Slot::A, Slot::Ab] {
        let silent = judge_with(slot, |_, said| said.clear());
        let err = check_capture(&e, &path, &silent).unwrap_err();
        assert!(err.contains("CAP-044 or CAP-045 is expected"), "{err}");
        // what the catalogue says of a recording without drops does not count
        let judged = judge_with(slot, |_, said| *said = vec![("CAP-045", said[0].1)]);
        check_capture(&e, &path, &judged).unwrap();
    }
    // B dropped no frame
    let of_b = judge_with(Slot::Ab, |_, said| {
        *said = vec![("CAP-044", Place::File(Role::CaptureB))];
    });
    let err = check_capture(&e, &path, &of_b).unwrap_err();
    assert!(err.contains("is expected of [CaptureA]"), "{err}");
    let wrong = judge_with(Slot::B, |_, said| said.push(("TIME-013", Place::Run)));
    let err = check_capture(&e, &path, &wrong).unwrap_err();
    assert!(err.contains("B: expected {}"), "{err}");
}

/// The result of the check of `e` with the drops `drops` at the port of A and at that of B.
fn with_drops(e: &Entry, drops: [u64; 2]) -> Result<(), String> {
    checked(e, |_, _, _| true, |capture| capture.card_drops = drops)
}

#[test]
fn a_damaged_frame_is_a_drop_on_its_network_and_on_no_other() {
    let e = by_id("FS-26");
    for drops in [[1, 0], [3, 0]] {
        with_drops(&e, drops).unwrap_or_else(|err| panic!("{drops:?}: {err}"));
    }
    for (drops, why) in [
        ([0, 0], "cap0 counted no drop"),
        ([0, 1], "cap0 counted no drop"),
        ([1, 1], "cap1 counted 1 drops"),
        ([1, 30], "cap1 counted 30 drops"),
    ] {
        let err = with_drops(&e, drops).unwrap_err();
        assert!(err.contains(why), "{drops:?}: {err}");
    }
}

#[test]
fn a_drop_without_a_damaged_frame_fails() {
    let e = by_id("FS-02");
    with_drops(&e, [0, 0]).unwrap();
    for (drops, port) in [([1, 0], "cap0"), ([0, 1], "cap1")] {
        let err = with_drops(&e, drops).unwrap_err();
        assert!(err.contains(&format!("{port} counted 1 drops")), "{err}");
    }
}

#[test]
fn unknown_drops_fail_with_and_without_a_damaged_frame() {
    // the last block of a recording has its counts
    for id in ["FS-02", "FS-26"] {
        let cut = |capture: &mut Recorded<'_>| capture.whole = false;
        let err = checked(&by_id(id), |_, _, _| true, cut).unwrap_err();
        assert!(err.contains("drops is not known"), "{id}: {err}");
    }
}

#[test]
fn damaged_frames_on_both_networks_are_drops_on_both() {
    let bad = |net| Fault::FcsBad {
        net,
        vl: 17,
        nth: 20,
    };
    let e = with_faults("FS-26", vec![bad(Nets::A), bad(Nets::B)]);
    with_drops(&e, [1, 2]).unwrap();
    for (drops, port) in [([1, 0], "cap1"), ([0, 1], "cap0")] {
        let err = with_drops(&e, drops).unwrap_err();
        assert!(err.contains(&format!("{port} counted no drop")), "{err}");
    }
}

#[test]
fn with_swapped_ports_the_drop_is_on_the_port_that_carries_the_frame() {
    let mut e = by_id("FS-26");
    e.swap_ports = true;
    let err = with_drops(&e, [1, 0]).unwrap_err();
    assert!(err.contains("cap0 counted 1 drops"), "{err}");
    // the port of B, whose recording is refused then
    let dir = tempfile::tempdir().unwrap();
    let path = write_bench(dir.path(), &e);
    let f = e.scenario.frames().unwrap();
    let lined = Lined::open(&path, &f).unwrap();
    drops::check(&lined).unwrap();
    assert!(drops::damaged(&lined, Net::B) && !drops::damaged(&lined, Net::A));
}

#[test]
fn a_frame_lost_beside_a_damaged_one_fails() {
    // The drops alone do not tell the two apart.
    let edit = |net, k, _: &mut Planned| (net, k) != (Net::A, 50);
    let two = |capture: &mut Recorded<'_>| capture.card_drops = [2, 0];
    let err = checked(&by_id("FS-26"), edit, two).unwrap_err();
    assert!(err.contains("frame 50 differs"), "{err}");
}

/// The report on `entries` over the folder `dir`.
fn report(dir: &Path, entries: &[Entry]) -> BenchReport {
    bench_check(Some(dir.as_os_str()), entries, &judge).unwrap()
}

/// The one failure of the bench check over `entry` in folder `dir`.
fn one_failure(dir: &Path, entry: &Entry) -> String {
    let r = report(dir, std::slice::from_ref(entry));
    assert_eq!(r.failed.len(), 1, "{}", r.text());
    r.failed[0].clone()
}

#[test]
fn runs_that_show_their_faults_pass_and_the_rest_are_listed() {
    let mut pending = by_id("FS-26");
    pending.pending_bench = Some("a bench fact".to_owned());
    let entries = [by_id("FS-02"), by_id("FS-03"), pending];
    let dir = tempfile::tempdir().unwrap();
    write_bench(dir.path(), &entries[0]);
    write_bench(dir.path(), &entries[2]);
    let r = report(dir.path(), &entries);
    assert_eq!(r.passed, ["FS-02"], "{}", r.text());
    assert!(r.failed.is_empty(), "{}", r.text());
    assert_eq!(r.missing, ["FS-03"]);
    assert_eq!(r.pending, ["FS-26 (pending bench: a bench fact): passed"]);
    assert!(r.synthetic_only.is_empty(), "{}", r.text());
}

/// Whether `m` tells of the traffic of FS-26 at the port and file of `path`.
fn is_on_traffic(m: &str, port: &str, path: &Path) -> bool {
    let begin = format!("FS-26 v2: the traffic was not right: port {port}: ");
    m.starts_with(&begin) && m.contains(&path.display().to_string())
}

#[test]
fn a_record_that_does_not_show_a_right_sending_fails_naming_it() {
    let e = by_id("FS-26");
    let dir = tempfile::tempdir().unwrap();
    let capture = write_bench(dir.path(), &e);
    let folder = capture.parent().unwrap();
    for port in ["A", "B"] {
        let path = write_record(folder, port);
        let right = fs::read_to_string(&path).unwrap();
        let sum = right.split_once("file_sha256=").unwrap().1;
        let of_other = right.replace(&sum[..64], &"0".repeat(64));
        for record in [
            right.replace("fault=none", "fault=link first=120 again=140"),
            right.replace(" sent=22", " sent=21"),
            of_other,
        ] {
            assert_ne!(record, right);
            fs::write(&path, &record).unwrap();
            let m = one_failure(dir.path(), &e);
            assert!(is_on_traffic(&m, port, &path), "{record}: {m}");
        }
        // the sender writes none when the count of the card was not known
        fs::remove_file(&path).unwrap();
        let m = one_failure(dir.path(), &e);
        assert!(is_on_traffic(&m, port, &path), "{m}");
        write_record(folder, port);
    }
    let r = report(dir.path(), std::slice::from_ref(&e));
    assert_eq!(r.passed, ["FS-26"], "{}", r.text());
}

#[test]
fn wrong_traffic_is_told_before_missing_recordings() {
    let e = by_id("FS-26");
    let dir = tempfile::tempdir().unwrap();
    let capture = write_bench(dir.path(), &e);
    fs::remove_file(capture.with_file_name("FS-26.bench-B.pcapng")).unwrap();
    fs::remove_file(&capture).unwrap();
    assert!(one_failure(dir.path(), &e).contains("no bench capture"));
    let path = capture.with_file_name("port-B.sent.txt");
    let right = fs::read_to_string(&path).unwrap();
    fs::write(&path, right.replace("fault=none", "fault=link")).unwrap();
    let m = one_failure(dir.path(), &e);
    assert!(is_on_traffic(&m, "B", &path), "{m}");
}

#[test]
fn a_file_whose_damaged_frame_has_no_mark_fails_naming_the_frame() {
    let e = by_id("FS-26");
    let dir = tempfile::tempdir().unwrap();
    let capture = write_bench(dir.path(), &e);
    let path = capture.with_file_name("port-A.traffic.pcapng");
    let mut file = traffic::read(&fs::read(&path).unwrap()).unwrap();
    let damaged = file.frames.iter_mut().find(|x| x.bad_fcs).unwrap();
    damaged.bad_fcs = false;
    fs::write(&path, traffic::write(&file).unwrap()).unwrap();
    // the sender sent this file, and says so
    write_record(capture.parent().unwrap(), "A");
    let m = one_failure(dir.path(), &e);
    assert!(is_on_traffic(&m, "A", &path), "{m}");
    assert!(m.contains("VL 17 SN ") && m.contains("wrong FCS"), "{m}");
}

#[test]
fn with_swapped_ports_each_port_has_sent_the_other_network() {
    let mut e = by_id("FS-26");
    e.swap_ports = true;
    // the recording of B is refused, that of A holds the whole of B
    e.result = Some(Expected::default());
    let dir = tempfile::tempdir().unwrap();
    write_bench(dir.path(), &e);
    let r = report(dir.path(), std::slice::from_ref(&e));
    assert_eq!(r.passed, ["FS-26"], "{}", r.text());
}

#[test]
fn a_synthetic_only_scenario_is_listed_and_never_checked() {
    // Its capture of another version with a frame missing is not looked at.
    let why = "no card sends it";
    let mut entries = [by_id("FS-02"), by_id("FS-03")];
    entries[0].bench = Some(why.to_owned());
    let (played, empty) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let edit = |net, k, _: &mut Planned| (net, k) != (Net::A, 10);
    let capture = write_changed(played.path(), &entries[0], edit, |_| ());
    fs::write(capture.with_file_name("version"), "7\n").unwrap();
    for dir in [played.path(), empty.path()] {
        let r = report(dir, &entries);
        assert!(r.failed.is_empty(), "{}", r.text());
        assert_eq!(r.synthetic_only, [format!("FS-02: {why}")], "{}", r.text());
        assert_eq!(r.missing, ["FS-03"], "{}", r.text());
        assert!(r.text().contains("1 synthetic only"), "{}", r.text());
    }
}

#[test]
fn a_later_folder_replaces_an_earlier_one_of_another_version() {
    let mut e = by_id("FS-26");
    let first = tempfile::tempdir().unwrap();
    write_bench(first.path(), &e);
    e.version += 1;
    let second = tempfile::tempdir().unwrap();
    write_bench(second.path(), &e);
    let entries = [e];
    let both = std::env::join_paths([first.path(), second.path()]).unwrap();
    let r = bench_check(Some(&both), &entries, &judge).unwrap();
    assert_eq!(r.passed, ["FS-26"], "{}", r.text());
    let r = report(first.path(), &entries);
    assert_eq!(r.failed.len(), 1, "{}", r.text());
    assert!(r.verdict().is_err());
}

#[test]
fn a_failed_run_in_a_later_folder_is_not_hidden_by_an_earlier_one() {
    let entries = [by_id("FS-02")];
    let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    write_bench(first.path(), &entries[0]);
    let a = write_bench(second.path(), &entries[0]);
    fs::remove_file(a.with_file_name("FS-02.bench-B.pcapng")).unwrap();
    fs::remove_file(a).unwrap();
    let both = std::env::join_paths([first.path(), second.path()]).unwrap();
    let r = bench_check(Some(&both), &entries, &judge).unwrap();
    assert!(r.passed.is_empty(), "{}", r.text());
    assert_eq!(r.failed.len(), 1, "{}", r.text());
    assert!(
        r.failed[0].starts_with("FS-02: ") && r.failed[0].contains("no bench capture"),
        "{}",
        r.text()
    );
}

#[test]
fn a_check_that_compared_nothing_fails() {
    let entries = [by_id("FS-02"), by_id("FS-25")];
    let dir = tempfile::tempdir().unwrap();
    // The parent of an OUT_DIR holds no scenario itself.
    write_bench(&dir.path().join("run"), &entries[0]);
    for folder in [dir.path().to_owned(), dir.path().join("run/FS-02")] {
        let r = report(&folder, &entries);
        assert!(r.failed.is_empty(), "{}", r.text());
        let err = r.verdict().unwrap_err();
        assert!(err.contains("no bench capture was compared"), "{err}");
    }
    let r = report(&dir.path().join("run"), &entries);
    r.verdict().unwrap();
}

#[test]
fn a_folder_list_without_an_absolute_folder_fails() {
    for value in [":", "target/run", "/:target/run"] {
        let err = bench_check(Some(OsStr::new(value)), &[], &judge)
            .err()
            .unwrap();
        assert!(err.contains("SCOPE_BENCH_CAPTURES"), "{value:?}: {err}");
    }
    let dir = tempfile::tempdir().unwrap();
    let gone = dir.path().join("gone");
    let err = bench_check(Some(gone.as_os_str()), &[], &judge)
        .err()
        .unwrap();
    assert!(err.contains("gone"), "{err}");
}

#[test]
fn a_capture_without_its_version_or_unreadable_fails() {
    let entries = [by_id("FS-02")];
    let dir = tempfile::tempdir().unwrap();
    let capture = write_bench(dir.path(), &entries[0]);
    let failure = || {
        let r = report(dir.path(), &entries);
        assert_eq!(r.failed.len(), 1, "{}", r.text());
        assert_eq!(r.verdict().unwrap_err(), r.text());
        r.failed[0].clone()
    };
    fs::write(&capture, b"not a capture").unwrap();
    assert!(failure().contains("FS-02.bench-A.pcapng"));
    fs::remove_file(capture.with_file_name("version")).unwrap();
    assert!(failure().contains("version"));
}

#[test]
fn an_unset_variable_fails_naming_it() {
    let err = bench_check(None, &[], &judge).err().unwrap();
    assert!(err.contains("SCOPE_BENCH_CAPTURES"), "{err}");
    let err = bench_check(Some(OsStr::new("")), &[], &judge)
        .err()
        .unwrap();
    assert!(err.contains("SCOPE_BENCH_CAPTURES"), "{err}");
}

#[test]
fn another_version_fails_naming_both() {
    let entries = [by_id("FS-02")];
    let dir = tempfile::tempdir().unwrap();
    let capture = write_bench(dir.path(), &entries[0]);
    fs::write(capture.with_file_name("version"), "7\n").unwrap();
    let r = report(dir.path(), &entries);
    assert_eq!(r.failed.len(), 1, "{}", r.text());
    let m = &r.failed[0];
    assert!(m.contains("version 7") && m.contains("version 1"), "{m}");
}

#[test]
fn a_capture_of_no_scenario_fails() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = by_id("FS-02");
    e.id = "FS-99".into();
    write_bench(dir.path(), &e);
    let r = report(dir.path(), &[by_id("FS-02")]);
    assert_eq!(r.failed, ["FS-99: no such scenario in the catalogue"]);
    assert_eq!(r.missing, ["FS-02"]);
}
