// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The way home of a capture, from a peer whose files are known: either every copy is here and the
//! peer's are deleted, or nothing of the try is left here and the peer keeps all.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::sync::Mutex;

use scope_core::model::Net;
use scope_file::capture::{Files, User};

use super::super::home::Brought;
use super::*;
use crate::remote::proto::{FileInfo, Finished, Network};
use crate::test_data::{note, recording};

const STEM: &str = "x-es";
const NOTE: &str = "x-es.capture.json";
const A: &str = "x-es-A.pcapng";
const B: &str = "x-es-B.pcapng";
const TABLE: &[u8] = b"a table";

type Store = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// The files of a whole capture on both networks, as the agent has them.
fn both() -> Store {
    let ports = [(Net::A, "pa"), (Net::B, "pb")];
    let files = [
        (NOTE, note(&ports)),
        (A, recording("pa", 3)),
        (B, recording("pb", 4)),
    ];
    let files = files.map(|(name, bytes)| (name.to_owned(), bytes));
    Arc::new(Mutex::new(files.into()))
}

fn names(store: &Store) -> Vec<String> {
    store.lock().unwrap().keys().cloned().collect()
}

/// A session with a peer that has the files `store`; `other` may answer a command in its place, with
/// true.
fn agent(
    store: &Store,
    mut other: impl FnMut(&proto::Command, &mut UnixStream) -> bool + Send + 'static,
) -> (Session, Peer) {
    let store = Arc::clone(store);
    scripted(quick(), move |cmd, to| {
        if other(cmd, to) {
            return;
        }
        let mut files = store.lock().unwrap();
        let answer = match cmd {
            proto::Command::Fetch { file } => {
                if let Some(bytes) = files.get(file) {
                    proto::write_data(to, bytes.len() as u64, &mut &bytes[..]).unwrap();
                    return;
                }
                Event::error("fetch", proto::no_such_file(file))
            }
            proto::Command::Delete { file } => match files.remove(file) {
                Some(_) => Event::Deleted { file: file.clone() },
                None => Event::error("delete", proto::no_such_file(file)),
            },
            proto::Command::Files => Event::Files {
                files: infos(&files.keys().map(String::as_str).collect::<Vec<_>>()),
            },
            cmd => panic!("{cmd:?}"),
        };
        // the session may be gone by now
        let _ = proto::write_event(to, &answer);
    })
}

fn infos(names: &[&str]) -> Vec<FileInfo> {
    let info = |name: &&str| FileInfo {
        name: (*name).into(),
        size: 1,
    };
    names.iter().map(info).collect()
}

/// The result of a capture with the recordings `names`.
fn told(names: &[&str]) -> Finished {
    Finished {
        capture: STEM.into(),
        end_system: "es-1".into(),
        recordings: infos(names),
        ..Finished::default()
    }
}

/// A place with a folder of its own in `captures`, with the table in it as after a start.
fn started(captures: &Path) -> Place {
    let mut place = Place::under(captures.into());
    place.hold(Some(TABLE), &User::default());
    place.ready(STEM).unwrap();
    place
}

/// [`started`] in a new folder.
fn kept() -> (TempDir, Place) {
    let dir = tempfile::tempdir().unwrap();
    let place = started(&dir.path().join("captures"));
    (dir, place)
}

/// The files in the folder `x-es` of `dir`, by name; `None` without the folder.
fn here(dir: &TempDir) -> Option<Vec<String>> {
    let files = fs::read_dir(dir.path().join("captures").join(STEM)).ok()?;
    let name = |f: io::Result<fs::DirEntry>| f.unwrap().file_name().into_string().unwrap();
    let mut names: Vec<String> = files.map(name).collect();
    names.sort();
    Some(names)
}

/// [`Session::bring`] with a flag that nobody sets.
fn bring(s: &mut Session, told: Option<&Finished>, place: &mut Place) -> Result<Brought, Error> {
    s.bring(STEM, told, place, &mut |_, _| (), &AtomicBool::new(false))
}

const KEPT: [&str; 1] = ["x-es.table.bin"];
const ALL: [&str; 4] = [A, B, NOTE, KEPT[0]];

