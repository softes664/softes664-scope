// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A card that cannot be put back after the capture: the stop fails, but the file the agent kept
//! whole is fetched all the same, and the capture ends with status 1.

use super::*;

/// `capture` of `es-1` with `args`, its card negotiating before and failing to be set once the
/// capture has started; stopped by Ctrl-C, or with `by_other` by another client, which releases its
/// reservation.
pub(super) fn capture_failing_put_back(env: &CaptureEnv, args: &[&str], by_other: bool) -> Ended {
    fs::write(env.cap0("card"), AUTO).unwrap();
    let mut cmd = capture(env, &env.unix());
    cmd.args(args);
    let mut job = Job::spawn(cmd);
    job.until("started");
    let mut other = Client::connect(env);
    other.recorded();
    fs::write(env.cap0("card.error"), libc::EIO.to_string()).unwrap();
    if by_other {
        other.release();
    } else {
        job.ctrl_c();
    }
    job.end()
}

#[test]
fn a_card_that_cannot_be_put_back_still_fetches_the_kept_file() {
    for (args, files, by_other) in [
        (&[][..], &["out.scope.pcapng"][..], false),
        (&["--pcap"], &["out.scope.pcapng", "out-A.pcap"], false),
        (&[], &["out.scope.pcapng"], true),
    ] {
        let env = CaptureEnv::new();
        let server = env.serve(FAST);
        let r = capture_failing_put_back(&env, args, by_other);
        assert_eq!(r.code, Some(1), "{args:?}: {}", r.stderr);
        assert!(
            r.stderr
                .contains("port cap0: its former setting is not back"),
            "{args:?}: {}",
            r.stderr
        );
        assert!(r.stderr.contains(": 2240 frames, "), "{}", r.stderr);
        assert!(r.stdout.contains("wrote "), "{args:?}: {}", r.stdout);
        for file in files {
            assert!(env.path(file).exists(), "{args:?} {file}: {}", r.stderr);
        }
        assert_eq!(fetched_frames(&env), 2240, "{args:?}");
        if args.is_empty() {
            assert!(!env.path("out-A.pcap").exists());
        } else {
            let pcap = scope_file::read(&env.path("out-A.pcap")).unwrap();
            assert_eq!(pcap.channels[0].stamps.len(), 2240, "{args:?}");
        }
        assert!(
            env.host_files().is_empty(),
            "{args:?}: {:?}",
            env.host_files()
        );
        drop(server);
        env.assert_no_leftovers();
    }
}

/// The port failed at the stop too: both are said, the port first; `--pcap` names it in the verdict.
#[test]
fn a_port_that_failed_is_said_beside_a_card_that_was_not_put_back() {
    let port = "port cap0: the recorder stopped: ";
    let card = "port cap0: its former setting is not back";
    let last = "not every card was put back (see above)";
    for (args, verdict) in [
        (&[][..], format!("softes664-scope capture: {last}")),
        (
            &["--pcap"],
            "softes664-scope capture: port cap0 failed: the recorder stopped: ".to_owned(),
        ),
    ] {
        let env = CaptureEnv::new();
        let _server = env.serve(&format!("{FAST},no_carrier"));
        let r = capture_failing_put_back(&env, args, false);
        assert_eq!(r.code, Some(1), "{args:?}: {}", r.stderr);
        let at = |what: &str| {
            let at = r.stderr.lines().position(|l| l.contains(what));
            at.unwrap_or_else(|| panic!("{args:?}, {what}: {}", r.stderr))
        };
        assert!(at(port) < at(card) && at(card) < at(last), "{}", r.stderr);
        assert_eq!(at(&verdict), at(last), "{args:?}: {}", r.stderr);
        let fetched = scope_file::read(&env.path("out.scope.pcapng")).unwrap();
        assert_eq!(fetched.channels[0].stamps.len(), 2240, "{args:?}");
        assert!(env.host_files().is_empty(), "{args:?}");
    }
}
