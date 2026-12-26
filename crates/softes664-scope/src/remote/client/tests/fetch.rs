// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `fetch` against a peer whose answer goes wrong, and the local files it writes.

use std::net::Shutdown;

use crate::remote::proto::{Beside, Network};

use super::*;

const NAME: &str = "x.scope.pcapng";

/// `data` of 1000 bytes, 10 of them, then nothing more (the peer goes on reading commands).
const STALLED: &[u8] = b"{\"ev\":\"data\",\"size\":1000}\n0123456789";

/// A session whose peer answers a `fetch` with the bytes `answer`.
fn fetched_from(answer: &[u8], t: Timeouts) -> (Session, Peer) {
    let answer = answer.to_vec();
    scripted(t, move |_, to| to.write_all(&answer).unwrap())
}

/// An answer with the payload `abcde` and the sum `sha256`.
fn abcde(sha256: &str) -> Vec<u8> {
    format!("{{\"ev\":\"data\",\"size\":5}}\nabcde{{\"ev\":\"done\",\"sha256\":\"{sha256}\"}}\n")
        .into_bytes()
}

fn dest() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("out.scope.pcapng");
    (dir, dest)
}

fn fetch(s: &mut Session, dest: &Path) -> Error {
    s.fetch(NAME, dest, &AtomicBool::new(false)).unwrap_err()
}

fn assert_nothing_left(dest: &Path) {
    assert!(!dest.exists());
    assert!(!part_path(dest).exists());
}

/// After a failed fetch: no destination, no partial file, and no more commands, a `delete`
/// included.
fn assert_failed_cleanly(mut s: Session, peer: Peer, dest: &Path) {
    assert_nothing_left(dest);
    let err = s.files().unwrap_err();
    assert!(err.to_string().contains("out of step"), "{err}");
    assert_eq!(peer.commands(s), ["fetch"]);
}

#[test]
fn sha256_mismatch_removes_the_partial_file_and_keeps_the_host_copy() {
    let (mut s, peer) = fetched_from(&abcde(&"0".repeat(64)), quick());
    let (_dir, dest) = dest();
    let err = fetch(&mut s, &dest);
    assert!(matches!(err, Error::Checksum { .. }), "{err}");
    assert_nothing_left(&dest);
    assert_eq!(peer.commands(s), ["fetch"]);
}

#[test]
fn aborted_fetch_keeps_the_host_copy() {
    // before `data`, and inside the payload
    for answer in [b"", STALLED] {
        let (mut s, peer) = fetched_from(answer, quick());
        let (_dir, dest) = dest();
        let abort = Arc::new(AtomicBool::new(false));
        set_soon(&abort);
        let t0 = Instant::now();
        let err = s.fetch(NAME, &dest, &abort).unwrap_err();
        assert_eq!(err, Error::Aborted);
        assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
        assert_failed_cleanly(s, peer, &dest);
    }
}

/// Abort while the payload is in and `done` is still to come: the fetch ends as aborted, the
/// file is not published, and the host copy stays, even though a good `done` follows.
#[test]
fn abort_while_waiting_for_done_keeps_the_host_copy() {
    let (_dir, dest) = dest();
    let abort = Arc::new(AtomicBool::new(false));
    let (mut s, peer) = {
        let (abort, part) = (Arc::clone(&abort), part_path(&dest));
        scripted(quick(), move |_, to| {
            let answer = abcde(&sha256_hex(b"abcde"));
            let payload_end = answer.len() - answer.iter().rev().position(|b| *b == b'{').unwrap();
            let (payload, done) = answer.split_at(payload_end - 1);
            to.write_all(payload).unwrap();
            // The whole payload is in the partial file: `done` is what the fetch waits for.
            let t0 = Instant::now();
            while fs::metadata(&part).map_or(0, |m| m.len()) < 5 {
                assert!(t0.elapsed() < Duration::from_secs(10), "no payload");
                thread::sleep(Duration::from_millis(10));
            }
            abort.store(true, Ordering::SeqCst);
            to.write_all(done).unwrap();
        })
    };
    let err = s.fetch(NAME, &dest, &abort).unwrap_err();
    assert_eq!(err, Error::Aborted);
    assert_nothing_left(&dest);
    assert_eq!(peer.commands(s), ["fetch"]);
}

/// The wait for the rest of a payload is the shorter one of a payload, not that of an answer.
#[test]
fn stalled_fetch_times_out() {
    let t = Timeouts {
        payload: Duration::from_millis(300),
        ..quick()
    };
    let (mut s, peer) = fetched_from(STALLED, t);
    let (_dir, dest) = dest();
    let t0 = Instant::now();
    let err = fetch(&mut s, &dest);
    assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
    assert!(matches!(err, Error::Timeout(_)), "{err}");
    assert!(err.to_string().contains("10 of 1000"), "{err}");
    assert_failed_cleanly(s, peer, &dest);
}

/// The connection ends inside the payload, the usual place in a long copy, or inside a line: it is
/// lost, and the agent has said nothing wrong.
#[test]
fn a_stream_that_ends_anywhere_is_a_lost_connection() {
    let whole = abcde(&sha256_hex(b"abcde"));
    for answer in [
        &b""[..],
        STALLED,
        b"{\"ev\":\"da",
        &whole[..whole.len() - 1],
    ] {
        let shown = String::from_utf8_lossy(answer).into_owned();
        let bytes = answer.to_vec();
        let (mut s, _peer) = scripted(quick(), move |_, to| {
            to.write_all(&bytes).unwrap();
            to.shutdown(Shutdown::Both).unwrap();
        });
        let (_dir, dest) = dest();
        let closed = Error::Closed {
            address: "here".into(),
            said: String::new(),
        };
        assert_eq!(fetch(&mut s, &dest), closed, "{shown:?}");
        assert_nothing_left(&dest);
        assert!(s.files().is_err());
    }
}

