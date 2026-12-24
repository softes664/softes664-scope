// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The signals that end a run in good order, for the agent and for `capture`.

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

/// SIGINT, SIGTERM and SIGHUP (a closed terminal), to be asked for before a handler is installed. A
/// SIGHUP that was ignored when this process started (`nohup`) is not among them: it stays ignored.
pub fn ending() -> Vec<libc::c_int> {
    let mut signals = vec![SIGINT, SIGTERM];
    if !ignored(SIGHUP) {
        signals.push(SIGHUP);
    }
    signals
}

/// The signal `sig` is ignored by this process (inherited, as long as no handler is installed).
#[expect(
    unsafe_code,
    reason = "libc FFI (sigaction, mem::zeroed), each block with its SAFETY comment"
)]
pub fn ignored(sig: libc::c_int) -> bool {
    // SAFETY: an all-zero sigaction is valid; sigaction(2) only fills it in.
    let mut now: libc::sigaction = unsafe { std::mem::zeroed() };
    // SAFETY: with a null new action sigaction(2) only writes the present one to `now`.
    let rc = unsafe { libc::sigaction(sig, std::ptr::null(), &raw mut now) };
    rc == 0 && now.sa_sigaction == libc::SIG_IGN
}
