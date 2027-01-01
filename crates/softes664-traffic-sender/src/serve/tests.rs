// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What refuses a request before anything is changed. Its run has tests of its own.

use std::fs;
use std::path::Path;

use scope_core::frame::Net;

use super::*;
use crate::notes::Notes;
use crate::port;
use crate::refuse::{NoPair, PortRefusal};
use crate::request::BadRequest;
use crate::sim::stage::{CONFIG, Stage, request, traffic};
use crate::sim::{Change, SimHost};

/// The request for a file of each network.
fn good() -> Vec<u8> {
    request(&[traffic(Net::A, [0, 500]), traffic(Net::B, [0])])
}

/// Why a caller is refused that says `said` and then nothing more; the configuration file holds `config`.
/// The machine stays as it was.
fn refusal_of(said: Vec<u8>, config: Option<&str>) -> Refusal {
    let folder = tempfile::tempdir().unwrap();
    let mut stage = Stage::new();
    let refusal = refusal_on(&mut stage, folder.path(), said, config);
    assert_eq!(stage.host.changes, []);
    refusal
}

/// The same on `stage`, with `folder` as the folder of the program. It is what the caller was told
/// after `hello`.
fn refusal_on(stage: &mut Stage, folder: &Path, said: Vec<u8>, config: Option<&str>) -> Refusal {
    stage.heard.clear();
    let (caller, input) = Input::by_hand();
    caller.send(Ok(said)).unwrap();
    drop(caller);
    let mut output = stage.output.clone();
    let end = stage.serve_on(folder, config, input, &mut output);
    let refusal = end.why.expect("it is refused");
    let hello = Answer::Hello {
        proto: 2,
        version: env!("CARGO_PKG_VERSION").to_owned(),
    };
    let cause = refusal.to_string();
    let answers = stage.heard.iter().map(|heard| heard.answer.clone());
    let answers: Vec<Answer> = answers.collect();
    assert_eq!(answers, [hello, Answer::Refused { cause }]);
    assert_eq!((end.begun, end.left), (false, vec![]));
    refusal
}

#[test]
fn a_broken_request_is_refused() {
    let cut = good()[..good().len() - 1].to_vec();
    let too_many = [good(), b"d".to_vec()].concat();
    for (said, why) in [
        (vec![], BadRequest::Cut),
        (cut, BadRequest::Cut),
        (too_many, BadRequest::TooMany),
    ] {
        assert_eq!(refusal_of(said, Some(CONFIG)), Refusal::Request(why));
    }
}

#[test]
fn a_program_that_is_to_end_refuses() {
    let folder = tempfile::tempdir().unwrap();
    let mut stage = Stage::new();
    stage.told_to_end = true;
    let end = stage.serve(folder.path(), Some(CONFIG), b"{".to_vec());
    assert_eq!(end.why, Some(Refusal::Request(BadRequest::ToldToEnd)));
}

#[test]
fn a_configuration_file_that_is_no_use_is_refused() {
    for config in [None, Some("junk\n")] {
        let refusal = refusal_of(good(), config);
        assert!(matches!(refusal, Refusal::Config(_)), "{refusal:?}");
    }
}

#[test]
fn files_that_are_no_use_are_refused() {
    let two = request(&[traffic(Net::A, [0]), traffic(Net::A, [0])]);
    let refusal = refusal_of(two, Some(CONFIG));
    assert!(matches!(refusal, Refusal::NoPair(NoPair::Network(_))));
    let junk =
        "{\"cmd\":\"prepare\",\"speed_mbps\":100,\"ports\":[{\"port\":\"tx1\",\"bytes\":3}]}\nabc";
    let refusal = refusal_of(junk.into(), Some(CONFIG));
    assert!(matches!(refusal, Refusal::NoTrafficFile { .. }));
    let dense = request(&[traffic(Net::A, (0..2_000).map(|n| n * 20))]);
    let refusal = refusal_of(dense, Some(CONFIG));
    assert!(matches!(refusal, Refusal::TooDense { .. }), "{refusal:?}");
}

#[test]
fn the_look_at_the_machine_refuses() {
    let refusal = refusal_of(good(), Some(&CONFIG.replace("launchtime", "none")));
    let is_card = |why: &PortRefusal| matches!(why, PortRefusal::CannotSend(_));
    assert!(matches!(&refusal, Refusal::Port { port, why } if port == "tx1" && is_card(why)));
}

/// A sending that was killed when both ports were set.
fn killed_sending(folder: &Path) -> Stage {
    let mut stage = Stage::new();
    let run = RunFolder::new(folder.to_owned());
    let mut notes = Notes::begin(run.notes()).unwrap();
    for name in ["tx1", "tx2"] {
        port::set(name, 100, &mut stage.host, &run, &mut notes).unwrap();
    }
    stage.host.next_program();
    stage
}

/// The caller is gone once its request is whole, so nothing else is done.
#[test]
fn what_an_earlier_run_left_is_put_back_first() {
    let folder = tempfile::tempdir().unwrap();
    let mut stage = killed_sending(folder.path());
    let (caller, input) = Input::by_hand();
    caller.send(Ok(good())).unwrap();
    drop(caller);
    let mut output = stage.output.clone();
    let end = stage.serve_on(folder.path(), Some(CONFIG), input, &mut output);
    assert_eq!((end.begun, end.why, end.left), (false, None, vec![]));
    assert_eq!(stage.host.later(), SimHost::new().later());
}

#[test]
fn what_cannot_be_put_back_refuses() {
    let folder = tempfile::tempdir().unwrap();
    let mut stage = killed_sending(folder.path());
    stage.host.broken = Some(("tx2", Change::Rate));
    let mut refusal = || refusal_on(&mut stage, folder.path(), good(), Some(CONFIG));
    let first = refusal();
    assert!(matches!(&first, Refusal::NotPutBack(left) if left.len() == 1));
    fs::write(folder.path().join("notes"), "junk\n").unwrap();
    let second = refusal();
    assert!(matches!(second, Refusal::RunFolder(_)), "{second:?}");
}

#[test]
fn one_program_runs_at_a_time() {
    let folder = tempfile::tempdir().unwrap();
    let run = RunFolder::new(folder.path().to_owned());
    let _lock = run.lock().unwrap();
    let mut stage = Stage::new();
    let refusal = refusal_on(&mut stage, folder.path(), good(), Some(CONFIG));
    assert_eq!(refusal, Refusal::Busy);
    assert_eq!(stage.host.changes, []);
}
