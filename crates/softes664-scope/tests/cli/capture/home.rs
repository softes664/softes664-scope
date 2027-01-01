// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What a `capture` leaves here, and what the scripts of softes664 read of it: the call they make, word
//! for word, with its files, status and output.

use super::*;

/// The files of a capture of channel A as the scripts call it, all there is of a good one.
const FILES: [&str; 3] = ["out-A.pcap", "out-A.pcapng", "out.capture.json"];

/// The call of the scripts, with the arguments `more` after it.
fn as_the_scripts_call_it(env: &CaptureEnv, more: &[&str]) -> std::process::Command {
    let mut cmd = env.command();
    cmd.args(["capture", "--host", &env.unix(), "--end-system", "es-1"])
        .args(["--channel", "A", "--speed", "100", "--pcap", "--recording"])
        .arg("-o")
        .arg(env.path("out.scope.pcapng"))
        .args(more);
    cmd
}

/// The capture of the scripts with the stand-in recorder `fake`, until `ready` gives true and then one
/// SIGTERM, or the end of its reservation.
#[track_caller]
fn run_of_the_scripts(
    fake: &str,
    ready: fn(&Value) -> bool,
    released: bool,
) -> (CaptureEnv, Ended) {
    let env = CaptureEnv::new();
    let _server = env.serve(fake);
    fs::write(env.cap0("card"), AUTO).unwrap();
    let mut job = Job::spawn(as_the_scripts_call_it(&env, &[]));
    job.until("started ");
    let mut other = Client::connect(&env);
    let deadline = Instant::now() + WAIT;
    loop {
        let run = other.running();
        if ready(&run) {
            break;
        }
        assert!(Instant::now() < deadline, "{run}");
        thread::sleep(Duration::from_millis(20));
    }
    if released {
        other.release();
    } else {
        job.signal(libc::SIGTERM);
    }
    let r = job.end();
    assert!(r.stderr.lines().any(|l| l.starts_with("started ")));
    assert_eq!(env.card(), AUTO, "auto-negotiation is back");
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
    (env, r)
}

/// All 2240 frames are in.
fn whole(run: &Value) -> bool {
    run["frames"]["cap0"] == 2240
}

/// The drops in the line `stopped ..., drops: PORT N`, as the scripts look for them.
#[track_caller]
fn drops(r: &Ended) -> &str {
    let line = r.stderr.lines().find(|l| l.starts_with("stopped "));
    let line = line.unwrap_or_else(|| panic!("{}", r.stderr));
    line.rsplit_once(", drops: cap0 ").expect(line).1
}

/// The reason of the status, on the last line.
fn last_line(r: &Ended) -> &str {
    let last = r.stderr.lines().last().unwrap();
    last.strip_prefix("softes664-scope capture: ")
        .unwrap_or(last)
}

#[test]
fn a_good_capture_of_the_scripts() {
    let (env, r) = run_of_the_scripts(FAST, whole, false);
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    assert_eq!(drops(&r), "0");
    assert!(!r.stderr.contains(" was stopped elsewhere "));
    assert_eq!(env.outputs(), FILES);
    let pcap = scope_file::read(&env.path("out-A.pcap")).unwrap();
    let recorded = fetched(&env);
    assert_eq!(pcap.channels[0].stamps, recorded.channels[0].stamps);
    assert!(pcap.channels[0].data == recorded.channels[0].data);
    assert_eq!(recorded.meta.board.as_deref(), Some("es-1"));
}

/// A known number of lost frames is left to them: status 0.
#[test]
fn drops_are_told_to_the_scripts() {
    let (env, r) = run_of_the_scripts("cap0=nopace,drops:3", whole, false);
    assert_eq!((r.code, drops(&r)), (Some(0), "3"), "{}", r.stderr);
    assert_eq!(env.outputs(), FILES);
}

#[test]
fn a_bad_capture_tells_the_scripts_why() {
    let failed = |run: &Value| run["errors"].as_array().is_some_and(|e| !e.is_empty());
    for (fake, ready, why) in [
        // the block of the totals is cut
        (
            "cap0=nopace,cut_end",
            whole as fn(&Value) -> bool,
            "the drops of port cap0 are unknown",
        ),
        (
            "cap0=exit_after:10",
            failed,
            "port cap0 failed: the recorder stopped: ",
        ),
    ] {
        let (env, r) = run_of_the_scripts(fake, ready, false);
        assert_eq!((r.code, drops(&r)), (Some(1), "unknown"), "{}", r.stderr);
        assert!(last_line(&r).contains(why), "{fake}: {}", r.stderr);
        assert!(!env.path("out.scope.pcapng").exists());
        let pcap = fs::metadata(env.path("out-A.pcap")).unwrap();
        assert!(pcap.len() > 24, "{fake}: the frames up to there");
    }
}

