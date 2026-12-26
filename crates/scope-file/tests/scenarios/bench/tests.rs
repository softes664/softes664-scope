// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Tests of the bench check on synthetic captures written as bench captures, with their stamps
//! moved as a real run moves them.

use super::*;
use scope_core::model::{LbSource, Meta};
use scope_core::text::MINUS;
use scope_file::pcapng::{self, Capture, Writer};

/// Writes the synthetic capture of `e` as its bench capture `ID/ID.bench.scope.pcapng` in folder
/// `out`, with `ID/version`, its interfaces renamed and a drop on each that carries a network with a
/// damaged frame, as the recorder counts it, each frame's stamp through `edit`
/// (channel, frame index, stamp; `None` leaves the frame out); returns the capture's path.
fn write_bench(out: &Path, e: &Entry, edit: impl Fn(usize, usize, i64) -> Option<i64>) -> PathBuf {
    write_changed(out, e, |_| (), edit)
}

/// [`write_bench`] with the capture changed by `change` before it is written.
fn write_changed(
    out: &Path,
    e: &Entry,
    change: impl FnOnce(&mut Capture),
    edit: impl Fn(usize, usize, i64) -> Option<i64>,
) -> PathBuf {
    let f = e.scenario.frames().unwrap();
    let bytes = scenario::write_capture(Vec::new(), e, &f).unwrap();
    let mut cap = pcapng::read(&bytes).unwrap();
    let damaged = |net| f.planned.iter().any(|p| p.net == net && p.bad_fcs);
    // Interface 0 carries A's frames, whatever network it is set as.
    cap.stats.as_mut().unwrap().drops = [Net::A, Net::B].map(|n| u64::from(damaged(n))).to_vec();
    change(&mut cap);
    let dir = out.join(&e.id);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("version"), format!("{}\n", e.version)).unwrap();
    let path = dir.join(format!("{}.bench.scope.pcapng", e.id));
    let nets: Vec<Option<Net>> = cap.channels.iter().map(|c| c.net).collect();
    let meta = cap.meta.unwrap();
    let mut w = Writer::create(&path, &meta, &nets, cap.table.as_deref()).unwrap();
    for c in 0..cap.channels.len() {
        w.add_interface(&format!("port{c}")).unwrap();
    }
    for (c, ch) in cap.channels.iter().enumerate() {
        let iface = u32::try_from(c).unwrap();
        for (k, (&stamp, r)) in ch.stamps.iter().zip(&ch.ranges).enumerate() {
            if let Some(t) = edit(c, k, stamp) {
                w.write_frame(iface, t, &ch.data[r.clone()]).unwrap();
            }
        }
    }
    let mut stats = cap.stats.unwrap();
    stats.frames = w.frames().to_vec();
    w.finish(&stats).unwrap();
    for net in [Net::A, Net::B] {
        write_log(&path, e, net, |_| None);
    }
    path
}

/// The T0 of the sender's logs [`write_log`] writes, ns.
const T0: i64 = 1_797_488_945_664_000_000;

/// Writes the sender's log of network `net`'s schedule file beside `capture`, every frame stamped
/// as the bench stamps it but those `instead` gives another last field.
fn write_log(
    capture: &Path,
    e: &Entry,
    net: Net,
    instead: impl Fn(&Planned) -> Option<String>,
) -> PathBuf {
    let f = e.scenario.frames().unwrap();
    let mut log = String::new();
    for (k, p) in f.planned.iter().filter(|p| p.net == net).enumerate() {
        let launch = T0 + p.t_ns;
        let stamp = instead(p).unwrap_or_else(|| (launch + 2_300).to_string());
        let _ = writeln!(log, "{k} {launch} {stamp}");
    }
    let path = capture.with_file_name(format!("{}.{}.txs.log", e.id, net.name()));
    fs::write(&path, log).unwrap();
    path
}

/// Opens the bench capture of `e` written by [`write_bench`] in a temporary folder.
fn bench_run(e: &Entry, edit: impl Fn(usize, usize, i64) -> Option<i64>) -> Run {
    let dir = tempfile::tempdir().unwrap();
    scope_file::open(&write_bench(dir.path(), e, edit)).unwrap()
}