#[test]
fn payload_without_done() {
    let answer = b"{\"ev\":\"data\",\"size\":5}\nabcde{\"ev\":\"files\",\"files\":[]}\n";
    let (mut s, peer) = fetched_from(answer, quick());
    let (_dir, dest) = dest();
    let err = fetch(&mut s, &dest);
    assert!(err.to_string().contains("no `done`"), "{err}");
    assert_failed_cleanly(s, peer, &dest);
}

#[test]
fn fetch_refuses_an_existing_destination() {
    let (mut s, peer) = fetched_from(&abcde(&sha256_hex(b"abcde")), quick());
    let (_dir, dest) = dest();
    fs::write(&dest, b"keep").unwrap();
    let err = fetch(&mut s, &dest);
    assert!(err.to_string().contains("exists"), "{err}");
    assert_eq!(fs::read(&dest).unwrap(), b"keep");
    assert_eq!(peer.commands(s), [""; 0]);
}

/// A `.part` of another fetch to the same destination is neither shared nor removed.
#[test]
fn fetch_refuses_a_partial_file_in_use() {
    let (mut s, peer) = fetched_from(&abcde(&sha256_hex(b"abcde")), quick());
    let (_dir, dest) = dest();
    fs::write(part_path(&dest), b"other").unwrap();
    let err = fetch(&mut s, &dest);
    assert!(err.to_string().contains("another fetch"), "{err}");
    assert_eq!(fs::read(part_path(&dest)).unwrap(), b"other");
    assert!(!dest.exists());
    assert_eq!(peer.commands(s), [""; 0]);
}

/// A destination that appears while the bytes come in is not replaced.
#[test]
fn fetch_does_not_replace_a_destination_made_meanwhile() {
    let (_dir, dest) = dest();
    let (mut s, _peer) = {
        let dest = dest.clone();
        scripted(quick(), move |_, to| {
            fs::write(&dest, b"keep").unwrap();
            to.write_all(&abcde(&sha256_hex(b"abcde"))).unwrap();
        })
    };
    let err = fetch(&mut s, &dest);
    assert!(err.to_string().contains("exists"), "{err}");
    assert_eq!(fs::read(&dest).unwrap(), b"keep");
    assert!(!part_path(&dest).exists());
}

#[test]
fn free_destinations() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    assert_eq!(free_set(d, NAME, &[]), d.join(NAME));
    fs::write(d.join(NAME), b"").unwrap();
    fs::write(d.join("x-2.scope.pcapng.part"), b"").unwrap();
    assert_eq!(free_set(d, NAME, &[]), d.join("x-3.scope.pcapng"));
    // With files beside it the whole set must be free.
    let pcaps = [(Beside::Pcap, Network::A), (Beside::Pcap, Network::B)];
    fs::write(d.join("x-3-B.pcap"), b"").unwrap();
    fs::write(d.join("x-4-A.pcap.part"), b"").unwrap();
    assert_eq!(free_set(d, NAME, &pcaps), d.join("x-5.scope.pcapng"));
    assert_eq!(
        taken(&d.join("x-3.scope.pcapng"), &pcaps),
        Some(d.join("x-3-B.pcap"))
    );
    assert_eq!(taken(&d.join("x-5.scope.pcapng"), &pcaps), None);
}

/// A recording may come under two names: both must be free, and only the networks asked for count.
#[test]
fn a_recording_needs_both_its_names() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let dest = d.join(NAME);
    let a = [(Beside::Recording, Network::A)];
    let b = [(Beside::Recording, Network::B)];
    for name in [
        "x-A.pcapng",
        "x-A.pcapng.failed",
        "x-A.pcapng.part",
        "x-A.pcapng.failed.part",
    ] {
        fs::write(d.join(name), b"").unwrap();
        assert_eq!(taken(&dest, &a), Some(d.join(name)));
        assert_eq!(free_set(d, NAME, &a), d.join("x-2.scope.pcapng"), "{name}");
        assert_eq!(taken(&dest, &b), None, "{name}");
        assert_eq!(taken(&dest, &[(Beside::Pcap, Network::A)]), None, "{name}");
        fs::remove_file(d.join(name)).unwrap();
    }
}

#[test]
fn the_files_beside_a_capture_go_beside_it() {
    for (dest, suffix, want) in [
        ("/o/out.scope.pcapng", "-B.pcap", "/o/out-B.pcap"),
        ("/o/out.bin", "-B.pcap", "/o/out.bin-B.pcap"),
        ("out", "-A.pcapng", "out-A.pcapng"),
        (
            "o/out.scope.pcapng",
            "-A.pcapng.failed",
            "o/out-A.pcapng.failed",
        ),
    ] {
        let to = beside_dest(Path::new(dest), suffix);
        assert_eq!(to, Path::new(want), "{dest}");
    }
}

#[test]
fn rename_new_never_replaces() {
    let d = tempfile::tempdir().unwrap();
    let (a, b) = (d.path().join("a"), d.path().join("b"));
    fs::write(&a, b"new").unwrap();
    fs::write(&b, b"old").unwrap();
    let err = rename_new(&a, &b).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&b).unwrap(), b"old");
    fs::remove_file(&b).unwrap();
    rename_new(&a, &b).unwrap();
    assert_eq!(fs::read(&b).unwrap(), b"new");
    assert!(!a.exists());
}