/// The note comes first.
#[test]
fn everything_is_copied_and_then_deleted() {
    let store = both();
    let was = store.lock().unwrap().clone();
    let fetched = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&fetched);
    let (mut s, peer) = agent(&store, move |cmd, _| {
        if let proto::Command::Fetch { file } = cmd {
            seen.lock().unwrap().push(file.clone());
        }
        false
    });
    let (dir, mut place) = kept();
    let folder = dir.path().join("captures").join(STEM);
    let mut told_of = Vec::new();
    let mut copying = |files: Vec<PathBuf>, size| {
        assert_eq!(fetched.lock().unwrap().len(), 0);
        told_of.push((files, size));
    };
    let go = AtomicBool::new(false);
    let told = told(&[A, B]);
    let brought = s.bring(STEM, Some(&told), &mut place, &mut copying, &go);
    let brought = brought.unwrap();
    let files = [A, B].map(|name| folder.join(name)).to_vec();
    assert_eq!(told_of, [(files, 2)]);
    assert_eq!(*fetched.lock().unwrap(), [NOTE, A, B]);
    assert_eq!(brought.read_note().unwrap().end_system, "es-1");
    assert_eq!(here(&dir).unwrap(), ALL);
    for name in [NOTE, A, B] {
        assert_eq!(fs::read(folder.join(name)).unwrap(), was[name], "{name}");
    }
    let nets: Vec<Network> = brought.recordings.iter().map(|(net, _)| *net).collect();
    assert_eq!(nets, Network::ALL);
    assert!(brought.missing.is_empty() && brought.left.is_empty());
    assert_eq!(names(&store), [""; 0]);
    let mut want = vec!["fetch"; 3];
    want.extend(["delete"; 3]);
    assert_eq!(peer.commands(s), want);
    let files = Files::of(&folder.join(B));
    assert_eq!(files.recordings.len(), 2);
    assert!(files.note.is_some() && files.table.is_some());
}

/// The second recording does not arrive whole: what this try copied goes, the table stays, the agent
/// deletes nothing, and the next try into the same folder brings all.
#[test]
fn a_copy_that_fails_leaves_nothing_of_the_try() {
    let store = both();
    let mut bad = true;
    let (mut s, _peer) = agent(&store, move |cmd, to| {
        let is_b = matches!(cmd, proto::Command::Fetch { file } if file == B);
        if !is_b || !std::mem::take(&mut bad) {
            return false;
        }
        to.write_all(b"{\"ev\":\"data\",\"size\":1}\na{\"ev\":\"done\",\"sha256\":\"00\"}\n")
            .unwrap();
        true
    });
    let (dir, mut place) = kept();
    let told = told(&[A, B]);
    let err = bring(&mut s, Some(&told), &mut place).unwrap_err();
    assert!(matches!(err, Error::Checksum { .. }), "{err}");
    assert_eq!(here(&dir).unwrap(), KEPT);
    assert_eq!(names(&store).len(), 3);
    bring(&mut s, Some(&told), &mut place).unwrap();
    assert_eq!(here(&dir).unwrap(), ALL);
}

/// Somebody else takes the capture: what is left of it comes, and is left to them there. When nothing
/// is, the table stays here alone.
#[test]
fn a_recording_that_is_gone_is_named_and_nothing_deleted() {
    let store = both();
    store.lock().unwrap().remove(A);
    let (mut s, peer) = agent(&store, |_, _| false);
    let (dir, mut place) = kept();
    let told = told(&[A, B]);
    let brought = bring(&mut s, Some(&told), &mut place).unwrap();
    assert_eq!(brought.missing, [Network::A]);
    assert_eq!(here(&dir).unwrap(), [B, NOTE, KEPT[0]]);
    assert_eq!(peer.commands(s), ["fetch"; 3]);

    let (dir, mut place) = kept();
    store.lock().unwrap().remove(B);
    let (mut s, _peer) = agent(&store, |_, _| false);
    let err = bring(&mut s, Some(&told), &mut place).unwrap_err();
    assert_eq!(err, Error::Gone(format!("{A}, {B}")));
    assert_eq!(here(&dir).unwrap(), KEPT);
}