/// Opens the bench capture of `e` changed by `change`, each stamp as the synthetic one.
fn changed_run(e: &Entry, change: impl FnOnce(&mut Capture)) -> Run {
    let dir = tempfile::tempdir().unwrap();
    scope_file::open(&write_changed(dir.path(), e, change, |_, _, s| Some(s))).unwrap()
}

/// The jitter of frame `k` of channel `c`, in -1000..=1000 ns.
fn jitter(c: usize, k: usize) -> i64 {
    i64::try_from((k * 7919 + c * 31) % 2001).unwrap() - 1_000
}

/// The bench run of `e` with the clock of each channel `ppm[c]` fast from the first frame on.
fn drifted_run(e: &Entry, ppm: [i64; 2], jitter: impl Fn(usize, usize) -> i64) -> Run {
    let base = std::cell::OnceCell::new();
    bench_run(e, |c, k, s| {
        let base = *base.get_or_init(|| s);
        Some(s + (s - base) * ppm[c] / 1_000_000 + jitter(c, k))
    })
}

#[test]
fn a_capture_with_an_lb_typed_in_is_compared_as_any_other() {
    // a file can hold one; however small or large, it judges nothing
    for (id, ns) in [("FS-01", 1), ("FS-09", 195_000), ("FS-09", 5_000_000)] {
        let e = by_id(id);
        let run = changed_run(&e, |cap| {
            let meta = cap.meta.take().unwrap();
            cap.meta = Some(Meta {
                lb_a_ns: Some(ns),
                lb_b_ns: Some(ns),
                lb_source: Some(LbSource::Manual),
                ..meta
            });
        });
        assert_eq!(run.meta.lb_source, Some(LbSource::Manual), "{id}");
        assert_eq!((run.meta.lb_a_ns, run.meta.lb_b_ns), (Some(ns), Some(ns)));
        compare(&e, &run).unwrap_or_else(|err| panic!("Lb {ns} ns: {err}"));
    }
}

#[test]
fn drift_and_jitter_line_up_and_match() {
    let e = by_id("FS-02");
    let run = drifted_run(&e, [50, 50], jitter);
    compare(&e, &run).unwrap();
}

#[test]
fn a_clock_rate_out_of_bounds_fails_naming_the_channel() {
    let e = by_id("FS-02");
    for ppm in [1_000, -1_000] {
        let err = compare(&e, &drifted_run(&e, [ppm, ppm], |_, _| 0)).unwrap_err();
        assert!(err.starts_with("FS-02 v1: port0: "), "{err}");
        assert!(err.contains("ppm"), "{err}");
        assert_eq!(err.contains(MINUS), ppm < 0, "{err}");
    }
}

#[test]
fn networks_apart_by_more_than_the_tolerance_fail() {
    // FS-05's own fault is 100 us between A and B; its synthetic run shows no warning.
    for id in ["FS-01", "FS-05"] {
        let e = by_id(id);
        for shift in [300_000, -300_000, 20_000] {
            let run = bench_run(&e, |c, _, s| Some(s + if c == 1 { shift } else { 0 }));
            let err = compare(&e, &run).unwrap_err();
            assert!(err.contains("network B"), "{id} {shift}: {err}");
            assert_eq!(err.contains(MINUS), shift < 0, "{id} {shift}: {err}");
        }
    }
}

#[test]
fn one_network_on_a_faster_clock_fails() {
    // Within the bound of a rate, but 25 us apart at the end of the run.
    let e = by_id("FS-01");
    let err = compare(&e, &drifted_run(&e, [0, 50], |_, _| 0)).unwrap_err();
    assert!(err.contains("network B"), "{err}");
}

#[test]
fn port_clocks_not_on_one_time_base_fail() {
    let e = by_id("FS-01");
    let run = changed_run(&e, |cap| cap.stats.as_mut().unwrap().clocks = None);
    let err = compare(&e, &run).unwrap_err();
    assert!(err.contains("port clock"), "{err}");
}

/// Leaves only channel `c` of `cap`.
fn keep_channel(cap: &mut Capture, c: usize) {
    cap.channels = vec![cap.channels.swap_remove(c)];
    let stats = cap.stats.as_mut().unwrap();
    stats.drops.truncate(1);
    let clocks = stats.clocks.as_mut().unwrap();
    clocks.start.truncate(1);
    clocks.stop.truncate(1);
}

