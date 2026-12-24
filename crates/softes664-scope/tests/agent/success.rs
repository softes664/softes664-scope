// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Success cases: hello, the port and table lists, captures through the stop, and files, fetch
//! and delete.

use super::*;

#[test]
fn hello() {
    let env = Env::new("");
    let (_server, mut a) = env.client();
    assert_eq!(
        a.cmd(r#"{"cmd":"hello"}"#),
        Event::Hello {
            version: env!("CARGO_PKG_VERSION").into(),
            proto: proto::PROTO
        }
    );
}

#[test]
fn list_shows_the_links() {
    let env = Env::new("");
    let (_server, mut a) = env.client();
    let Event::Ports { ports } = a.cmd(r#"{"cmd":"list"}"#) else {
        panic!("no ports")
    };
    let names: Vec<&str> = ports.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["cap0", "pa", "pb", "down", "gone", "killp"]);
    let by = |n: &str| ports.iter().find(|p| p.name == n).unwrap();
    let cap0 = by("cap0");
    assert_eq!(
        (cap0.end_system.as_str(), cap0.network),
        ("es-1", proto::Network::A)
    );
    assert!(cap0.link);
    assert_eq!(by("pb").network, proto::Network::B);
    assert!(by("pa").link);
    assert!(!by("down").link);
    assert!(!by("gone").link, "a port that the host lacks");
}

