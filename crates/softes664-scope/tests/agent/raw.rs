// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The pcap of each port beside the capture file (`start` with `pcap`): the frames of the recorder,
//! the names, the locks, and the ports that failed.

use softes664_capture_agent::ends::Abort;

use super::*;

/// A `start` of `ports` at 100 Mb/s with the `tx_100` table and the pcaps.
pub(super) fn start_pcap(ports: &[&str]) -> String {
    let line = start_line(ports);
    format!("{},\"pcap\":true}}", line.strip_suffix('}').unwrap())
}

/// Where the stand-in recorder of `port` keeps a copy of its file.
pub(super) fn tee(env: &Env, port: &str) -> PathBuf {
    env.dir.path().join(format!("{port}.out"))
}

/// An env whose stand-in recorder has the modes of each port of `modes` and keeps a copy of its file
/// ([`tee`]).
pub(super) fn teed(modes: &[(&str, &str)]) -> Env {
    let mut env = Env::new("");
    let modes: Vec<String> = modes
        .iter()
        .map(|(port, m)| format!("{port}={m},tee:{}", tee(&env, port).display()))
        .collect();
    env.fake_modes = modes.join(";");
    env
}

/// The frames of a file that a recorder wrote.
fn recorded(file: &[u8]) -> Frames {
    channel(&pcapng::read(file).unwrap().channels[0])
}

/// The pcap of the port on network `net` of the capture `file`.
fn pcap_of(file: &str, net: &str) -> String {
    file.replace(".scope.pcapng", &format!("-{net}.pcap"))
}

/// Stamps and bytes of each frame of interface `i` of the capture file `file`.
fn frames_of(env: &Env, file: &str, i: usize) -> Frames {
    channel(&env.capture(file).channels[i])
}

/// Stamps and bytes of each frame of the pcap `name`.
fn pcap_frames(env: &Env, name: &str) -> Frames {
    channel(
        &scope_file::read(&env.captures().join(name))
            .unwrap()
            .channels[0],
    )
}

/// The pcap `name` is one of Ethernet frames with stamps in ns, and it and the interface `i` of the
/// capture file `file` have the frames and stamps that the recorder of `port` wrote; gives its size.
#[track_caller]
fn assert_pcap(env: &Env, file: &str, i: usize, port: &str, name: &str) -> u64 {
    let bytes = fs::read(env.captures().join(name)).unwrap();
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    assert_eq!((word(0), word(20)), (0xa1b2_3c4d, 1), "{name}");
    let written = recorded(&fs::read(tee(env, port)).unwrap());
    assert_eq!(pcap_frames(env, name), written, "{name}");
    assert_eq!(frames_of(env, file, i), written, "{file}");
    let lengths: usize = written.1.iter().map(Vec::len).sum();
    assert_eq!(bytes.len(), 24 + 16 * written.1.len() + lengths, "{name}");
    bytes.len() as u64
}

#[test]
fn the_pcap_of_a_port_has_the_frames_of_its_recorder() {
    // also when the agent finds blocks that are not whole yet
    for modes in ["nopace", "nopace,cut_writes"] {
        let env = teed(&[("cap0", modes)]);
        let (_server, mut a) = env.client();
        let file = started_file(a.cmd(&start_pcap(&["cap0"])));
        a.frames_reach(&[("cap0", 2240)]);
        let st = a.stop(&file);
        let name = pcap_of(&file, "A");
        let size = assert_pcap(&env, &file, 0, "cap0", &name);
        assert_eq!(st.totals.pcap, [proto::FileInfo { name, size }]);
        assert!(st.totals.failed.is_empty(), "{:?}", st.totals.failed);
        assert_eq!(frames_of(&env, &file, 0).0.len(), 2240);
    }
}

#[test]
fn each_port_has_its_pcap_named_by_its_network() {
    let env = teed(&[("pa", "nopace"), ("pb", "nopace,net:B,shift_ns:5000")]);
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_pcap(&["pa", "pb"])));
    a.frames_reach(&[("pa", 2240), ("pb", 2240)]);
    let st = a.stop(&file);
    let [na, nb] = [pcap_of(&file, "A"), pcap_of(&file, "B")];
    let sizes = [
        assert_pcap(&env, &file, 0, "pa", &na),
        assert_pcap(&env, &file, 1, "pb", &nb),
    ];
    let names: Vec<(String, u64)> = st
        .totals
        .pcap
        .into_iter()
        .map(|f| (f.name, f.size))
        .collect();
    assert_eq!(names, [(na, sizes[0]), (nb, sizes[1])]);
    let mut set = vec![file.clone(), pcap_of(&file, "A"), pcap_of(&file, "B")];
    set.sort();
    assert_eq!(env.files(), set);
}

/// A port whose recorder ends during the capture: its pcap ends with the last frame, the other port goes on, and the result names the failed port alone.
#[test]
fn a_port_that_ends_during_the_capture_has_its_pcap_up_to_its_end() {
    let env = teed(&[("pa", "nopace"), ("pb", "nopace,net:B,exit_after:100")]);
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_pcap(&["pa", "pb"])));
    a.frames_reach(&[("pa", 2240), ("pb", 100)]);
    let st = a.stop(&file);
    assert_pcap(&env, &file, 0, "pa", &pcap_of(&file, "A"));
    assert_pcap(&env, &file, 1, "pb", &pcap_of(&file, "B"));
    assert_eq!(pcap_frames(&env, &pcap_of(&file, "B")).0.len(), 100);
    let failed: Vec<&String> = st.totals.failed.keys().collect();
    assert_eq!(failed, ["pb"]);
    assert!(
        st.totals.failed["pb"].starts_with("the recorder stopped: "),
        "{st:?}"
    );
}