#[test]
fn a_capture_of_one_network_fails_naming_the_other() {
    for id in ["FS-01", "FS-24"] {
        let e = by_id(id);
        for (c, other) in [(0, "network B"), (1, "network A")] {
            let err = compare(&e, &changed_run(&e, |cap| keep_channel(cap, c))).unwrap_err();
            assert!(err.contains(other), "{id}: {err}");
        }
    }
}

#[test]
fn two_channels_of_one_network_fail_naming_both() {
    let e = by_id("FS-01");
    let run = changed_run(&e, |cap| {
        cap.channels[1] = cap.channels[0].clone();
    });
    let err = compare(&e, &run).unwrap_err();
    assert!(err.contains("port0") && err.contains("port1"), "{err}");
}

#[test]
fn the_same_frames_with_other_warnings_fail_naming_them() {
    // More periods than were sent: slots without a frame after the last one.
    let e = by_id("FS-01");
    let run = changed_run(&e, |cap| cap.meta.as_mut().unwrap().periods = Some(9));
    let err = compare(&e, &run).unwrap_err();
    assert!(err.starts_with("FS-01 v1: warnings differ"), "{err}");
    assert!(err.contains("\n    bench only: missing "), "{err}");
    assert!(!err.contains("synthetic only"), "{err}");
}

#[test]
fn a_frame_6_us_off_its_line_fails_naming_it() {
    let e = by_id("FS-02");
    let run = bench_run(&e, |c, k, s| {
        Some(s + if (c, k) == (0, 100) { 6_000 } else { 0 })
    });
    let err = compare(&e, &run).unwrap_err();
    assert!(err.starts_with("FS-02 v1: port0: frame 100 ("), "{err}");
    assert!(err.contains("off the channel's line"), "{err}");
}

#[test]
fn a_missing_frame_fails() {
    let e = by_id("FS-02");
    let run = bench_run(&e, |c, k, s| ((c, k) != (1, 50)).then_some(s));
    let err = compare(&e, &run).unwrap_err();
    assert!(err.starts_with("FS-02 v1: port1: "), "{err}");
    assert!(err.contains("frame 50 differs"), "{err}");
}

#[test]
fn swapped_ports_line_up_by_content() {
    let e = by_id("FS-14");
    assert!(e.swap_ports);
    let run = bench_run(&e, |_, _, s| Some(s));
    let f = e.scenario.frames().unwrap();
    let lined = line_up_bench(&run, &f.planned).unwrap();
    for (ch, sent) in run.channels.iter().zip(&lined) {
        assert_ne!(sent.len(), 0, "{}", ch.iface);
        let carried = if ch.iface == "port0" { Net::A } else { Net::B };
        assert!(sent.iter().all(|p| p.net == carried), "{}", ch.iface);
    }
    compare(&e, &run).unwrap();
}

/// The network of the one `copy_sn_differs` warning of `run`.
fn copy_sn_differs_net(run: &Run) -> Option<Net> {
    let mut w = run
        .warnings
        .iter()
        .filter(|w| w.kind == WarningKind::CopySnDiffers);
    let net = w.next().unwrap().net;
    assert!(w.next().is_none());
    net
}

#[test]
fn a_pair_warning_on_the_other_copy_still_matches() {
    let e = by_id("FS-23");
    let run = bench_run(&e, |c, _, s| Some(s + if c == 1 { 1_000 } else { 0 }));
    let dir = tempfile::tempdir().unwrap();
    let synth = open_capture(dir.path(), &e, &e.scenario.frames().unwrap());
    assert_eq!(copy_sn_differs_net(&synth), Some(Net::A));
    assert_eq!(copy_sn_differs_net(&run), Some(Net::B));
    compare(&e, &run).unwrap();
}

#[test]
fn a_pair_is_named_the_same_from_either_copy() {
    let f = by_id("FS-06").scenario.frames().unwrap();
    let a = f.planned.iter().find(|p| p.net == Net::A).unwrap();
    let b = f.planned.iter().find(|p| p.net == Net::B).unwrap();
    let of = |p, other| {
        named(Target::Frame {
            p,
            other,
            stray: false,
            prev: None,
        })
    };
    assert_eq!(of(a, Some(b)), of(b, Some(a)));
    assert_ne!(of(a, Some(b)), of(a, None));
}

