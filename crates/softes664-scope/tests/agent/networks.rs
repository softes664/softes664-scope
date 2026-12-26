// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Networks A and B of an End System that sends all the time: two recorders that begin and end at
//! different times.

use std::time::{SystemTime, UNIX_EPOCH};

use scope_core::model::Run;
use scope_file::synth;

use super::*;

/// Captures `pa` and `pb` with the further modes `pa` and `pb`, for `during` after the start was
/// answered, while the End System has been sending since before the agent ran. The recordings of both
/// ports are whole in the capture file, and the cards were set before the first recorder began and
/// put back after the last had ended. Gives the run and what the stop said.
#[track_caller]
fn captured(pa: &str, pb: &str, during: Duration) -> (Run, proto::Totals) {
    let mut env = Env::with_clocks("", "pa=0,0;pb=0,0");
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let since = i64::try_from(now.as_nanos()).unwrap();
    let tee = |port: &str| env.dir.path().join(format!("{port}.out"));
    env.fake_modes = format!(
        "pa=live:{since},tee:{}{pa};pb=live:{since},net:B,tee:{}{pb}",
        tee("pa").display(),
        tee("pb").display()
    );
    for port in ["pa", "pb"] {
        env.set_sys(port, "card", AUTO);
    }
    let (mut server, mut c) = env.client();
    // the table of both networks
    let start = start_line(&["pa", "pb"]).replace(&table_b64(), &b64(&synth::table_bytes()));
    let file = started_file(c.cmd(&start));
    thread::sleep(during);
    let totals = c.stop(&file).totals;

    let capture = env.capture(&file);
    for (i, port) in ["pa", "pb"].into_iter().enumerate() {
        let recorded = pcapng::read(&fs::read(tee(port)).unwrap()).unwrap();
        let (got, want) = (
            channel(&capture.channels[i]),
            channel(&recorded.channels[0]),
        );
        assert!(!want.0.is_empty(), "{port}");
        assert!(got == want, "{port}: {} of {}", got.0.len(), want.0.len());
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
    (
        scope_file::open(&env.captures().join(&file)).unwrap(),
        totals,
    )
}

/// The keys of the warnings of `run`.
fn warnings(run: &Run) -> Vec<&'static str> {
    run.warnings.iter().map(|w| w.kind.key()).collect()
}

/// Whichever network begins 1 s later or goes on 1 s longer: what the other one has alone is no
/// missing copy.
#[test]
fn networks_that_begin_and_end_at_different_times_miss_no_copy() {
    for (pa, pb) in [
        (",go_on_ms:0", ",setup_ms:1000,go_on_ms:1000"),
        (",setup_ms:1000,go_on_ms:1000", ""),
        (",go_on_ms:1000", ",setup_ms:1000"),
        (",setup_ms:1000", ",go_on_ms:1000"),
    ] {
        let (run, totals) = captured(pa, pb, Duration::from_secs(1));
        assert!(totals.failed.is_empty(), "{totals:?}");
        assert_eq!(warnings(&run), [""; 0], "{pa} {pb}");
    }
}

/// A frame that B misses while both record is reported, and nothing else.
#[test]
fn a_frame_missing_inside_the_common_time_is_reported() {
    // B began before the start was answered, so it records for longer than 1 s after that
    let pb = ",setup_ms:1000,miss_ms:1000";
    let (run, _) = captured("", pb, Duration::from_secs(2));
    assert_eq!(warnings(&run), ["copy_missing"]);
}

/// The recorder of A gives up: B goes on and ends whole, and the card of A waits for it.
#[test]
fn a_network_that_gives_up_leaves_the_other_whole() {
    let (run, totals) = captured(",exit_after:200", ",drops:2", Duration::from_secs(2));
    let failed: Vec<&String> = totals.failed.keys().collect();
    assert_eq!(failed, ["pa"]);
    assert_eq!((totals.drops["pa"], totals.drops["pb"]), (None, Some(2)));
    assert_eq!(totals.frames["pa"], 200);
    assert!(run.channels[1].frames.len() > 400);
}
