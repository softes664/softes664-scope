// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Networks A and B of an End System that sends all the time: two recorders that begin and end at
//! different times.

use std::time::{SystemTime, UNIX_EPOCH};

use scope_file::synth;

use super::*;

/// Captures `pa` and `pb` with the further modes `pa` and `pb`, for `during` after the start was
/// answered, while the End System has been sending since before the agent ran. The frames counted are
/// those of the recordings, and the cards were set before the first recorder began and put back after
/// the last had ended. Gives the capture and what the stop said.
#[track_caller]
fn captured(pa: &str, pb: &str, during: Duration) -> (Env, String, Finished) {
    let mut env = Env::with_clocks("", "pa=0,0;pb=0,0");
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let since = now.as_nanos();
    env.fake_modes = format!("pa=live:{since}{pa};pb=live:{since},net:B{pb}");
    for port in ["pa", "pb"] {
        env.set_sys(port, "card", AUTO);
    }
    let (mut server, mut c) = env.client();
    let capture = started(c.cmd(&start_line(&["pa", "pb"])));
    thread::sleep(during);
    let finished = c.stop(&capture);

    for (port, net) in [("pa", "A"), ("pb", "B")] {
        let recorded = env.frames(&capture, net).0.len() as u64;
        assert_ne!(recorded, 0, "{port}");
        assert_eq!(finished.frames[port], Some(recorded), "{port}");
    }
    let log = server.end_log();
    let place = |what: &str| {
        let found = log.iter().position(|l| l.contains(what));
        found.unwrap_or_else(|| panic!("{what:?} in {log:#?}"))
    };
    for one in ["pa", "pb"] {
        for other in ["pa", "pb"] {
            assert!(
                place(&format!("port {one}: set to"))
                    < place(&format!("{other}: agent-guard: recorder pid"))
            );
            assert!(
                place(&format!("port {one}: the end of its recording"))
                    < place(&format!("port {other}: its former setting is back"))
            );
        }
    }
    (env, capture, finished)
}

/// The time, the VL and the SN of each frame of A and of B, from when both record until one has ended.
fn while_both_record(run: &Run) -> [Vec<(i64, u16, u8)>; 2] {
    let frames = [0, 1].map(|c| &run.channels[c].frames);
    let from = frames.iter().map(|f| f[0].t_ns).max().unwrap();
    let ends = frames.iter().map(|f| f[f.len() - 1].t_ns);
    let common = from..=ends.min().unwrap();
    frames.map(|f| {
        let within = f.iter().filter(|f| common.contains(&f.t_ns));
        within.map(|f| (f.t_ns, f.vl, f.sn)).collect()
    })
}

/// Whichever network begins 1 s later or goes on 1 s longer: while both record they have the same
/// frames at the same times.
#[test]
fn networks_that_begin_and_end_at_different_times_have_the_same_frames_between() {
    for (pa, pb) in [
        (",go_on_ms:0", ",setup_ms:1000,go_on_ms:1000"),
        (",setup_ms:1000,go_on_ms:1000", ""),
        (",go_on_ms:1000", ",setup_ms:1000"),
        (",setup_ms:1000", ",go_on_ms:1000"),
    ] {
        let (env, capture, finished) = captured(pa, pb, Duration::from_secs(1));
        assert!(finished.failed.is_empty(), "{finished:?}");
        let run = env.run(&capture, "A", &synth::table_bytes());
        assert_eq!(run.facts, [], "{pa} {pb}");
        let [a, b] = while_both_record(&run);
        assert!(!a.is_empty() && a == b, "{pa} {pb}");
        let all: usize = run.channels.iter().map(|c| c.frames.len()).sum();
        assert!(all > a.len() + b.len(), "{pa} {pb}: they differ in time");
    }
}

/// A frame that B misses while both record is on A alone, and no other.
#[test]
fn a_frame_missing_inside_the_common_time_is_on_the_other_network() {
    // B began before the start was answered, so it records for longer than 1 s after that
    let pb = ",setup_ms:1000,miss_ms:1000";
    let (env, capture, _) = captured("", pb, Duration::from_secs(2));
    let run = env.run(&capture, "A", &synth::table_bytes());
    let [mut a, b] = while_both_record(&run);
    let missed = (0..b.len()).find(|&i| a[i] != b[i]).expect("a frame");
    a.remove(missed);
    assert!(a == b, "one frame at {missed}");
}

/// The recorder of A gives up: B goes on and ends whole, and the card of A waits for it.
#[test]
fn a_network_that_gives_up_leaves_the_other_whole() {
    let (env, capture, finished) = captured(",exit_after:200", ",drops:2", Duration::from_secs(2));
    let failed: Vec<&String> = finished.failed.keys().collect();
    assert_eq!(failed, ["pa"]);
    assert_eq!(
        (finished.drops["pa"], finished.drops["pb"]),
        (None, Some(2))
    );
    assert_eq!(finished.frames["pa"], Some(200));
    let run = env.run(&capture, "B", &synth::table_bytes());
    assert!(run.channels[1].frames.len() > 400);
}