/// The identities of the warnings of `e`'s synthetic run.
fn synthetic_identities(e: &Entry) -> Vec<(Identity, String)> {
    let f = e.scenario.frames().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let run = open_capture(dir.path(), e, &f);
    identities(&run, &line_up(&run, &f.planned).planned)
}

#[test]
fn a_warning_on_another_planned_frame_shows_both_sides() {
    let e = by_id("FS-02");
    let other = with_faults(
        "FS-02",
        vec![Fault::Drop {
            net: Nets::B,
            vl: 17,
            nth: 21,
            count: 1,
        }],
    );
    let diff = differences(synthetic_identities(&other), synthetic_identities(&e));
    assert_eq!(diff.len(), 2, "{diff:?}");
    let bench = diff
        .iter()
        .find(|l| l.starts_with("bench only: copy_missing "));
    let synth = diff
        .iter()
        .find(|l| l.starts_with("synthetic only: copy_missing "));
    assert!(bench.is_some() && synth.is_some(), "{diff:?}");
    assert_ne!(
        bench.unwrap()["bench only: ".len()..],
        synth.unwrap()["synthetic only: ".len()..]
    );
}

#[test]
fn equal_runs_pass_and_the_rest_are_listed() {
    let mut pending = by_id("FS-26");
    pending.pending_bench = Some("a bench fact".to_owned());
    let entries = [by_id("FS-02"), by_id("FS-03"), pending];
    let dir = tempfile::tempdir().unwrap();
    write_bench(dir.path(), &entries[0], |_, _, s| Some(s));
    write_bench(dir.path(), &entries[2], |_, _, s| Some(s));
    let r = bench_check(Some(dir.path().as_os_str()), &entries).unwrap();
    assert_eq!(r.equal, ["FS-02"], "{}", r.text());
    assert!(r.failed.is_empty(), "{}", r.text());
    assert_eq!(r.missing, ["FS-03"]);
    assert_eq!(r.pending, ["FS-26 (pending bench: a bench fact): equal"]);
    assert!(r.synthetic_only.is_empty(), "{}", r.text());
}

/// The one failure of the bench check over `entry` in folder `dir`.
fn one_failure(dir: &Path, entry: &Entry) -> String {
    let r = bench_check(Some(dir.as_os_str()), std::slice::from_ref(entry)).unwrap();
    assert_eq!(r.failed.len(), 1, "{}", r.text());
    r.failed[0].clone()
}

/// The agent records whatever reaches a port: a frame to another destination, which no scenario
/// sends, is not compared, wherever it lies in the capture.
#[test]
fn other_traffic_is_left_out() {
    let e = by_id("FS-02");
    let dir = tempfile::tempdir().unwrap();
    let add = |cap: &mut Capture| {
        for ch in &mut cap.channels {
            let mut with_others = RawChannel {
                mac: ch.mac,
                clock: ch.clock,
                ..RawChannel::new(&ch.iface, ch.net)
            };
            for (k, (&stamp, r)) in ch.stamps.iter().zip(&ch.ranges).enumerate() {
                let sent = &ch.data[r.clone()];
                if k % 100 == 0 {
                    let mut other = sent.to_vec();
                    other[..6].copy_from_slice(&[0x01, 0x80, 0xC2, 0, 0, 0x0E]);
                    with_others.push(stamp - 1, &other);
                }
                with_others.push(stamp, sent);
            }
            with_others.push(ch.stamps[0] + 1, &[3, 0, 0]);
            *ch = with_others;
        }
    };
    write_changed(dir.path(), &e, add, |_, _, s| Some(s));
    let r = bench_check(Some(dir.path().as_os_str()), std::slice::from_ref(&e)).unwrap();
    assert_eq!(r.equal, ["FS-02"], "{}", r.text());
}

#[test]
fn a_bad_fcs_frame_the_sender_did_not_send_fails_naming_it() {
    let e = by_id("FS-26");
    let dir = tempfile::tempdir().unwrap();
    let capture = write_bench(dir.path(), &e, |_, _, s| Some(s));
    for field in ["-", "nofcs", "0", ""] {
        write_log(&capture, &e, Net::A, |p| {
            p.bad_fcs.then(|| field.to_owned())
        });
        let m = one_failure(dir.path(), &e);
        assert!(m.starts_with("FS-26 v2: "), "{field:?}: {m}");
        assert!(m.contains("network A, VL 17 SN "), "{field:?}: {m}");
        assert!(m.contains("FS-26.A.txs.log"), "{field:?}: {m}");
    }
}

