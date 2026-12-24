// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;
use crate::remote::proto::SILENCE;

const S: Duration = Duration::from_secs(1);

fn table() -> Reservations {
    Reservations::new("0badf00d".into(), SILENCE)
}

fn reserve(end_systems: &[&str]) -> Reserve {
    Reserve {
        end_systems: end_systems.iter().map(|&e| e.into()).collect(),
        who: "softes664".into(),
        why: "board test es-tx".into(),
        resumable: false,
    }
}

#[expect(clippy::unnecessary_wraps, reason = "the check that `take` asks for")]
fn free(_: &str) -> Result<(), String> {
    Ok(())
}

/// Takes `end_systems` for `conn` at `now`, which must be given.
#[track_caller]
fn take(t: &mut Reservations, conn: u64, end_systems: &[&str], now: Instant) -> String {
    t.take(conn, reserve(end_systems), now, free).unwrap()
}

/// A command of `conn` that was heard as it came, at `at`.
fn sign(t: &mut Reservations, conn: u64, at: Instant) {
    t.heard(conn, at, at);
}

fn holders(t: &Reservations, end_systems: &[&str]) -> Vec<Option<String>> {
    end_systems
        .iter()
        .map(|es| t.of(es).map(|h| h.id.clone()))
        .collect()
}

#[test]
fn a_reservation_holds_its_end_systems_under_an_id() {
    let mut t = table();
    let now = Instant::now();
    let id = take(&mut t, 1, &["sabre", "p2020"], now);
    assert_eq!(id, "0badf00d-1");
    let id = Some(id);
    assert_eq!(
        holders(&t, &["sabre", "p2020", "other"]),
        [id.clone(), id, None]
    );
    assert_eq!(take(&mut t, 2, &["other"], now), "0badf00d-2");
    let list = t.list(now + 61 * S);
    assert_eq!(
        list[0],
        proto::Reservation {
            id: "0badf00d-1".into(),
            end_systems: vec!["sabre".into(), "p2020".into()],
            who: "softes664".into(),
            why: "board test es-tx".into(),
            held_ms: 61_000,
            lost: false,
        }
    );
    assert_eq!(list[1].id, "0badf00d-2");
}

#[test]
fn all_or_nothing_over_two_end_systems() {
    let mut t = table();
    let now = Instant::now();
    take(&mut t, 1, &["p2020"], now);
    let err = t.take(2, reserve(&["sabre", "p2020"]), now, free);
    assert_eq!(
        err,
        Err("p2020 is reserved by softes664: board test es-tx".into())
    );
    assert_eq!(t.of("sabre"), None);
    // Refused by the agent: the other End System is not taken either.
    let refuse = |es: &str| {
        if es == "p2020" {
            Err("captured".to_string())
        } else {
            Ok(())
        }
    };
    let mut t = table();
    let err = t.take(2, reserve(&["sabre", "p2020"]), now, refuse);
    assert_eq!(err, Err("captured".into()));
    assert_eq!(t.of("sabre"), None);
    // A refused reservation takes no number.
    assert_eq!(take(&mut t, 2, &["sabre"], now), "0badf00d-1");
}

#[test]
fn bad_end_systems_and_texts_are_refused() {
    let mut t = table();
    let now = Instant::now();
    let long = "x".repeat(MAX_RESERVE_TEXT + 1);
    let longest = "é".repeat(MAX_RESERVE_TEXT);
    let mut cases = vec![
        (reserve(&[]), "no End System given".to_string()),
        (
            reserve(&["sabre", "p2020", "sabre"]),
            "End System sabre given twice".into(),
        ),
    ];
    for (who, why, msg) in [
        ("", "w", "`who` must have 1 to 200 characters, it has 0"),
        ("a", "", "`why` must have 1 to 200 characters, it has 0"),
        (
            &long,
            "w",
            "`who` must have 1 to 200 characters, it has 201",
        ),
        ("a\tb", "w", "`who` has a control character"),
        ("a", "line\nnext", "`why` has a control character"),
        ("a", "\u{7f}", "`why` has a control character"),
    ] {
        let r = Reserve {
            who: who.into(),
            why: why.into(),
            ..reserve(&["sabre"])
        };
        cases.push((r, msg.into()));
    }
    for (r, msg) in cases {
        assert_eq!(t.take(1, r.clone(), now, free), Err(msg), "{r:?}");
    }
    assert_eq!(t.of("sabre"), None);
    let r = Reserve {
        who: longest.clone(),
        why: longest,
        ..reserve(&["sabre"])
    };
    assert!(t.take(1, r, now, free).is_ok());
}

