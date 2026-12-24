// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Resumable reservations: kept when their connection closes, moved to another one by `resume`,
//! ended by the silence.

use super::*;

/// Reserves `end_systems` for `c`, resumable; gives the id.
fn reserve_resumable(c: &mut Client, end_systems: &[&str]) -> String {
    let line = reserve_line(end_systems, WHO, WHY);
    let open = line.strip_suffix('}').expect("an object");
    match c.cmd(&format!(r#"{open},"resumable":true}}"#)) {
        Event::Reserved { id } => id,
        ev => panic!("expected reserved, got {ev:?}"),
    }
}

fn resume_line(id: &str) -> String {
    format!(r#"{{"cmd":"resume","id":"{id}"}}"#)
}

/// Moves the reservation `id` to `c`, which must be allowed.
#[track_caller]
fn resume(c: &mut Client, id: &str) {
    assert_eq!(c.cmd(&resume_line(id)), Event::Reserved { id: id.into() });
}

/// The recording lasts 5 s: every frame of it is in the file, those of the time without a holder
/// among them, and the commands of the new connection keep the reservation beyond the silence.
#[test]
fn a_capture_goes_on_until_its_holder_is_back() {
    let env = Env::new("cap0=speed:1");
    let server = env.serve_with_silence(3500);
    let (mut holder, mut other) = (server.connect(), server.connect());
    let id = reserve_resumable(&mut holder, &["es-1"]);
    let file = started_file(holder.cmd(&start_in(&["cap0"], &id)));
    assert_eq!(held(&mut other), [(id.clone(), false)]);
    close(holder, &mut other, &[(id.clone(), true)]);
    let before = other.running().frames["cap0"];
    until("frames without a holder", || {
        (other.running().frames["cap0"] > before).then_some(())
    });

    let mut back = server.connect();
    resume(&mut back, &id);
    assert_eq!(held(&mut other), [(id.clone(), false)]);
    back.frames_reach(&[("cap0", 2240)]);
    let Event::Stopped(st) = back.cmd(&stop_in(&file, &id)) else {
        panic!("not stopped")
    };
    assert_eq!(st.totals.frames["cap0"], 2240);
    assert_eq!(env.capture(&file).channels[0].ranges.len(), 2240);
    assert_eq!(back.cmd(&release_line(&id)), Event::Released { id });
}

#[test]
fn a_holder_that_does_not_come_back_loses_the_reservation_and_its_capture() {
    let env = Env::new("cap0=speed:1");
    env.set_sys("cap0", "card", AUTO);
    let mut server = env.serve_with_silence(1500);
    let mut holder = server.connect();
    let id = reserve_resumable(&mut holder, &["es-1"]);
    let t0 = Instant::now();
    let file = started_file(holder.cmd(&start_in(&["cap0"], &id)));
    drop(holder);
    // Nobody sends the agent anything.
    until("the capture ended", || {
        (env.card("cap0") == AUTO && finished(&env, &file)).then_some(())
    });
    let waited = t0.elapsed();
    assert!(waited >= Duration::from_millis(1500), "{waited:?}");
    server.logged(&id, "its connection was lost and nobody resumed it");

    let mut other = server.connect();
    assert_eq!(held(&mut other), []);
    let (captures, last) = other.status();
    assert_eq!(captures, []);
    assert!(
        last[0].file == file && matches!(last[0].outcome, proto::Outcome::Done(_)),
        "{last:?}"
    );
    let msg = error_msg(other.cmd(&resume_line(&id)), "resume");
    assert_eq!(msg, format!("the reservation {id} is not held"));
    let next = started_file(other.cmd(&start_line(&["cap0"])));
    other.stop(&next);
}

/// The agent may not know yet that the old connection is dead.
#[test]
fn a_resumed_reservation_does_not_end_with_its_old_connection() {
    let env = Env::new("cap0=idle");
    let server = env.serve();
    let (mut old, mut new) = (server.connect(), server.connect());
    let id = reserve_resumable(&mut old, &["es-1"]);
    let file = started_file(old.cmd(&start_in(&["cap0"], &id)));
    // It ends with the old connection, and so shows its end.
    let plain = reserve(&mut old, &["es-2"]);
    resume(&mut new, &id);
    assert_eq!(held(&mut old), [(id.clone(), false), (plain, false)]);
    close(old, &mut new, &[(id.clone(), false)]);
    assert_eq!(new.running().file, file);
    // It is the new connection whose end counts, and it can be resumed again.
    let mut third = server.connect();
    close(new, &mut third, &[(id.clone(), true)]);
    resume(&mut third, &id);
    assert!(matches!(third.cmd(&stop_in(&file, &id)), Event::Stopped(_)));
}

#[test]
fn the_commands_of_the_old_connection_do_not_keep_a_resumed_reservation() {
    let env = Env::new("");
    let mut server = env.serve_with_silence(1000);
    let (mut old, mut new) = (server.connect(), server.connect());
    let id = reserve_resumable(&mut old, &["es-1"]);
    resume(&mut new, &id);
    until("the end of the reservation", || {
        held(&mut old).is_empty().then_some(())
    });
    server.logged(&id, "its holder was silent");
}

#[test]
fn a_resume_is_refused_unless_the_reservation_is_held_and_resumable() {
    let env = Env::new("");
    let server = env.serve();
    let (mut holder, mut other) = (server.connect(), server.connect());
    let plain = reserve(&mut holder, &["es-1"]);
    let msg = error_msg(other.cmd(&resume_line(&plain)), "resume");
    assert_eq!(msg, format!("the reservation {plain} is not resumable"));
    let id = reserve_resumable(&mut holder, &["es-2"]);
    assert_eq!(
        holder.cmd(&release_line(&id)),
        Event::Released { id: id.clone() }
    );
    for gone in [&id[..], "0000000a-1", ""] {
        let msg = error_msg(other.cmd(&resume_line(gone)), "resume");
        assert_eq!(msg, format!("the reservation {gone} is not held"));
    }
    // A refused one moves nothing: the reservation does not end with the connection that asked.
    reserve(&mut other, &["es-2"]);
    close(other, &mut holder, &[(plain, false)]);
}

/// Of one connection, the reservation without the field ends with it, the resumable one stays.
#[test]
fn only_a_resumable_reservation_outlives_its_connection() {
    let env = Env::new("cap0=idle;pa=idle;pb=idle");
    let server = env.serve();
    let mut holder = server.connect();
    let plain = reserve(&mut holder, &["es-1"]);
    let kept = reserve_resumable(&mut holder, &["es-2"]);
    let ended = started_file(holder.cmd(&start_in(&["cap0"], &plain)));
    let runs = started_file(holder.cmd(&start_in(&["pa", "pb"], &kept)));
    let mut other = server.connect();
    close(holder, &mut other, &[(kept, true)]);
    assert_eq!(other.running().file, runs);
    assert_eq!(other.status().1[0].file, ended);
}

#[test]
fn a_lost_reservation_refuses_the_others_and_names_its_holder() {
    let env = Env::new("cap0=idle");
    let server = env.serve();
    let (mut holder, mut other) = (server.connect(), server.connect());
    let id = reserve_resumable(&mut holder, &["es-1"]);
    let file = started_file(holder.cmd(&start_in(&["cap0"], &id)));
    close(holder, &mut other, &[(id.clone(), true)]);
    let own = reserve(&mut other, &["es-2"]);
    for (cmd, line) in [
        ("start", start_line(&["cap0"])),
        ("start", start_in(&["cap0"], &own)),
        ("stop", stop_line(&file)),
        ("stop", stop_in(&file, &own)),
        ("reserve", reserve_line(&["es-1"], WHO, WHY)),
    ] {
        let msg = error_msg(other.cmd(&line), cmd);
        assert_eq!(msg, held_by_tester("es-1"), "{line}");
    }
    assert_eq!(other.running().file, file);

    // Whoever names it may release it, and its capture ends.
    let released = Event::Released { id: id.clone() };
    assert_eq!(other.cmd(&release_line(&id)), released);
    assert_eq!(held(&mut other), [(own, false)]);
    let (captures, last) = other.status();
    assert_eq!((captures.len(), &last[0].file), (0, &file));
    assert!(finished(&env, &file));
}

/// The id decides on `start` and `stop`, also from another connection; but only `resume` moves
/// the reservation, so such commands do not keep it.
#[test]
fn a_start_and_a_stop_with_its_id_do_not_take_a_lost_reservation_over() {
    let env = Env::new("cap0=idle");
    let mut server = env.serve_with_silence(5000);
    let (mut holder, mut other) = (server.connect(), server.connect());
    let id = reserve_resumable(&mut holder, &["es-1"]);
    let first = started_file(holder.cmd(&start_in(&["cap0"], &id)));
    close(holder, &mut other, &[(id.clone(), true)]);
    let stopped = other.cmd(&stop_in(&first, &id));
    assert!(matches!(stopped, Event::Stopped(_)), "{stopped:?}");
    let second = started_file(other.cmd(&start_in(&["cap0"], &id)));
    assert_eq!(held(&mut other), [(id.clone(), true)]);
    // It asks all the time.
    until("the end of the reservation", || {
        held(&mut other).is_empty().then_some(())
    });
    server.logged(&id, "its connection was lost and nobody resumed it");
    assert_eq!(other.status().0, []);
    assert!(finished(&env, &second));
}

/// A `resume` that came in time is not refused because the agent was busy with a slow stop.
#[test]
fn a_resume_that_waits_in_the_agent_is_in_time() {
    let env = Env::new("cap0=idle;pa=idle,ignore_int;pb=idle");
    let server = env.serve_with_silence(3000);
    let (mut holder, mut other) = (server.connect(), server.connect());
    let mut back = server.connect();
    let two = started_file(other.cmd(&start_line(&["pa", "pb"])));
    let id = reserve_resumable(&mut holder, &["es-1"]);
    let file = started_file(holder.cmd(&start_in(&["cap0"], &id)));
    close(holder, &mut other, &[(id.clone(), true)]);
    // The guard of `pa` waits 5 s before it kills its tcpdump.
    other.send(&stop_line(&two));
    thread::sleep(Duration::from_millis(300));
    back.send(&resume_line(&id));
    assert!(matches!(other.ev(), Event::Stopped(_)));
    assert_eq!(back.ev(), Event::Reserved { id: id.clone() });
    assert_eq!(held(&mut back), [(id, false)]);
    assert_eq!(back.running().file, file);
}

/// One that came after the silence is refused, also when the agent was busy at that moment and had
/// not ended the reservation yet.
#[test]
fn a_resume_that_comes_too_late_to_a_busy_agent_is_refused() {
    let silence = Duration::from_millis(3000);
    let env = Env::new("cap0=idle;pa=idle,ignore_int;pb=idle");
    let server = env.serve_with_silence(3000);
    let (mut holder, mut other) = (server.connect(), server.connect());
    let mut back = server.connect();
    let two = started_file(other.cmd(&start_line(&["pa", "pb"])));
    let id = reserve_resumable(&mut holder, &["es-1"]);
    let file = started_file(holder.cmd(&start_in(&["cap0"], &id)));
    close(holder, &mut other, &[(id.clone(), true)]);
    // The guard of `pa` waits 5 s before it kills its tcpdump.
    other.send(&stop_line(&two));
    thread::sleep(silence + Duration::from_millis(100));
    back.send(&resume_line(&id));
    assert!(matches!(other.ev(), Event::Stopped(_)));
    let refused = error_msg(back.ev(), "resume");
    assert_eq!(refused, format!("the reservation {id} is not held"));
    assert_eq!(back.status().0, []);
    assert!(finished(&env, &file));
}
