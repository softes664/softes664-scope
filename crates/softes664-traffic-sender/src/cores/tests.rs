// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664

use super::*;

fn set(list: &str) -> Processors {
    Processors::from_list(list).unwrap()
}

/// The shares of the processors `allowed` of a machine with `cores`, each a list.
fn of(allowed: &str, cores: &[&str]) -> Option<(Processors, Processors)> {
    let of_core = |processor| {
        let is_in = |core: &&&str| set(core).numbers().any(|number| number == processor);
        let core = cores.iter().find(is_in).unwrap();
        Ok(format!("{core}\n"))
    };
    let shares = shares(&set(allowed), of_core).unwrap()?;
    Some((shares.sending, shares.recording))
}

fn told(sending: &str, recording: &str) -> (Processors, Processors) {
    (set(sending), set(recording))
}

#[test]
fn the_last_core_sends_and_the_others_record() {
    let of_two = ["0,4", "1,5", "2,6", "3,7"];
    assert_eq!(of("0-7", &of_two), Some(told("3,7", "0-2,4-6")));
    assert_eq!(of("0-3", &["0", "1", "2", "3"]), Some(told("3", "0-2")));
    // One core.
    assert_eq!(of("0-1", &["0-1"]), None);
}

/// One processor of the last core is left to it, and one of the first.
#[test]
fn a_thread_that_may_not_use_all_processors() {
    let of_two = ["0,4", "1,5", "2,6", "3,7"];
    assert_eq!(of("1-2,4-6", &of_two), Some(told("2,6", "1,4-5")));
    assert_eq!(of("0-6", &of_two), Some(told("3", "0-2,4-6")));
}

#[test]
fn nothing_is_shared_out_without_the_files() {
    let folder = tempfile::tempdir().unwrap();
    assert!(shares(&set("0-3"), |processor| of_core(folder.path(), processor)).is_err());
}