#[test]
fn a_bad_fcs_frame_sent_off_its_launch_time_fails_naming_it() {
    let e = by_id("FS-26");
    let dir = tempfile::tempdir().unwrap();
    let capture = write_bench(dir.path(), &e, |_, _, s| Some(s));
    let stamp_late = |late: i64| {
        write_log(&capture, &e, Net::A, |p| {
            p.bad_fcs.then(|| (T0 + p.t_ns + late).to_string())
        });
    };
    // 20 ms early is the moment txs hands the frame over: sent without waiting for its time.
    for late in [-20_000_000, -1, 5_001, 100_000] {
        stamp_late(late);
        let m = one_failure(dir.path(), &e);
        assert!(m.starts_with("FS-26 v2: "), "{late}: {m}");
        assert!(m.contains("network A, VL 17 SN "), "{late}: {m}");
        assert!(m.contains("launch time"), "{late}: {m}");
        assert_eq!(m.contains(MINUS), late < 0, "{late}: {m}");
    }
    // The ends of the stamps measured on the bench.
    for late in [2_208, 2_494] {
        stamp_late(late);
        let r = bench_check(Some(dir.path().as_os_str()), std::slice::from_ref(&e)).unwrap();
        assert_eq!(r.equal, ["FS-26"], "{late}: {}", r.text());
    }
}

#[test]
fn a_bad_fcs_frame_without_a_whole_log_fails_naming_it() {
    let e = by_id("FS-26");
    let dir = tempfile::tempdir().unwrap();
    let capture = write_bench(dir.path(), &e, |_, _, s| Some(s));
    let log = write_log(&capture, &e, Net::A, |_| None);
    let text = fs::read_to_string(&log).unwrap();
    // Its first line gone: every later line is one frame off.
    fs::write(&log, text.split_once('\n').unwrap().1).unwrap();
    assert!(one_failure(dir.path(), &e).contains("VL 17 SN "));
    fs::remove_file(&log).unwrap();
    let m = one_failure(dir.path(), &e);
    assert!(
        m.contains("VL 17 SN ") && m.contains("FS-26.A.txs.log"),
        "{m}"
    );
}

/// The result of [`compare`] for `e` captured with `drops` on the interface that carries A's frames
/// and on the one that carries B's; `None` leaves the counts out.
fn with_drops(e: &Entry, drops: Option<[u64; 2]>) -> Result<(), String> {
    let run = changed_run(e, |cap| {
        cap.stats.as_mut().unwrap().drops = drops.map_or(Vec::new(), |d| d.to_vec());
    });
    compare(e, &run)
}

#[test]
fn a_damaged_frame_is_a_drop_on_its_network_and_on_no_other() {
    let e = by_id("FS-26");
    for drops in [[1, 0], [3, 0]] {
        with_drops(&e, Some(drops)).unwrap_or_else(|err| panic!("{drops:?}: {err}"));
    }
    for (drops, why) in [
        ([0, 0], "port0 counted no drop"),
        ([0, 1], "port0 counted no drop"),
        ([0, 1], "bench only: drops "),
        ([1, 1], "bench only: drops "),
        ([1, 30], "bench only: drops "),
    ] {
        let err = with_drops(&e, Some(drops)).unwrap_err();
        assert!(err.contains(why), "{drops:?}: {err}");
    }
}

#[test]
fn a_drop_without_a_damaged_frame_fails() {
    let e = by_id("FS-02");
    with_drops(&e, Some([0, 0])).unwrap();
    for drops in [[1, 0], [0, 1]] {
        let err = with_drops(&e, Some(drops)).unwrap_err();
        assert!(err.contains("bench only: drops "), "{drops:?}: {err}");
    }
}

