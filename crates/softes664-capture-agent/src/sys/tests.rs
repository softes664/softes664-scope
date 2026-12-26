// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A call that a signal interrupts.

use super::*;

/// Verifies: TOR-CAPAG-021 (holds)
#[test]
fn an_interrupted_call_is_made_again_until_it_answers() {
    let mut calls = 0;
    let answer = again(|| {
        calls += 1;
        if calls < 4 {
            Err(io::Error::from_raw_os_error(libc::EINTR))
        } else {
            Ok(calls)
        }
    });
    assert_eq!(answer.unwrap(), 4);
}

/// Verifies: TOR-CAPAG-021 (fails)
#[test]
fn every_other_error_is_the_answer() {
    for errno in [libc::EIO, libc::EAGAIN, libc::ENODEV] {
        let mut calls = 0;
        let answer = again(|| {
            calls += 1;
            Err::<(), _>(io::Error::from_raw_os_error(errno))
        });
        assert_eq!(answer.unwrap_err().raw_os_error(), Some(errno));
        assert_eq!(calls, 1);
    }
}
