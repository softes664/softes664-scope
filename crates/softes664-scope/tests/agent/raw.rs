// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! tcpdump's own pcap beside the capture file (`start` with `pcap`): the bytes tcpdump put out, the
//! names, the locks, and the ports that failed.

use super::*;

/// A `start` of `ports` at 100 Mb/s with the `tx_100` table and tcpdump's own pcap.
fn start_pcap(ports: &[&str]) -> String {
    let line = start_line(ports);
    format!("{},\"pcap\":true}}", line.strip_suffix('}').unwrap())
}

/// Where the fake tcpdump of `port` keeps a copy of what it put out.
fn tee(env: &Env, port: &str) -> PathBuf {
    env.dir.path().join(format!("{port}.out"))
}

/// An env whose fake tcpdump has the modes of each port of `modes` and keeps a copy of what it
/// puts out ([`tee`]).
fn teed(modes: &[(&str, &str)]) -> Env {
    let mut env = Env::new("");
    let modes: Vec<String> = modes
        .iter()
        .map(|(port, m)| format!("{port}={m},tee:{}", tee(&env, port).display()))
        .collect();
    env.fake_modes = modes.join(";");
    env
}

/// The pcap of the port on network `net` of the capture `file`.
fn pcap_of(file: &str, net: &str) -> String {
    file.replace(".scope.pcapng", &format!("-{net}.pcap"))
}

/// Stamps and bytes of each frame of interface `i` of the capture file `file`.
fn frames_of(env: &Env, file: &str, i: usize) -> (Vec<i64>, Vec<Vec<u8>>) {
    let cap = env.capture(file);
    let c = &cap.channels[i];
    let r = c.ranges.iter();
    let frames = r.map(|r| c.data[r.start..r.end].to_vec());
    (c.stamps.clone(), frames.collect())
}

/// Stamps and bytes of each frame of the pcap `name`.
fn pcap_frames(env: &Env, name: &str) -> (Vec<i64>, Vec<Vec<u8>>) {
    let src = scope_file::read(&env.captures().join(name)).unwrap();
    let c = &src.channels[0];
    let frames = c.ranges.iter().map(|r| c.data[r.start..r.end].to_vec());
    (c.stamps.clone(), frames.collect())
}

/// The pcap `name` holds the bytes the fake tcpdump of `port` put out, and the frames and stamps of
/// interface `i` of the capture file `file`; gives its size.
#[track_caller]
fn assert_pcap(env: &Env, file: &str, i: usize, port: &str, name: &str) -> u64 {
    let bytes = fs::read(env.captures().join(name)).unwrap();
    assert_eq!(bytes, fs::read(tee(env, port)).unwrap(), "{name}");
    assert_eq!(pcap_frames(env, name), frames_of(env, file, i), "{name}");
    bytes.len() as u64
}

#[test]
fn the_pcap_of_a_port_is_what_tcpdump_put_out() {
    let env = teed(&[("cap0", "nopace")]);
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

/// A port whose tcpdump ends during the capture: its pcap ends where tcpdump's output ended, the
/// other port goes on, and the result names the failed port alone.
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
    assert!(st.totals.failed["pb"].contains("exit status: 1"), "{st:?}");
}

/// The last record cut: the pcap ends with the piece tcpdump wrote, the capture file has whole
/// records only.
#[test]
fn a_cut_record_ends_the_pcap_and_names_the_port() {
    let env = teed(&[("cap0", "cut_record")]);
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_pcap(&["cap0"])));
    a.error();
    let st = a.stop(&file);
    let name = pcap_of(&file, "A");
    let bytes = fs::read(env.captures().join(&name)).unwrap();
    assert_eq!(bytes, fs::read(tee(&env, "cap0")).unwrap());
    assert_eq!(bytes.len(), 24 + 16 + 10);
    assert_eq!(frames_of(&env, &file, 0).0.len(), 0);
    assert!(scope_file::open(&env.captures().join(&file)).is_ok());
    assert!(
        st.totals.failed["cap0"].contains("inside a record"),
        "{st:?}"
    );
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
    assert_eq!(a.fetch(&name), fs::read(tee(&env, "cap0")).unwrap());
    assert_eq!(
        st.totals.pcap[0].size,
        fs::metadata(tee(&env, "cap0")).unwrap().len()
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
    let env = Env::new("pa=idle;pb=fail_start");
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

/// A tcpdump that ends with an error at the stop, or whose drops are unknown: the stop says so
/// (the former as a failed port), also without `pcap`.
#[test]
fn a_tcpdump_that_ends_badly_at_the_stop_is_a_failed_port() {
    let env = Env::new("pa=idle,stop_exit:3;pb=idle,net:B,no_summary");
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_line(&["pa", "pb"])));
    let st = a.stop(&file).totals;
    assert_eq!((st.drops["pa"], st.drops["pb"]), (Some(0), None));
    let failed: Vec<&String> = st.failed.keys().collect();
    assert_eq!(failed, ["pa"]);
    assert!(st.failed["pa"].contains("exit status: 3"), "{st:?}");
}