/// The dialog asks every second, also while a capture runs: a tcpdump that hangs must not hold the
/// agent up.
#[test]
fn list_runs_no_tcpdump() {
    let env = Env::new("cap0=list_hang;pa=list_hang");
    let (_server, mut a) = env.client();
    let t0 = Instant::now();
    assert!(matches!(a.cmd(r#"{"cmd":"list"}"#), Event::Ports { .. }));
    let took = t0.elapsed();
    assert!(took < Duration::from_secs(3), "{took:?}");
}

#[test]
fn tables_lists_the_tables_under_a_root() {
    let env = Env::new("");
    fs::copy(
        data("tx_100.table.bin"),
        env.root().join("es_tx_100.table.bin"),
    )
    .unwrap();
    fs::write(env.root().join("notes.txt"), "not a table").unwrap();
    let (_server, mut a) = env.client();
    let Event::Tables { tables } = a.cmd(r#"{"cmd":"tables"}"#) else {
        panic!("no tables")
    };
    assert_eq!(tables.len(), 1, "{tables:?}");
    let want = fs::canonicalize(env.root().join("es_tx_100.table.bin")).unwrap();
    assert_eq!(Path::new(&tables[0].path), want);
    assert_eq!(tables[0].size, 1752);
    assert!(tables[0].mtime > 1_700_000_000, "{tables:?}");
}

#[test]
fn status_shows_the_running_capture_and_the_last_one() {
    let status = |a: &mut Client| {
        let (mut captures, mut last) = a.status();
        assert!(
            captures.len() <= 1 && last.len() <= 1,
            "{captures:?} {last:?}"
        );
        (captures.pop(), last.pop())
    };
    let env = Env::new("pb=net:B,exit_after:100");
    let (_server, mut a) = env.client();
    assert_eq!(status(&mut a), (None, None));

    let file = started_file(a.cmd(&start_line(&["pa", "pb"])));
    let msg = a.error();
    a.frames_reach(&[("pa", 2240), ("pb", 100)]);
    let (capture, last) = status(&mut a);
    let c = capture.expect("a running capture");
    assert_eq!((&c.file, last), (&file, None));
    assert_eq!(
        (c.end_system.as_str(), &c.ports[..]),
        ("es-2", &["pa".to_owned(), "pb".into()][..])
    );
    assert_eq!((c.frames["pa"], c.frames["pb"]), (2240, 100));
    assert!(c.bytes > 0 && c.elapsed_ms > 0, "{c:?}");
    assert_eq!(c.errors, [msg]);
    assert!(status(&mut a).0.unwrap().elapsed_ms >= c.elapsed_ms);

    let st = a.stop(&file);
    let last = proto::Finished {
        file,
        end_system: "es-2".into(),
        outcome: proto::Outcome::Done(st.totals),
    };
    assert_eq!(status(&mut a), (None, Some(last)));
}

#[test]
fn capture_stop_files_fetch_delete() {
    let env = Env::new("");
    let (_server, mut a) = env.client();
    let (file, size) = capture_and_stop(&mut a);
    let path = env.captures().join(&file);
    let bytes = fs::read(&path).unwrap();
    assert_eq!(size, bytes.len() as u64);

    assert_capture_file(&path, &bytes);
    files_fetch_delete(&mut a, &file, &path, &bytes);
}

/// Captures port `cap0` through `a` until all of `tx_100`'s frames are in, then stops; returns
/// the file and the size the agent reports.
fn capture_and_stop(a: &mut Client) -> (String, u64) {
    let file = started_file(a.cmd(&start_line(&["cap0"])));
    assert!(file.ends_with("Z-es-1.scope.pcapng"), "{file}");
    assert_eq!(file.len(), "20261211T101500Z-es-1.scope.pcapng".len());
    a.frames_reach(&[("cap0", 2240)]);
    let st = a.stop(&file);
    assert_eq!(st.file, file);
    assert_eq!(st.totals.frames["cap0"], 2240);
    assert_eq!(st.totals.drops["cap0"], Some(0));
    (file, st.totals.size)
}

/// Checks the captured file at `path` (its `bytes`): `tx_100`'s frames, no value of a console log,
/// network A, the table, the stats; and that it opens as a run without a warning.
fn assert_capture_file(path: &Path, bytes: &[u8]) {
    let cap = pcapng::read(bytes).unwrap();
    let meta = cap.meta.clone().unwrap();
    assert_eq!(meta.lb_source, None);
    assert_eq!((meta.lb_a_ns, meta.lb_b_ns), (None, None));
    assert_eq!(meta.tpm, None);
    assert_eq!(meta.board.as_deref(), Some("es-1"));
    assert_eq!(meta.note.as_deref(), Some("t"));
    assert_eq!(meta.speed_mbps, Some(100), "the speed of the start");
    assert!(meta.start_utc_ns.is_some());
    assert_eq!(meta.periods, None, "no periods in the start");
    assert_eq!(cap.table, Some(fs::read(data("tx_100.table.bin")).unwrap()));
    let stats = cap.stats.clone().expect("stats block");
    assert_eq!(stats.frames, [2240]);
    assert_eq!(stats.drops, [0]);
    assert!(stats.stop_utc_ns.is_some());
    assert_eq!(cap.channels.len(), 1);
    assert_eq!(cap.channels[0].iface, "cap0");
    assert_eq!(cap.channels[0].net, Some(Net::A));
    let (stamps, frames) = tx_100_frames();
    let c = &cap.channels[0];
    assert_eq!(c.stamps, stamps);
    for (r, f) in c.ranges.iter().zip(&frames) {
        assert_eq!(&c.data[r.start..r.end], f.as_slice());
    }
    let run = scope_file::open(path).unwrap();
    assert_eq!(run.meta.periods, None);
    assert_eq!(run.channels.len(), 1);
    assert_eq!(run.channels[0].frames.len(), 2240);
    assert!(run.table.is_some());
    assert_eq!(run.allowed_jitter_ns(Net::A), Some(196_960));
    assert_eq!(run.warnings, [], "a capture has no console log to miss");
}

/// Lists the agent's files (the one `file`, of `bytes`), fetches it, deletes it, and checks that
/// `path` is gone and the list is empty.
fn files_fetch_delete(a: &mut Client, file: &str, path: &Path, bytes: &[u8]) {
    let Event::Files { files } = a.cmd(r#"{"cmd":"files"}"#) else {
        panic!("no files")
    };
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, file);
    assert_eq!(files[0].size, bytes.len() as u64);
    assert_eq!(a.fetch(file), bytes);
    assert_eq!(
        a.cmd(&format!(r#"{{"cmd":"delete","file":"{file}"}}"#)),
        Event::Deleted {
            file: file.to_owned()
        }
    );
    assert!(!path.exists());
    assert_eq!(
        a.cmd(r#"{"cmd":"files"}"#),
        Event::Files { files: Vec::new() }
    );
}

#[test]
fn idle_port_starts_and_stops_with_zero_frames() {
    let env = Env::new("cap0=idle");
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_line(&["cap0"])));
    let proto::Totals { frames, drops, .. } = a.stop(&file).totals;
    assert_eq!(frames["cap0"], 0);
    assert_eq!(drops["cap0"], Some(0));
    let path = env.captures().join(&file);
    let cap = pcapng::read(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(cap.stats.unwrap().frames, [0]);
    assert!(scope_file::open(&path).is_ok());
}

#[test]
fn periods_of_the_start_reach_the_file() {
    let env = Env::new("cap0=idle");
    let (_server, mut a) = env.client();
    let line = format!(
        r#"{{"cmd":"start","ports":["cap0"],"table_b64":"{}","speed_mbps":100,"periods":40}}"#,
        table_b64()
    );
    let file = started_file(a.cmd(&line));
    a.stop(&file);
    let path = env.captures().join(&file);
    let cap = pcapng::read(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(cap.meta.unwrap().periods, Some(40));
    let run = scope_file::open(&path).unwrap();
    assert_eq!(run.meta.periods, Some(40));
}
