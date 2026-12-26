// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The offsets of the port clocks: read once every channel has had a frame, and again after the
//! recordings have ended. The clocks are the readings of `SCOPE_FAKE_PHC`.

use scope_core::model::{CopySkew, Run, WarningKind};
use scope_file::blocks::{ClockOffsets, Stats};
use scope_file::synth;

use super::*;

/// Start of the log lines of the port clocks' offsets, and of the line why a file has none.
const CLOCKS_FIRST: &str = "agent: port clocks after the first frames:";
const CLOCKS_LAST: &str = "agent: port clocks after the stop:";
const CLOCKS_NOT_RECORDED: &str = "agent: the offsets of the port clocks are not recorded:";

/// The `stats` block of capture `file`.
fn file_stats(env: &Env, file: &str) -> Stats {
    let cap = pcapng::read(&fs::read(env.captures().join(file)).unwrap()).unwrap();
    cap.stats.expect("stats block")
}

/// The places in `log` of the lines that contain `what`.
fn places(log: &[String], what: &str) -> Vec<usize> {
    let found = log.iter().enumerate().filter(|(_, l)| l.contains(what));
    found.map(|(i, _)| i).collect()
}

/// Captures every frame of `pa` and `pb`, whose clock is 2 ms ahead at the first reading and 400 ns
/// more at the stop; `pb` stamps its copies `shift_ns` after `pa`'s. Gives the run of the file.
fn shifted_run(shift_ns: i64) -> Run {
    let env = Env::with_clocks(
        &format!("pb=net:B,shift_ns:{shift_ns}"),
        "pa=0,0;pb=2000000,2000400",
    );
    let (_server, mut a) = env.client();
    let start = start_line(&["pa", "pb"]).replace(&table_b64(), &b64(&synth::table_bytes()));
    let file = started_file(a.cmd(&start));
    a.frames_reach(&[("pa", 2240), ("pb", 2240)]);
    a.stop(&file);
    assert_eq!(
        file_stats(&env, &file).clocks,
        Some(ClockOffsets {
            start: vec![0, 2_000_000],
            stop: vec![0, 2_000_400],
            error_ns: 0,
        })
    );
    scope_file::open(&env.captures().join(&file)).unwrap()
}

/// The offset of `pb`'s clock is the mean of both readings, 2 000 200 ns, ± half their difference:
/// what is left of the shift is the board's own skew.
#[test]
fn port_clock_offsets_give_the_true_copy_skew() {
    for (skew, over) in [(3_500, 0), (700_000, 2240)] {
        let run = shifted_run(2_000_200 + skew);
        assert_eq!(
            run.copy_skew,
            CopySkew::Measured {
                channels: [0, 1],
                error_ns: 200,
                pairs: 2240,
                max_ns: Some(skew),
            }
        );
        assert_eq!(run.count(WarningKind::CopySkew), over);
    }
}

/// A clock that cannot be read (no PTP device under the fake sysfs; one that cannot be opened; no
/// second reading; readings that do not parse) costs the file its offsets, never the capture.
#[test]
fn unreadable_port_clocks_do_not_fail_the_capture() {
    // a device name no host has
    let no_device = "ptp99999";
    for (device, phc, first_read, reason) in [
        (None, "", false, ["port pa", "device/ptp"]),
        (Some(no_device), "", false, ["port pa", "/dev/ptp99999"]),
        (
            None,
            "pa=0,0;pb=2000000,-",
            true,
            ["port pb", "no clock reading"],
        ),
        (None, "pa=0,0;pb=2 ms", false, ["pb=2 ms", "SCOPE_FAKE_PHC"]),
    ] {
        let env = Env::with_clocks("pb=net:B", phc);
        let (mut server, mut a) = env.client();
        // Without a good clock the agent would not have started.
        for port in ["pa", "pb"] {
            let net = env.dir.path().join("sys/class/net");
            let clocks = net.join(port).join("device/ptp");
            fs::remove_dir_all(&clocks).unwrap();
            if let Some(device) = device {
                fs::create_dir_all(clocks.join(device)).unwrap();
            }
        }
        let file = started_file(a.cmd(&start_line(&["pa", "pb"])));
        a.frames_reach(&[("pa", 2240), ("pb", 2240)]);
        a.stop(&file);
        assert_eq!(file_stats(&env, &file).clocks, None, "{phc:?}");
        let log = server.end_log();
        let why = places(&log, CLOCKS_NOT_RECORDED);
        assert_eq!(why.len(), 1, "{phc:?}: {log:#?}");
        for part in reason {
            assert!(log[why[0]].contains(part), "{phc:?}: {}", log[why[0]]);
        }
        let first = places(&log, CLOCKS_FIRST).len();
        assert_eq!(first, usize::from(first_read), "{phc:?}: {log:#?}");
        assert!(places(&log, CLOCKS_LAST).is_empty(), "{phc:?}: {log:#?}");
    }
}