/// The result alone says what there is: a recording that `files` leaves out is fetched.
#[test]
fn a_recording_of_the_result_is_fetched_though_files_does_not_list_it() {
    let store = both();
    let (mut s, _peer) = agent(&store, |cmd, to| {
        let lists = cmd.name() == "files";
        if lists {
            let files = infos(&[A, NOTE]);
            proto::write_event(to, &Event::Files { files }).unwrap();
        }
        lists
    });
    let (dir, mut place) = kept();
    let brought = bring(&mut s, Some(&told(&[A, B])), &mut place).unwrap();
    assert_eq!(brought.missing, []);
    assert_eq!(here(&dir).unwrap(), ALL);
}

/// Without a result the note says which recordings there should be: one that the agent does not list, or
/// that is taken before its copy, is named once, and nothing is deleted there.
#[test]
fn without_a_result_the_note_tells_what_is_missing() {
    for taken_late in [false, true] {
        let store = both();
        if !taken_late {
            store.lock().unwrap().remove(B);
        }
        let files = Arc::clone(&store);
        let (mut s, _peer) = agent(&store, move |cmd, _| {
            if matches!(cmd, proto::Command::Fetch { file } if file == B) {
                files.lock().unwrap().remove(B);
            }
            false
        });
        let (dir, mut place) = kept();
        let brought = bring(&mut s, None, &mut place).unwrap();
        assert_eq!(brought.missing, [Network::B], "late: {taken_late}");
        assert_eq!(here(&dir).unwrap(), [A, NOTE, KEPT[0]]);
        assert_eq!(names(&store), [A, NOTE]);
    }
}

#[test]
fn a_folder_that_exists_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join(STEM);
    fs::create_dir(&old).unwrap();
    fs::write(old.join(A), b"old").unwrap();
    fs::write(dir.path().join("x-es-2"), b"a file").unwrap();
    let store = both();
    let (mut s, _peer) = agent(&store, |_, _| false);
    let mut place = Place::under(dir.path().into());
    bring(&mut s, Some(&told(&[A, B])), &mut place).unwrap();
    assert!(dir.path().join("x-es-3").join(A).exists());
    assert_eq!(fs::read(old.join(A)).unwrap(), b"old");
    assert_eq!(fs::read_dir(&old).unwrap().count(), 1);
}

/// A later run takes the folder in which only the table waits, and not one that has anything of a copy.
#[test]
fn a_later_run_finds_the_folder_with_the_table() {
    let dir = tempfile::tempdir().unwrap();
    let captures = dir.path().join("captures");
    let again = || Place::again(&captures, STEM);
    assert_eq!(again(), Place::under(captures.clone()), "nothing is there");
    started(&captures);
    let store = both();
    let (mut s, _peer) = agent(&store, |_, _| false);
    let folder = captures.join(STEM);
    for there in [&format!("{B}.failed"), &format!("{A}.part"), NOTE] {
        fs::write(folder.join(there), b"old").unwrap();
        assert_eq!(again(), Place::under(captures.clone()), "{there}");
        fs::remove_file(folder.join(there)).unwrap();
    }
    bring(&mut s, Some(&told(&[A, B])), &mut again()).unwrap();
    assert_eq!(fs::read_dir(&captures).unwrap().count(), 1);
    let files = Files::of(&folder.join(A));
    assert_eq!(files.recordings.len(), 2);
    assert_eq!(fs::read(files.table.unwrap()).unwrap(), TABLE);
}

/// The connection ends after the first delete, or the user aborts there: all is here, and what stays on
/// the agent is named.
#[test]
fn what_is_not_deleted_is_named() {
    for lost in [true, false] {
        let store = both();
        let abort = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&abort);
        let mut deletes = 0;
        let (mut s, _peer) = agent(&store, move |cmd, to| {
            if cmd.name() == "delete" {
                deletes += 1;
                if lost && deletes == 2 {
                    to.shutdown(std::net::Shutdown::Both).unwrap();
                    return true;
                }
                flag.store(!lost, Ordering::SeqCst);
            }
            false
        });
        let (dir, mut place) = kept();
        let brought = s.bring(
            STEM,
            Some(&told(&[A, B])),
            &mut place,
            &mut |_, _| (),
            &abort,
        );
        let left = brought.unwrap().left;
        let left: Vec<&str> = left.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(left, [B, NOTE], "lost: {lost}");
        assert_eq!(names(&store), [B, NOTE], "lost: {lost}");
        assert_eq!(here(&dir).unwrap(), ALL, "lost: {lost}");
    }
}