#[test]
fn only_its_own_id_releases_a_reservation() {
    let mut t = table();
    let now = Instant::now();
    let id = take(&mut t, 1, &["sabre"], now);
    let other = take(&mut t, 2, &["p2020"], now);
    assert_eq!(t.release("0badf00d-9"), None);
    assert_eq!(t.release("0badf00d"), None);
    assert!(t.of("sabre").is_some());
    let held = t.release(&id).unwrap();
    assert_eq!(held.id, id);
    assert_eq!(holders(&t, &["sabre", "p2020"]), [None, Some(other)]);
    assert_eq!(t.release(&id), None);
}

#[test]
fn a_reservation_ends_with_its_connection() {
    let mut t = table();
    let now = Instant::now();
    let one = take(&mut t, 1, &["sabre"], now);
    let two = take(&mut t, 1, &["p2020"], now);
    let other = take(&mut t, 2, &["es-1"], now);
    let ended: Vec<String> = t.closed(1).into_iter().map(|h| h.id).collect();
    assert_eq!(ended, [one, two]);
    assert_eq!(t.closed(1), []);
    assert_eq!(
        holders(&t, &["sabre", "p2020", "es-1"]),
        [None, None, Some(other)]
    );
}

/// Takes `end_systems` for `conn` at `now`, resumable.
#[track_caller]
fn take_resumable(t: &mut Reservations, conn: u64, end_systems: &[&str], now: Instant) -> String {
    let r = Reserve {
        resumable: true,
        ..reserve(end_systems)
    };
    t.take(conn, r, now, free).unwrap()
}

/// The ids held, each with its mark `lost`.
fn marks(t: &Reservations, now: Instant) -> Vec<(String, bool)> {
    t.list(now).into_iter().map(|r| (r.id, r.lost)).collect()
}

#[test]
fn a_resumable_reservation_is_lost_with_its_connection_and_ends_with_the_silence() {
    let mut t = table();
    let t0 = Instant::now();
    let id = take_resumable(&mut t, 1, &["sabre"], t0);
    sign(&mut t, 1, t0 + 10 * S);
    // Counted from the last command, not from the end of the connection.
    assert_eq!(t.closed(1), []);
    assert_eq!(marks(&t, t0), [(id.clone(), true)]);
    assert_eq!(holders(&t, &["sabre"]), [Some(id.clone())]);
    assert_eq!(t.next_look(), Some(t0 + 70 * S));
    assert_eq!(t.silent(t0 + 69 * S), []);
    let ended = t.silent(t0 + 70 * S);
    assert_eq!((ended.len(), &ended[0].id), (1, &id));
    assert_eq!(holders(&t, &["sabre"]), [None]);
}

#[test]
fn a_resume_moves_a_reservation_and_counts_as_a_command() {
    let mut t = table();
    let t0 = Instant::now();
    let id = take_resumable(&mut t, 1, &["sabre"], t0);
    t.closed(1);
    t.resume(&id, 2, t0 + 50 * S).unwrap();
    assert_eq!(marks(&t, t0), [(id.clone(), false)]);
    assert_eq!(t.next_look(), Some(t0 + 110 * S));
    // From a connection that is still open too: its commands and its end then change nothing.
    t.resume(&id, 3, t0 + 60 * S).unwrap();
    sign(&mut t, 2, t0 + 70 * S);
    assert_eq!(t.closed(2), []);
    assert_eq!(marks(&t, t0), [(id.clone(), false)]);
    assert_eq!(t.next_look(), Some(t0 + 120 * S));
    sign(&mut t, 3, t0 + 80 * S);
    assert_eq!(t.next_look(), Some(t0 + 140 * S));
    assert!(t.release(&id).is_some());
}

#[test]
fn only_a_held_resumable_reservation_is_resumed() {
    let mut t = table();
    let t0 = Instant::now();
    let plain = take(&mut t, 1, &["sabre"], t0);
    let refused = t.resume(&plain, 2, t0 + S).unwrap_err();
    assert_eq!(refused, format!("the reservation {plain} is not resumable"));
    let refused = t.resume("0badf00d-9", 2, t0 + S).unwrap_err();
    assert_eq!(refused, "the reservation 0badf00d-9 is not held");
    // Neither moved nor heard.
    assert_eq!(t.next_look(), Some(t0 + 60 * S));
    assert_eq!(t.closed(1).len(), 1);
}

