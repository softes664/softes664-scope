// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The capture agent seen from both ends: the line protocol (`proto`) shared by the agent and its
//! clients, the client (`client`) with the agent's address (`address`) and the ssh tunnel
//! (`tunnel`), whose ssh is a child process (`process`).

pub mod address;
pub mod client;
#[cfg(test)]
pub mod fake_ssh;
mod process;
pub mod proto;
mod tunnel;

use std::time::Duration;

/// `default`, or a shorter time for the tests: the value of the environment variable `name`
/// (`SCOPE_TEST_*_MS`) in ms, when it is a number from 1 up to `default`.
pub fn test_ms(name: &str, default: Duration) -> Duration {
    shorter(std::env::var(name).ok().as_deref(), default)
}

/// `ms` (milliseconds) when it is a number from 1 up to `default`, else `default`.
fn shorter(ms: Option<&str>, default: Duration) -> Duration {
    ms.and_then(|v| v.parse().ok())
        .filter(|&ms| ms > 0)
        .map(Duration::from_millis)
        .filter(|&d| d <= default)
        .unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_may_only_shorten_a_time() {
        let s = Duration::from_secs(10);
        assert_eq!(shorter(Some("100"), s), Duration::from_millis(100));
        assert_eq!(shorter(Some("10000"), s), s);
        for bad in [
            None,
            Some(""),
            Some("0"),
            Some("x"),
            Some("10001"),
            Some("-1"),
        ] {
            assert_eq!(shorter(bad, s), s, "{bad:?}");
        }
        assert_eq!(shorter(Some(&u64::MAX.to_string()), s), s);
    }
}
