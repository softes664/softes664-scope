// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Command-line behaviour of `agent`: its configuration file and `--check`.

use std::fs;
use std::path::Path;
use std::time::Duration;

use predicates::prelude::*;

use super::{scope, tempdir};

const DEADLINE: Duration = Duration::from_secs(20);

#[test]
fn check_prints_the_ports_or_the_reason() {
    let dir = tempdir("agent-check");
    let path = dir.join("agent.toml");
    let port = "[[port]]\nname = \"eth1\"\nend_system = \"es-1\"\nnetwork = \"A\"\n";
    let check = |text: String| {
        fs::write(&path, text).unwrap();
        scope()
            .args(["agent", "--config"])
            .arg(&path)
            .arg("--check")
            .timeout(DEADLINE)
            .assert()
    };
    check(port.to_owned())
        .code(0)
        .stdout(predicate::str::contains("eth1"));
    check(format!("{port}speeds_mbps = [100]\n"))
        .code(2)
        .stdout("")
        .stderr(predicate::str::contains("speeds_mbps"));
}

/// The example that a user copies.
#[test]
fn the_example_of_the_package_passes() {
    let example = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/agent.toml");
    scope()
        .args(["agent", "--config", example, "--check"])
        .timeout(DEADLINE)
        .assert()
        .code(0)
        .stdout("cap0  es-1  A\ncap1  es-1  B\n")
        .stderr("");
}

/// Without `--config` the file is the one of the installed service; a machine may have it or not.
#[test]
fn without_a_config_the_file_of_the_service_is_read() {
    let file = "/etc/softes664-scope/agent.toml";
    let check = |args: &[&str]| {
        let out = scope()
            .arg("agent")
            .args(args)
            .arg("--check")
            .timeout(DEADLINE)
            .output()
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (out.status.code(), text(out.stdout), text(out.stderr))
    };
    let default = check(&[]);
    assert_eq!(default, check(&["--config", file]));
    if !Path::new(file).exists() {
        assert_eq!(default.0, Some(2), "{}", default.2);
        assert!(default.2.contains(file), "{}", default.2);
    }
}

#[test]
fn an_agent_whose_file_is_refused_does_not_start() {
    let absent = tempdir("agent-refused").join("absent.toml");
    scope()
        .args(["agent", "--config"])
        .arg(&absent)
        .timeout(DEADLINE)
        .assert()
        .code(2)
        .stdout("")
        .stderr(predicate::str::contains("absent.toml"));
}