#[test]
fn a_resume_that_waits_keeps_its_reservation_only() {
    let mut t = table();
    let t0 = Instant::now();
    let id = take_resumable(&mut t, 1, &["sabre"], t0);
    let plain = take(&mut t, 1, &["p2020"], t0);
    for id in [&id, &plain] {
        let line = format!(r#"{{"cmd":"resume","id":"{id}"}}"#);
        assert_eq!(waiting_resume(&line).as_ref(), Some(id));
        t.resume_waits(id, t0 + 59 * S, t0 + 70 * S);
    }
    let ended: Vec<String> = t.silent(t0 + 70 * S).into_iter().map(|h| h.id).collect();
    assert_eq!(ended, [plain]);
    assert_eq!(marks(&t, t0), [(id, false)]);
    for line in [r#"{"cmd":"release","id":"a-1"}"#, r#"{"cmd":"resume"}"#] {
        assert_eq!(waiting_resume(line), None, "{line}");
    }
}

#[test]
fn a_silent_holder_loses_its_reservation() {
    let mut t = table();
    let t0 = Instant::now();
    let quiet = take(&mut t, 1, &["sabre"], t0);
    let talks = take(&mut t, 2, &["p2020"], t0);
    sign(&mut t, 2, t0 + 30 * S);
    assert_eq!(t.silent(t0 + 59 * S), []);
    let ended: Vec<String> = t.silent(t0 + 60 * S).into_iter().map(|h| h.id).collect();
    assert_eq!(ended, [quiet]);
    assert_eq!(t.silent(t0 + 89 * S), []);
    let ended: Vec<String> = t.silent(t0 + 90 * S).into_iter().map(|h| h.id).collect();
    assert_eq!(ended, [talks]);
}

/// A command that waited in the agent counts until it is seen, if it came before the silence was
/// over; later it is too late, however busy the agent was.
#[test]
fn a_command_counts_by_the_time_it_came() {
    let t0 = Instant::now();
    let seen = t0 + 100 * S;
    for (came, kept) in [(59, true), (60, false), (99, false)] {
        let mut t = table();
        let own = take(&mut t, 1, &["sabre"], t0);
        let lost = take_resumable(&mut t, 2, &["p2020"], t0);
        t.closed(2);
        t.heard(1, t0 + came * S, seen);
        t.resume_waits(&lost, t0 + came * S, seen);
        // seen a second time, it still waits
        t.heard(1, t0 + came * S, seen + S);
        t.resume_waits(&lost, t0 + came * S, seen + S);
        let ended: Vec<String> = t.silent(seen + S).into_iter().map(|h| h.id).collect();
        let next = kept.then_some(seen + 61 * S);
        let expected = if kept { vec![] } else { vec![own, lost] };
        assert_eq!((ended, t.next_look()), (expected, next), "{came}");
    }
}

/// A refusal names the holder before anything else: an End System captured in a reservation is
/// "reserved by", not "being captured".
#[test]
fn the_holder_is_named_before_other_refusals() {
    let mut t = table();
    let now = Instant::now();
    take(&mut t, 1, &["sabre"], now);
    let captured = |_: &str| Err("being captured".to_owned());
    let refused = t.take(2, reserve(&["sabre"]), now, captured).unwrap_err();
    assert_eq!(refused, "sabre is reserved by softes664: board test es-tx");
}

#[test]
fn the_next_look_is_when_the_first_holder_could_fall_silent() {
    let mut t = table();
    let t0 = Instant::now();
    assert_eq!(t.next_look(), None);
    take(&mut t, 1, &["sabre"], t0);
    take(&mut t, 2, &["p2020"], t0 + 5 * S);
    assert_eq!(t.next_look(), Some(t0 + 60 * S));
    sign(&mut t, 1, t0 + 10 * S);
    assert_eq!(t.next_look(), Some(t0 + 65 * S));
    t.closed(2);
    assert_eq!(t.next_look(), Some(t0 + 70 * S));
    t.closed(1);
    assert_eq!(t.next_look(), None);
}

#[test]
fn ids_of_two_agents_started_at_once_differ() {
    let now = Instant::now();
    let ids: Vec<String> = (0..2)
        .map(|_| {
            let mut t = Reservations::new(id_prefix().unwrap(), SILENCE);
            take(&mut t, 1, &["sabre"], now)
        })
        .collect();
    assert_ne!(ids[0], ids[1]);
    for id in &ids {
        let (prefix, n) = id.split_once('-').unwrap();
        assert_eq!(n, "1");
        assert!(
            prefix.len() == 8 && prefix.bytes().all(|c| c.is_ascii_hexdigit()),
            "{id}"
        );
    }
}