#[test]
fn one_port_has_no_clock_offsets() {
    let env = Env::with_clocks("pa=idle", "pa=0,0;pb=2000000,2000400");
    let (mut server, mut a) = env.client();
    let file = started_file(a.cmd(&start_line(&["pa"])));
    a.stop(&file);
    assert_eq!(file_stats(&env, &file).clocks, None);
    let log = server.end_log();
    assert!(places(&log, "port clocks").is_empty(), "{log:#?}");
}

#[test]
fn a_capture_ended_by_a_signal_writes_the_clock_offsets() {
    let env = Env::with_clocks("pb=net:B", "pa=100,200;pb=-400,-250");
    let (mut server, mut a) = env.client();
    let file = started_file(a.cmd(&start_line(&["pa", "pb"])));
    a.frames_reach(&[("pa", 2240), ("pb", 2240)]);
    assert_eq!(server.terminate().code(), Some(0));
    assert_eq!(
        file_stats(&env, &file).clocks,
        Some(ClockOffsets {
            start: vec![0, -500],
            stop: vec![0, -450],
            error_ns: 0,
        })
    );
}

#[test]
fn a_refused_start_leaves_no_clock_reading_behind() {
    let env = Env::with_clocks("pb=refuse:busy", "pa=0,0;pb=2000000,2000400");
    let (mut server, mut a) = env.client();
    error_msg(a.cmd(&start_line(&["pa", "pb"])), "start");
    let file = started_file(a.cmd(&start_line(&["pa"])));
    a.stop(&file);
    assert_eq!(file_stats(&env, &file).clocks, None);
    let log = server.end_log();
    assert!(places(&log, "port clocks").is_empty(), "{log:#?}");
}

/// An agent whose ports `pa` and `pb` stream without end, `pb` with the further modes
/// `pb`, and whose clocks have the further item `clocks`; GATE in either is the path of a file that
/// [`open_gate`] makes.
fn streaming(pb: &str, clocks: &str) -> Env {
    let mut env = Env::new("");
    let gate = env.dir.path().join("gate").display().to_string();
    env.fake_modes = format!("pa=loop;pb=net:B,loop{pb}").replace("GATE", &gate);
    env.fake_phc = format!("pa=0,0;pb=2000000,2000400{clocks}").replace("GATE", &gate);
    env
}

fn open_gate(env: &Env) {
    fs::write(env.dir.path().join("gate"), "").unwrap();
}

/// Waits until each of `ports` has `n` frames.
fn until_frames(c: &mut Client, ports: &[&str], n: u64) {
    until("the frames", || {
        let frames = c.running().frames;
        ports.iter().all(|p| frames[*p] >= n).then_some(())
    });
}