/// A recorder that ends well, its file without an end: the frames before are in both files, and the
/// port has failed at the stop.
#[test]
fn a_recording_without_its_end_names_the_port() {
    let env = teed(&[("cap0", "nopace,cut_end")]);
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_pcap(&["cap0"])));
    a.frames_reach(&[("cap0", 2240)]);
    let st = a.stop(&file).totals;
    assert_pcap(&env, &file, 0, "cap0", &pcap_of(&file, "A"));
    assert_eq!((st.frames["cap0"], st.drops["cap0"]), (2240, None));
    assert!(st.failed["cap0"].contains("has no end"), "{st:?}");
    assert!(scope_file::open(&env.captures().join(&file)).is_ok());
}

/// While the capture runs its pcap is locked like its file; then it is listed, fetched and deleted
/// by name.
#[test]
fn the_pcap_is_locked_while_the_capture_runs_then_fetched_and_deleted() {
    let env = teed(&[("cap0", "nopace")]);
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_pcap(&["cap0"])));
    let name = pcap_of(&file, "A");
    a.frames_reach(&[("cap0", 2240)]);
    assert_eq!(
        a.cmd(r#"{"cmd":"files"}"#),
        Event::Files { files: Vec::new() }
    );
    for cmd in ["fetch", "delete"] {
        let line = format!(r#"{{"cmd":"{cmd}","file":"{name}"}}"#);
        let msg = error_msg(a.cmd(&line), cmd);
        assert!(msg.contains("in use"), "{cmd}: {msg}");
    }
    let st = a.stop(&file);
    let Event::Files { files } = a.cmd(r#"{"cmd":"files"}"#) else {
        panic!("no files")
    };
    let listed: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
    let mut want = [file.as_str(), name.as_str()];
    want.sort_unstable();
    assert_eq!(listed, want);
    let size = assert_pcap(&env, &file, 0, "cap0", &name);
    assert_eq!(st.totals.pcap[0].size, size);
    assert_eq!(
        a.fetch(&name),
        fs::read(env.captures().join(&name)).unwrap()
    );
    assert_eq!(
        a.cmd(&delete_line(&name)),
        Event::Deleted { file: name.clone() }
    );
    assert_eq!(env.files(), [file]);
}

#[test]
fn names_outside_the_rule_are_refused() {
    let env = Env::new("cap0=idle");
    fs::create_dir_all(env.captures()).unwrap();
    for name in [
        "x-C.pcap",
        "x.pcap",
        "-A.pcap",
        ".x-A.pcap",
        "x-A.pcap.failed",
    ] {
        fs::write(env.captures().join(name), b"x").unwrap();
    }
    let (_server, mut a) = env.client();
    assert_eq!(
        a.cmd(r#"{"cmd":"files"}"#),
        Event::Files { files: Vec::new() }
    );
    for name in [
        "x-C.pcap",
        "x.pcap",
        "-A.pcap",
        ".x-A.pcap",
        "x-A.pcap.failed",
        "../x-A.pcap",
    ] {
        for cmd in ["fetch", "delete"] {
            let line = format!(r#"{{"cmd":"{cmd}","file":"{name}"}}"#);
            let msg = error_msg(a.cmd(&line), cmd);
            assert!(msg.contains("bad file name"), "{cmd} {name}: {msg}");
        }
    }
    // `stop` keeps the strict rule.
    let msg = error_msg(a.cmd(&stop_line("x-A.pcap")), "stop");
    assert!(msg.contains("no capture runs"), "{msg}");
}

#[test]
fn without_pcap_no_pcap_is_written() {
    let env = teed(&[("cap0", "nopace")]);
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_line(&["cap0"])));
    a.frames_reach(&[("cap0", 2240)]);
    let st = a.stop(&file);
    assert_eq!(st.totals.pcap, []);
    assert_eq!(env.files(), [file]);
}

#[test]
fn a_refused_start_leaves_no_pcap() {
    let env = Env::new("pa=idle;pb=refuse:no such mode");
    let (_server, mut a) = env.client();
    let msg = error_msg(a.cmd(&start_pcap(&["pa", "pb"])), "start");
    assert!(msg.contains("pb"), "{msg}");
    assert!(env.files().is_empty(), "{:?}", env.files());
}

/// The agent ends at a signal: the pcap is finished with the capture file, not set aside.
#[test]
fn a_signal_finishes_the_pcap() {
    let env = teed(&[("cap0", "nopace")]);
    let (mut server, mut a) = env.client();
    let file = started_file(a.cmd(&start_pcap(&["cap0"])));
    a.frames_reach(&[("cap0", 2240)]);
    assert!(server.terminate().success());
    let name = pcap_of(&file, "A");
    let mut set = vec![file.clone(), name.clone()];
    set.sort();
    assert_eq!(env.files(), set);
    assert_pcap(&env, &file, 0, "cap0", &name);
}

/// Recorders that end badly at the stop: the stop says so, with their causes and without drops, also
/// without `pcap`.
#[test]
fn a_recorder_that_ends_badly_at_the_stop_is_a_failed_port() {
    let env = Env::new("pa=idle,no_carrier;pb=idle,net:B,drops:2");
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_line(&["pa", "pb"])));
    let st = a.stop(&file).totals;
    assert_eq!((st.drops["pa"], st.drops["pb"]), (None, Some(2)));
    let failed: Vec<&String> = st.failed.keys().collect();
    assert_eq!(failed, ["pa"]);
    let why = format!("the recorder stopped: {}", Abort::NoCarrierAtEnd);
    assert_eq!(st.failed["pa"], why);
}
