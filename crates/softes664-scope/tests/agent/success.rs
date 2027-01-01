// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Success cases: hello, the port list, captures through the stop, and files, fetch
//! and delete.

use scope_core::model::Net;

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

    let capture = started(a.cmd(&start_line(&["pa", "pb"])));
    let msg = a.error();
    a.frames_reach(&[("pa", 2240), ("pb", 100)]);
    let (run, last) = status(&mut a);
    let c = run.expect("a running capture");
    assert_eq!((&c.capture, last), (&capture, None));
    assert_eq!(
        (c.end_system.as_str(), &c.ports[..]),
        ("es-2", &["pa".to_owned(), "pb".into()][..])
    );
    assert_eq!((c.frames["pa"], c.frames["pb"]), (Some(2240), Some(100)));
    assert!(c.size > 0 && c.elapsed_ms > 0, "{c:?}");
    assert_eq!(c.errors, [msg]);
    assert!(status(&mut a).0.unwrap().elapsed_ms >= c.elapsed_ms);

    let st = a.stop(&capture);
    assert_eq!((&st.capture, &*st.end_system), (&capture, "es-2"));
    assert_eq!(status(&mut a), (None, Some(st)));
}

/// The recording has the frames of `tx_100`, and with the note and a table beside it opens as a run
/// without a warning.
#[test]
fn capture_stop_files_fetch_delete() {
    let env = Env::new("");
    let (_server, mut a) = env.client();
    let capture = started(a.cmd(&start_line(&["cap0"])));
    assert!(capture.ends_with("Z-es-1"), "{capture}");
    assert_eq!(capture.len(), "20261211T101500Z-es-1".len());
    a.frames_reach(&[("cap0", 2240)]);
    let st = a.stop(&capture);
    assert_eq!(st.capture, capture);
    assert_eq!(st.frames["cap0"], Some(2240));
    assert_eq!(st.drops["cap0"], Some(0));
    assert_eq!(env.files(), files_of(&capture, &["A"]));
    assert_eq!(env.frames(&capture, "A"), tx_100_frames());
    files_fetch_delete(&mut a, &env, &capture, st.size());
}

/// Lists the agent's files, those of `capture` with a recording of `size` bytes, fetches the recording,
/// and deletes all of them; what was fetched lies by itself then and is opened.
fn files_fetch_delete(a: &mut Client, env: &Env, capture: &str, size: u64) {
    let names = files_of(capture, &["A"]);
    let Event::Files { files } = a.cmd(r#"{"cmd":"files"}"#) else {
        panic!("no files")
    };
    let listed: Vec<&String> = files.iter().map(|f| &f.name).collect();
    assert_eq!(listed, names.iter().collect::<Vec<_>>());
    assert_eq!(files[0].size, size);
    let here = tempfile::tempdir().unwrap();
    for (name, file) in names.iter().zip(&files) {
        let bytes = a.fetch(name);
        assert_eq!(bytes, fs::read(env.captures().join(name)).unwrap());
        assert_eq!(bytes.len() as u64, file.size, "{name}");
        fs::write(here.path().join(name), bytes).unwrap();
        let file = name.clone();
        assert_eq!(a.cmd(&delete_line(name)), Event::Deleted { file });
        assert!(!env.captures().join(name).exists());
    }
    assert_eq!(
        a.cmd(r#"{"cmd":"files"}"#),
        Event::Files { files: Vec::new() }
    );
    fs::write(here.path().join(format!("{capture}.table.bin")), table()).unwrap();
    assert_run(&scope_file::open(&here.path().join(&names[0])).unwrap());
}

/// `run` is that of all of `tx_100` on network A of `es-1`, with its table and what the note says.
fn assert_run(run: &Run) {
    let meta = &run.meta;
    assert_eq!(
        (meta.board.as_deref(), meta.speed_mbps),
        (Some("es-1"), Some(100))
    );
    assert!(meta.start_utc_ns.is_some());
    assert_eq!((meta.periods, meta.note.as_deref()), (None, None));
    let [channel] = &run.channels[..] else {
        panic!("{} channels", run.channels.len())
    };
    assert_eq!(
        (channel.net, channel.iface.as_str()),
        (Some(Net::A), "cap0")
    );
    assert_eq!(channel.frames.len(), 2240);
    assert!(run.table.is_some());
    assert_eq!(run.facts, [], "a capture has no console log to miss");
}

#[test]
fn idle_port_starts_and_stops_with_zero_frames() {
    let env = Env::new("cap0=idle");
    let (_server, mut a) = env.client();
    let capture = started(a.cmd(&start_line(&["cap0"])));
    let Finished { frames, drops, .. } = a.stop(&capture);
    assert_eq!(frames["cap0"], Some(0));
    assert_eq!(drops["cap0"], Some(0));
    let run = env.run(&capture, "A", &table());
    assert_eq!(run.channels[0].frames.len(), 0);
}