/// No reading before the last channel has its first frame; the second one after every recording
/// has ended.
#[test]
fn the_clocks_are_read_after_the_first_frames_and_after_the_recordings() {
    let env = streaming(",from:GATE", "");
    let mut server = env.serve();
    let mut c = server.connect();
    let file = started_file(c.cmd(&start_line(&["pa", "pb"])));
    until_frames(&mut c, &["pa"], 1000);
    assert_eq!(c.running().frames["pb"], 0);
    let log = server.log_now();
    assert!(places(log, "port clocks").is_empty(), "{log:#?}");
    open_gate(&env);
    until("the first reading", || {
        (!places(server.log_now(), CLOCKS_FIRST).is_empty()).then_some(())
    });
    assert_eq!(c.running().file, file, "it is made while the capture runs");
    assert!(matches!(c.cmd(&stop_line(&file)), Event::Stopped(_)));
    let offsets = file_stats(&env, &file).clocks.expect("both readings");
    assert_eq!(
        (offsets.start, offsets.stop),
        (vec![0, 2_000_000], vec![0, 2_000_400])
    );
    let log = server.end_log();
    for port in ["pa", "pb"] {
        assert_in_order(
            &log,
            &[
                &format!("port {port}: records"),
                CLOCKS_FIRST,
                &format!("port {port}: the end of its recording"),
                CLOCKS_LAST,
            ],
        );
    }
}

#[test]
fn a_channel_without_a_frame_gives_no_offsets() {
    let env = streaming(",idle", "");
    let mut server = env.serve();
    let mut c = server.connect();
    let file = started_file(c.cmd(&start_line(&["pa", "pb"])));
    until_frames(&mut c, &["pa"], 100);
    assert!(matches!(c.cmd(&stop_line(&file)), Event::Stopped(_)));
    assert_eq!(file_stats(&env, &file).clocks, None);
    let log = server.end_log();
    assert_eq!(places(&log, "port clocks").len(), 1, "{log:#?}");
    let why = &log[places(&log, CLOCKS_NOT_RECORDED)[0]];
    assert!(why.contains("port pb") && !why.contains("port pa"), "{why}");
}

/// A slow reading holds up neither the frames nor the answers: it lasts until the gate opens.
#[test]
fn frames_go_on_while_the_clocks_are_read() {
    let env = streaming("", ";wait:GATE");
    let mut server = env.serve();
    let mut c = server.connect();
    let file = started_file(c.cmd(&start_line(&["pa", "pb"])));
    // more than the queue to the file holds
    until_frames(&mut c, &["pa", "pb"], 3000);
    let log = server.log_now();
    assert!(places(log, CLOCKS_FIRST).is_empty(), "{log:#?}");
    open_gate(&env);
    until("the first reading", || {
        (!places(server.log_now(), CLOCKS_FIRST).is_empty()).then_some(())
    });
    let Event::Stopped(st) = c.cmd(&stop_line(&file)) else {
        panic!("not stopped")
    };
    let cap = env.capture(&file);
    let frames: u64 = st.totals.frames.values().sum();
    let written: usize = cap.channels.iter().map(|c| c.stamps.len()).sum();
    assert_eq!(written as u64, frames);
    assert!(cap.stats.unwrap().clocks.is_some());
}

/// The capture ends all the same and keeps its file, which then has no offsets.
#[test]
fn a_capture_may_end_while_the_clocks_are_read() {
    let env = streaming("", ";wait:GATE");
    let mut server = env.serve();
    let mut c = server.connect();
    let file = started_file(c.cmd(&start_line(&["pa", "pb"])));
    until_frames(&mut c, &["pa", "pb"], 1);
    let t0 = Instant::now();
    assert!(matches!(c.cmd(&stop_line(&file)), Event::Stopped(_)));
    assert!(t0.elapsed() < Duration::from_secs(6), "{:?}", t0.elapsed());
    assert_eq!(file_stats(&env, &file).clocks, None);
    let log = server.log_now();
    assert_eq!(places(log, CLOCKS_NOT_RECORDED).len(), 1, "{log:#?}");

    // the next one, ended by a signal
    let file = started_file(c.cmd(&start_line(&["pa", "pb"])));
    until_frames(&mut c, &["pa", "pb"], 1);
    assert_eq!(server.terminate().code(), Some(0));
    assert_eq!(file_stats(&env, &file).clocks, None);
}