/// The agent does not answer the first delete, and the user aborts: all is here, so the wait for the
/// answer ends as well, and no other delete is sent.
#[test]
fn an_abort_ends_the_wait_for_a_delete() {
    let store = both();
    let abort = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&abort);
    let (mut s, peer) = agent(&store, move |cmd, _| {
        let deletes = cmd.name() == "delete";
        if deletes {
            flag.store(true, Ordering::SeqCst);
        }
        deletes
    });
    let (dir, mut place) = kept();
    let since = Instant::now();
    let brought = s.bring(
        STEM,
        Some(&told(&[A, B])),
        &mut place,
        &mut |_, _| (),
        &abort,
    );
    assert!(since.elapsed() < quick().answer, "{:?}", since.elapsed());
    let left = [A, B, NOTE].map(|name| (name.to_owned(), Error::Aborted));
    assert_eq!(brought.unwrap().left, left);
    assert_eq!(here(&dir).unwrap(), ALL);
    assert_eq!(peer.commands(s), ["fetch", "fetch", "fetch", "delete"]);
}

/// The agent cannot read its note now, which does not say that there is none: the copy fails, the agent
/// keeps everything, and the next try brings the note too.
#[test]
fn a_note_that_the_agent_cannot_read_now_is_not_given_up() {
    let store = both();
    let mut refuses = true;
    let (mut s, _peer) = agent(&store, move |cmd, to| {
        let is_note = matches!(cmd, proto::Command::Fetch { file } if file == NOTE);
        if !is_note || !std::mem::take(&mut refuses) {
            return false;
        }
        let refused = Event::error("fetch", "x-es.capture.json: Input/output error");
        proto::write_event(to, &refused).unwrap();
        true
    });
    let (dir, mut place) = kept();
    let told = told(&[A, B]);
    let err = bring(&mut s, Some(&told), &mut place).unwrap_err();
    assert!(err.to_string().contains("Input/output error"), "{err}");
    assert_eq!(here(&dir).unwrap(), KEPT);
    assert_eq!(names(&store).len(), 3);
    let brought = bring(&mut s, Some(&told), &mut place).unwrap();
    assert!(brought.note.is_some() && brought.left.is_empty());
    assert_eq!(here(&dir).unwrap(), ALL);
    assert_eq!(names(&store), [""; 0]);
}

/// The agent has no note: the recordings come without it, and are deleted there.
#[test]
fn a_note_that_is_not_there_holds_up_nothing() {
    let store = both();
    store.lock().unwrap().remove(NOTE);
    let (mut s, _peer) = agent(&store, |_, _| false);
    let (dir, mut place) = kept();
    let brought = bring(&mut s, Some(&told(&[A, B])), &mut place).unwrap();
    assert!(brought.note.is_none() && brought.left.is_empty());
    assert_eq!(here(&dir).unwrap(), [A, B, KEPT[0]]);
    assert_eq!(names(&store), [""; 0]);
}

/// An abort in a copy keeps the table, with which a copy made by hand is complete.
#[test]
fn an_abort_in_a_copy_keeps_everything_on_the_agent() {
    let store = both();
    let abort = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&abort);
    let (mut s, _peer) = agent(&store, move |cmd, _| {
        let is_b = matches!(cmd, proto::Command::Fetch { file } if file == B);
        if is_b {
            flag.store(true, Ordering::SeqCst);
        }
        is_b
    });
    let (dir, mut place) = kept();
    let told = told(&[A, B]);
    let err = s.bring(STEM, Some(&told), &mut place, &mut |_, _| (), &abort);
    assert_eq!(err.unwrap_err(), Error::Aborted);
    assert_eq!(here(&dir).unwrap(), KEPT);
    assert_eq!(names(&store).len(), 3);
}

