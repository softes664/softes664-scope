// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Who stamps the frames of a `capture`: the cards, and there is no choice.

use super::*;

#[test]
fn a_port_without_the_cards_stamps_ends_the_capture() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=nopace,nohw");
    let mut cmd = capture(&env, &env.unix());
    cmd.args(["--seconds", "1"]);
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    let why = "port cap0 has no hardware time stamps (tcpdump -J lists no adapter_unsynced)";
    assert!(r.stderr.contains(why), "{}", r.stderr);
    assert!(!env.path("out.scope.pcapng").exists());
}

#[test]
fn stamps_is_an_unknown_option() {
    let env = CaptureEnv::new();
    let unix = env.unix();
    let args = ["--host", &unix, "--speed", "100", "--stamps", "host"];
    let err = usage_error(&env, &args);
    assert!(err.contains("unexpected argument '--stamps'"), "{err}");
}