#[test]
fn unknown_drops_fail_with_and_without_a_damaged_frame() {
    for id in ["FS-02", "FS-26"] {
        let err = with_drops(&by_id(id), None).unwrap_err();
        assert!(err.contains("bench only: drops_unknown "), "{id}: {err}");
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
    let synth = synthetic_identities(&e);
    assert!(!synth.iter().any(|((key, _), _)| *key == "drops"));
    with_drops(&e, Some([1, 2])).unwrap();
    for (drops, why) in [([1, 0], "port1"), ([0, 1], "port0")] {
        let err = with_drops(&e, Some(drops)).unwrap_err();
        assert!(err.contains(&format!("{why} counted no drop")), "{err}");
    }
}

#[test]
fn with_swapped_ports_the_drop_is_on_the_port_that_carries_the_frame() {
    let mut e = by_id("FS-26");
    e.swap_ports = true;
    with_drops(&e, Some([1, 0])).unwrap();
    let err = with_drops(&e, Some([0, 1])).unwrap_err();
    assert!(err.contains("port0 counted no drop"), "{err}");
    assert!(err.contains("bench only: drops "), "{err}");
}

#[test]
fn a_frame_lost_beside_a_damaged_one_fails() {
    // The drops alone do not tell the two apart.
    let e = by_id("FS-26");
    let dir = tempfile::tempdir().unwrap();
    let two = |cap: &mut Capture| cap.stats.as_mut().unwrap().drops = vec![2, 0];
    let path = write_changed(dir.path(), &e, two, |c, k, s| {
        ((c, k) != (0, 50)).then_some(s)
    });
    let err = compare(&e, &scope_file::open(&path).unwrap()).unwrap_err();
    assert!(err.contains("frame 50 differs"), "{err}");
}

#[test]
fn a_frame_the_capture_holds_needs_no_stamp() {
    let e = by_id("FS-26");
    let dir = tempfile::tempdir().unwrap();
    let capture = write_bench(dir.path(), &e, |_, _, s| Some(s));
    write_log(&capture, &e, Net::A, |p| {
        (!p.bad_fcs).then(|| "-".to_owned())
    });
    fs::remove_file(write_log(&capture, &e, Net::B, |_| None)).unwrap();
    let r = bench_check(Some(dir.path().as_os_str()), &[e]).unwrap();
    assert_eq!(r.equal, ["FS-26"], "{}", r.text());
}

#[test]
fn with_swapped_ports_a_log_is_still_its_schedule_files() {
    let mut e = by_id("FS-26");
    e.swap_ports = true;
    let dir = tempfile::tempdir().unwrap();
    let capture = write_bench(dir.path(), &e, |_, _, s| Some(s));
    write_log(&capture, &e, Net::B, |_| Some("-".to_owned()));
    let r = bench_check(Some(dir.path().as_os_str()), std::slice::from_ref(&e)).unwrap();
    assert_eq!(r.equal, ["FS-26"], "{}", r.text());
    write_log(&capture, &e, Net::A, |p| p.bad_fcs.then(|| "-".to_owned()));
    assert!(one_failure(dir.path(), &e).contains("FS-26.A.txs.log"));
}

#[test]
fn a_synthetic_only_scenario_is_listed_and_never_checked() {
    // FS-25 has `bench`; its capture of an older version with a frame missing is not looked at.
    let entries = [by_id("FS-25"), by_id("FS-02")];
    let why = entries[0].bench.clone().unwrap();
    let (played, empty) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let capture = write_bench(played.path(), &entries[0], |c, k, s| {
        ((c, k) != (0, 10)).then_some(s)
    });
    fs::write(capture.with_file_name("version"), "1\n").unwrap();
    for dir in [played.path(), empty.path()] {
        let r = bench_check(Some(dir.as_os_str()), &entries).unwrap();
        assert!(r.failed.is_empty(), "{}", r.text());
        assert_eq!(r.synthetic_only, [format!("FS-25: {why}")], "{}", r.text());
        assert_eq!(r.missing, ["FS-02"], "{}", r.text());
        assert!(r.text().contains("1 synthetic only"), "{}", r.text());
    }
}

#[test]
fn a_later_folder_replaces_an_earlier_one_of_another_version() {
    let mut e = by_id("FS-26");
    let first = tempfile::tempdir().unwrap();
    write_bench(first.path(), &e, |_, _, s| Some(s));
    e.version += 1;
    let second = tempfile::tempdir().unwrap();
    write_bench(second.path(), &e, |_, _, s| Some(s));
    let entries = [e];
    let both = std::env::join_paths([first.path(), second.path()]).unwrap();
    let r = bench_check(Some(&both), &entries).unwrap();
    assert_eq!(r.equal, ["FS-26"], "{}", r.text());
    let r = bench_check(Some(first.path().as_os_str()), &entries).unwrap();
    assert_eq!(r.failed.len(), 1, "{}", r.text());
    assert!(r.verdict().is_err());
}

#[test]
fn a_failed_run_in_a_later_folder_is_not_hidden_by_an_earlier_one() {
    let entries = [by_id("FS-02")];
    let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    write_bench(first.path(), &entries[0], |_, _, s| Some(s));
    let capture = write_bench(second.path(), &entries[0], |_, _, s| Some(s));
    fs::remove_file(capture).unwrap();
    let both = std::env::join_paths([first.path(), second.path()]).unwrap();
    let r = bench_check(Some(&both), &entries).unwrap();
    assert!(r.equal.is_empty(), "{}", r.text());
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
    write_bench(&dir.path().join("run"), &entries[0], |_, _, s| Some(s));
    for folder in [dir.path().to_owned(), dir.path().join("run/FS-02")] {
        let r = bench_check(Some(folder.as_os_str()), &entries).unwrap();
        assert!(r.failed.is_empty(), "{}", r.text());
        let err = r.verdict().unwrap_err();
        assert!(err.contains("no bench capture was compared"), "{err}");
    }
    let r = bench_check(Some(dir.path().join("run").as_os_str()), &entries).unwrap();
    r.verdict().unwrap();
}

#[test]
fn a_folder_list_without_an_absolute_folder_fails() {
    for value in [":", "target/run", "/:target/run"] {
        let err = bench_check(Some(OsStr::new(value)), &[]).err().unwrap();
        assert!(err.contains("SCOPE_BENCH_CAPTURES"), "{value:?}: {err}");
    }
    let dir = tempfile::tempdir().unwrap();
    let gone = dir.path().join("gone");
    let err = bench_check(Some(gone.as_os_str()), &[]).err().unwrap();
    assert!(err.contains("gone"), "{err}");
}

#[test]
fn a_capture_without_its_version_or_unreadable_fails() {
    let entries = [by_id("FS-02")];
    let dir = tempfile::tempdir().unwrap();
    let capture = write_bench(dir.path(), &entries[0], |_, _, s| Some(s));
    let failure = || {
        let r = bench_check(Some(dir.path().as_os_str()), &entries).unwrap();
        assert_eq!(r.failed.len(), 1, "{}", r.text());
        assert_eq!(r.verdict().unwrap_err(), r.text());
        r.failed[0].clone()
    };
    fs::write(&capture, b"not a capture").unwrap();
    assert!(failure().contains("FS-02.bench.scope.pcapng"));
    fs::remove_file(capture.with_file_name("version")).unwrap();
    assert!(failure().contains("version"));
}

#[test]
fn an_unset_variable_fails_naming_it() {
    let err = bench_check(None, &[]).err().unwrap();
    assert!(err.contains("SCOPE_BENCH_CAPTURES"), "{err}");
    let err = bench_check(Some(OsStr::new("")), &[]).err().unwrap();
    assert!(err.contains("SCOPE_BENCH_CAPTURES"), "{err}");
}

#[test]
fn another_version_fails_naming_both() {
    let entries = [by_id("FS-02")];
    let dir = tempfile::tempdir().unwrap();
    let capture = write_bench(dir.path(), &entries[0], |_, _, s| Some(s));
    fs::write(capture.with_file_name("version"), "7\n").unwrap();
    let r = bench_check(Some(dir.path().as_os_str()), &entries).unwrap();
    assert_eq!(r.failed.len(), 1, "{}", r.text());
    let m = &r.failed[0];
    assert!(m.contains("version 7") && m.contains("version 1"), "{m}");
}

#[test]
fn a_capture_of_no_scenario_fails() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = by_id("FS-02");
    e.id = "FS-99".into();
    write_bench(dir.path(), &e, |_, _, s| Some(s));
    let r = bench_check(Some(dir.path().as_os_str()), &[by_id("FS-02")]).unwrap();
    assert_eq!(r.failed, ["FS-99: no such scenario in the catalogue"]);
    assert_eq!(r.missing, ["FS-02"]);
}