/// A folder that nobody may read cannot be synced, though files can be made in it.
#[test]
fn nothing_is_deleted_when_the_folder_cannot_be_synced() {
    let store = both();
    let (mut s, _peer) = agent(&store, |_, _| false);
    let (dir, mut place) = kept();
    let folder = dir.path().join("captures").join(STEM);
    let mode = |bits| fs::set_permissions(&folder, fs::Permissions::from_mode(bits)).unwrap();
    mode(0o300);
    if fs::read_dir(&folder).is_ok() {
        return; // the superuser may read every folder
    }
    let result = bring(&mut s, Some(&told(&[A, B])), &mut place);
    mode(0o700);
    let err = result.unwrap_err();
    assert!(matches!(&err, Error::Io(e) if e.contains(STEM)), "{err}");
    assert_eq!(here(&dir).unwrap(), KEPT);
    assert_eq!(names(&store).len(), 3);
}

/// Without a result the files of the agent say which recordings there are, by the stem alone; that there
/// are none proves nothing.
#[test]
fn without_a_result_the_agent_is_asked_for_its_files() {
    let store = both();
    let failed = format!("{B}.failed");
    {
        let mut files = store.lock().unwrap();
        let b = files.remove(B).unwrap();
        files.insert(failed.clone(), b);
        files.insert("x-es-2-A.pcapng".into(), b"other".to_vec());
    }
    let (mut s, _peer) = agent(&store, |_, _| false);
    let (dir, mut place) = kept();
    bring(&mut s, None, &mut place).unwrap();
    assert_eq!(here(&dir).unwrap(), [A, &failed, NOTE, KEPT[0]]);
    assert_eq!(names(&store), ["x-es-2-A.pcapng"]);

    let (dir, mut place) = kept();
    let brought = bring(&mut s, None, &mut place).unwrap();
    assert!(brought.recordings.is_empty() && brought.note.is_none());
    assert_eq!(here(&dir).unwrap(), KEPT);
}

#[test]
fn a_recording_of_another_capture_is_refused() {
    let store = both();
    let (mut s, peer) = agent(&store, |_, _| false);
    let (_dir, mut place) = kept();
    let err = bring(&mut s, Some(&told(&[A, "x-es-2-B.pcapng"])), &mut place).unwrap_err();
    assert!(err.to_string().contains("x-es-2-B.pcapng"), "{err}");
    assert_eq!(peer.commands(s), [""; 0]);
}

/// The table could not be written after the start: the way home writes it first.
#[test]
fn a_table_that_was_not_kept_is_written_on_the_way_home() {
    let dir = tempfile::tempdir().unwrap();
    let captures = dir.path().join("captures");
    fs::write(&captures, b"in the way").unwrap();
    let mut place = Place::under(captures.clone());
    let user = User {
        periods: Some(24),
        ..User::default()
    };
    place.hold(Some(TABLE), &user);
    place.ready(STEM).unwrap_err();
    let store = both();
    let (mut s, _peer) = agent(&store, |_, _| false);
    let told = told(&[A, B]);
    bring(&mut s, Some(&told), &mut place).unwrap_err();
    assert_eq!(names(&store).len(), 3);
    fs::remove_file(&captures).unwrap();
    bring(&mut s, Some(&told), &mut place).unwrap();
    let files = Files::of(&captures.join(STEM).join(A));
    assert_eq!(fs::read(files.table.unwrap()).unwrap(), TABLE);
    let kept = User::from_json(&fs::read(files.user.unwrap()).unwrap()).unwrap();
    assert_eq!(kept, user);
    assert_eq!(place.written().len(), 2);
}

/// In a place that the user chose every name of the capture has to be free, but for the very table.
#[test]
fn a_file_in_the_way_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let place = Place::at(&d.join("out.scope.pcapng"));
    for name in [
        "out-A.pcapng",
        "out-B.pcapng.failed",
        "out-B.pcapng.part",
        "out.capture.json",
        "out.user.json",
        "out.table.bin",
        "out.table.bin.part",
        "out-A.pcap",
    ] {
        fs::write(d.join(name), b"old").unwrap();
        let taken = place.taken(&[Network::A], Some(TABLE));
        assert_eq!(taken, Some(d.join(name)));
        fs::remove_file(d.join(name)).unwrap();
    }
    fs::write(d.join("out-B.pcap"), b"old").unwrap();
    fs::write(d.join("out.table.bin"), TABLE).unwrap();
    assert_eq!(place.taken(&[Network::A], Some(TABLE)), None);
    assert_eq!(place.taken(&[], None), Some(d.join("out.table.bin")));
}