/// The files are good; the scripts look for the words.
#[test]
fn a_capture_stopped_elsewhere_tells_the_scripts_so() {
    let (env, r) = run_of_the_scripts(FAST, whole, true);
    assert_eq!((r.code, drops(&r)), (Some(0), "0"), "{}", r.stderr);
    assert!(r.stderr.contains(" was stopped elsewhere "), "{}", r.stderr);
    assert_eq!(env.outputs(), FILES);
}

/// Without `-o` each capture gets a new folder with all its files, which `info` opens by the recording.
#[test]
fn a_capture_gets_a_folder_of_its_own() {
    let env = CaptureEnv::new();
    let _server = env.serve(FAST);
    let mut cmd = env.command();
    cmd.args(["capture", "--host", &env.unix(), "--seconds", "1"])
        .args(["--periods", "24", "--table"])
        .arg(data().join("tx_100.table.bin"));
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    let captures = env.path("user/Documents/softes664-scope/captures");
    let folders: Vec<PathBuf> = fs::read_dir(&captures)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    let [folder] = &folders[..] else {
        panic!("{folders:?}")
    };
    let stem = folder.file_name().unwrap().to_str().unwrap();
    assert!(r.stderr.contains(&format!("started {stem};")));
    let mut files: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    let ends = ["-A.pcapng", ".capture.json", ".table.bin", ".user.json"];
    assert_eq!(files, ends.map(|end| format!("{stem}{end}")));
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());

    let last = r.stdout.lines().last().unwrap();
    let recording = folder.join(&files[0]);
    let wrote = format!("wrote {}: ", recording.display());
    assert!(last.starts_with(&wrote), "{last}");
    let info = scope().args(["info", "--json"]).arg(&recording).output();
    let info: Value = serde_json::from_slice(&info.unwrap().stdout).unwrap();
    assert_eq!(info["board"], "es-1", "{info}");
    assert_eq!(info["speed_mbps"], 100);
    // by the table that lies there
    assert_eq!(info["channels"][0]["vls"][0]["bag_ns"], 8_000_000);
}

/// The connection is lost at the stop: the table is here, under the name that goes with the recording.
#[test]
fn the_table_is_kept_when_the_connection_is_lost() {
    let (env, _, r) = scripted(&[("status", RUNNING), ("stop", CLOSE)]);
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert_eq!(env.outputs(), ["out.table.bin"]);
    let table = fs::read(data().join("tx_100.table.bin")).unwrap();
    assert_eq!(fs::read(env.path("out.table.bin")).unwrap(), table);
}

/// The agent could not write its note: the capture is good without it. The reason is said when the result
/// has one.
#[test]
fn a_missing_note_is_only_said() {
    let with_reason = STOPPED.trim_end().strip_suffix('}').unwrap();
    let with_reason = format!("{with_reason},\"missing\":{{\"note\":\"a stalled disk\"}}}}\n");
    for (stopped, why) in [(STOPPED, ""), (with_reason.leak(), " (a stalled disk)")] {
        let (env, cmds, r) = scripted(&[
            ("status", RUNNING),
            ("stop", stopped),
            ("fetch", NO_NOTE),
            ("fetch", FILE),
        ]);
        assert_eq!(r.code, Some(0), "{}", r.stderr);
        let said = format!("note of x is missing: the viewer cannot line up A and B{why}");
        assert!(r.stderr.lines().any(|l| l.ends_with(&said)), "{}", r.stderr);
        assert_eq!(env.outputs(), ["out-A.pcapng", "out.table.bin"]);
        assert_eq!(cmds.iter().filter(|c| *c == "delete").count(), 1);
    }
}

/// The note names B, of which the recorder left nothing.
#[test]
fn a_channel_without_a_recording_is_said() {
    let of_both = data_of(&note(&[(Net::A, "cap0"), (Net::B, "cap1")]));
    let of_both = String::from_utf8(of_both).unwrap();
    let (_, cmds, r) = scripted(&[
        ("status", RUNNING),
        ("stop", STOPPED),
        ("fetch", of_both.leak()),
        ("fetch", FILE),
    ]);
    let said = "warning: not every channel has a recording";
    assert!(r.stderr.contains(said), "{}", r.stderr);
    assert_eq!(cmds.iter().filter(|c| *c == "delete").count(), 2);
}

/// Files of another capture under the name of `-o`, which a reader would take for this one's: refused
/// before the agent is asked, though this capture would not write them.
#[test]
fn files_of_another_capture_are_in_the_way() {
    for old in ["out-B.pcapng", "out.table.bin", "out.user.json"] {
        let env = CaptureEnv::new();
        fs::write(env.path(old), b"old").unwrap();
        let r = Job::spawn(as_the_scripts_call_it(&env, &["--seconds", "0"])).end();
        assert_eq!(r.code, Some(1), "{}", r.stderr);
        let want = format!("{}: exists", env.path(old).display());
        assert_eq!(last_line(&r), want);
        assert_eq!(env.outputs(), [old]);
        assert_eq!(fs::read(env.path(old)).unwrap(), b"old");
    }
}

/// `--table` names the file that lies there already: it is taken as it is, and stays when the copy fails.
#[test]
fn the_very_table_may_lie_there() {
    let table = fs::read(data().join("tx_100.table.bin")).unwrap();
    let lost = "{\"ev\":\"daclose";
    for (fetches, code, files) in [
        (
            &[("fetch", FILE)][..],
            0,
            &["out-A.pcapng", "out.capture.json", "out.table.bin"][..],
        ),
        (&[("fetch", lost)], 1, &["out.table.bin"]),
        (
            &[("fetch", NO_NOTE), ("fetch", NO_RECORDING)],
            1,
            &["out.table.bin"],
        ),
    ] {
        let env = CaptureEnv::new();
        fs::write(env.path("out.table.bin"), &table).unwrap();
        let begin = [("status", RUNNING), ("stop", STOPPED)];
        let _agent = Scripted::serve(&env, &[&begin, fetches].concat());
        let mut cmd = env.command();
        cmd.args(["capture", "--host", &env.unix(), "--seconds", "0"])
            .arg("--table")
            .arg(env.path("out.table.bin"))
            .arg("-o")
            .arg(env.path("out.scope.pcapng"));
        let r = Job::spawn(cmd).end();
        assert_eq!(r.code, Some(code), "{}", r.stderr);
        assert_eq!(env.outputs(), files);
        assert_eq!(fs::read(env.path("out.table.bin")).unwrap(), table);
    }
}

/// The process whose command line holds `what`, which this test's server has started, is killed.
#[track_caller]
pub(super) fn kill(env: &CaptureEnv, what: &str) {
    let all = env.leftovers();
    let is_it = |p: &&String| p.contains(what) && !p.contains("agent-guard");
    let line = all.iter().find(is_it);
    let line = line.unwrap_or_else(|| panic!("no {what}: {all:?}"));
    let pid = line.split_whitespace().next().unwrap();
    let mut cmd = std::process::Command::new("kill");
    assert!(cmd.args(["-KILL", pid]).status().unwrap().success());
}

/// What holds the lock of the port after its recorder, as one would that no signal ends.
const HOLDER: &str = " held cap0";

/// A capture whose recorder outlives the stop, as far as the wait for it.
fn outlived(env: &CaptureEnv) -> Job {
    let mut job = Job::spawn(capture(env, &env.unix()));
    job.until("started");
    kill(env, "/recorder --interface cap0 ");
    job.ctrl_c();
    job.until("waiting for a recorder");
    job
}

#[test]
fn a_recorder_that_outlives_the_stop_is_waited_for() {
    let env = CaptureEnv::new();
    let server = env.serve_killing("cap0=idle,stuck", 300);
    let job = outlived(&env);
    kill(&env, HOLDER);
    let r = job.end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(
        last_line(&r).starts_with("port cap0 failed: "),
        "{}",
        r.stderr
    );
    let want = ["out-A.pcapng.failed", "out.capture.json", "out.table.bin"];
    assert_eq!(env.outputs(), want, "{}", r.stderr);
    drop(server);
    env.assert_no_leftovers();
}

#[test]
fn a_recorder_that_goes_on_keeps_the_files_on_the_agent() {
    let env = CaptureEnv::new();
    let server = env.serve_killing("cap0=idle,stuck", 300);
    let r = outlived(&env).end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    let last = last_line(&r);
    assert!(last.contains("has not ended yet; the files of "), "{last}");
    assert!(last.ends_with(" stay on the agent"), "{last}");
    assert_eq!(env.outputs(), ["out.table.bin"]);
    assert_ne!(env.host_files(), [""; 0]);
    kill(&env, HOLDER);
    drop(server);
    env.assert_no_leftovers();
}