/// The name of the capture is that of OUT without its suffix; another OUT keeps its whole name.
#[test]
fn a_place_is_named_by_the_user() {
    for (out, want) in [
        ("/o/out.scope.pcapng", "/o/out-B.pcap"),
        ("/o/out.bin", "/o/out.bin-B.pcap"),
        ("out", "out-B.pcap"),
    ] {
        let pcap = Place::at(Path::new(out)).pcap(Network::B);
        assert_eq!(pcap, Path::new(want), "{out}");
    }
}

/// A table that the user had there is taken as it is, and is none that was written.
#[test]
fn the_users_own_table_is_taken() {
    let dir = tempfile::tempdir().unwrap();
    let table = dir.path().join("out.table.bin");
    fs::write(&table, TABLE).unwrap();
    let mut place = Place::at(&dir.path().join("out"));
    let user = User {
        note: Some("cable swapped".into()),
        ..User::default()
    };
    place.hold(Some(TABLE), &user);
    place.ready(STEM).unwrap();
    let written: Vec<_> = place.written().iter().map(|f| f.path.clone()).collect();
    assert_eq!(written, [dir.path().join("out.user.json")]);
    assert_eq!(fs::read(&table).unwrap(), TABLE);
}

/// `last` with `finished`.
fn last(finished: Finished) -> Event {
    Event::Status {
        captures: Vec::new(),
        last: vec![finished],
        reservations: Vec::new(),
        max_capture_mb: 2000,
        owed: Vec::new(),
    }
}

/// Asked until the recordings have their names; when another capture has ended since, nobody knows how
/// this one did, and there is no more to wait for.
#[test]
fn a_recorder_that_outlived_the_stop_is_waited_for() {
    let go = AtomicBool::new(false);
    let waiting = || Finished {
        waits: Some("a recorder may still run".into()),
        ..told(&[])
    };
    let mut s = answered(vec![last(waiting()), last(told(&[A]))]);
    let settled = s.settled(Some(waiting()), &go).unwrap();
    assert_eq!(settled, Some(told(&[A])));

    let other = Finished {
        capture: "y".into(),
        ..waiting()
    };
    let mut s = answered(vec![last(other)]);
    assert_eq!(s.settled(Some(waiting()), &go).unwrap(), None);

    // nothing to wait for: nothing is asked
    let mut s = answered(Vec::new());
    for ended in [None, Some(told(&[A]))] {
        assert_eq!(s.settled(ended.clone(), &go).unwrap(), ended);
    }
    let stop = AtomicBool::new(true);
    let err = s.settled(Some(waiting()), &stop).unwrap_err();
    assert_eq!(err, Error::Aborted);
}

/// A pcap of a whole recording, and of a cut one: it has the frames before, and says why it ends there.
/// After an abort nothing is left, and a file that is there is not replaced.
#[test]
fn a_pcap_is_made_from_a_recording() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    let whole = recording("pa", 3);
    fs::write(path("whole"), &whole).unwrap();
    fs::write(path("cut"), &whole[..whole.len() - 150]).unwrap();
    let go = AtomicBool::new(false);
    for (name, n) in [("whole", 3), ("cut", 2)] {
        let pcap = path(&format!("{name}.pcap"));
        let (made, frames, cut) = make_pcap(&path(name), &pcap, &go).unwrap();
        let bytes = fs::read(&pcap).unwrap();
        assert_eq!((frames, cut.is_some()), (n, name == "cut"));
        assert_eq!(made.sha256, sha256_hex(&bytes));
        assert_eq!(made.size, bytes.len() as u64);
        let read = scope_file::pcap::read(&bytes).unwrap();
        assert_eq!(read.channel.stamps.len() as u64, n);
        assert_eq!(count_frames(&path(name), &go), Some(n));
    }
    let err = make_pcap(&path("cut"), &path("whole.pcap"), &go).unwrap_err();
    assert!(err.to_string().ends_with("exists"), "{err}");
    let stop = AtomicBool::new(true);
    let err = make_pcap(&path("whole"), &path("new.pcap"), &stop).unwrap_err();
    assert_eq!(err, Error::Aborted);
    assert_eq!(count_frames(&path("whole"), &stop), None);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 4);
}
