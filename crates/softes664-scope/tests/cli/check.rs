// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Command-line behaviour of `agent`: its configuration file and `--check`.

use std::fs;
use std::path::Path;
use std::time::Duration;

use predicates::prelude::*;

use super::{recordable_card, recorder_keys, scope, tempdir};

const DEADLINE: Duration = Duration::from_secs(20);

#[test]
fn check_prints_the_ports_or_the_reason() {
    let dir = tempdir("agent-check");
    let path = dir.join("agent.toml");
    let port = "[[port]]\nname = \"eth1\"\nend_system = \"es-1\"\nnetwork = \"A\"\n";
    let check = |text: String| {
        // A sysfs without cards: what this machine has is not judged.
        let sysfs = format!("sysfs = '{}'\n", dir.display());
        fs::write(&path, sysfs + &text).unwrap();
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

/// A file of an older agent, with the folders of its configuration tables: the check and the start both
/// name the key.
#[test]
fn table_roots_is_refused_by_the_check_and_by_the_start() {
    let path = tempdir("agent-table-roots").join("agent.toml");
    let port = "[[port]]\nname = \"eth1\"\nend_system = \"es-1\"\nnetwork = \"A\"\n";
    fs::write(&path, format!("table_roots = [\"/srv/tables\"]\n{port}")).unwrap();
    for check in [&["--check"][..], &[]] {
        scope()
            .args(["agent", "--config"])
            .arg(&path)
            .args(check)
            .timeout(DEADLINE)
            .assert()
            .code(2)
            .stdout("")
            .stderr(predicate::str::contains("unknown field `table_roots`"));
    }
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

/// Before an installation the file is checked with the recorder and the configuration of it that are
/// to be installed, wherever `agent.toml` says they will be. A start takes neither option.
#[test]
fn only_a_check_takes_another_recorder_and_its_configuration() {
    let dir = tempdir("agent-check-staged");
    let config = dir.join("agent.toml");
    recordable_card(&dir.join("sys/class/net/eth1"));
    let text = format!(
        "sysfs = '{0}/sys'\nrecorder = '{0}/absent'\nrecorder_config = '{0}/absent.conf'\n\
         [[port]]\nname = \"eth1\"\nend_system = \"es-1\"\nnetwork = \"A\"\n",
        dir.display()
    );
    fs::write(&config, text).unwrap();
    fs::write(dir.join("recorder"), "").unwrap();
    let may_run = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    fs::set_permissions(dir.join("recorder"), may_run).unwrap();
    recorder_keys(&dir, &dir.join("recorder"));
    let agent = |args: &[&str]| {
        scope()
            .current_dir(&dir)
            .args(["agent", "--config", "agent.toml"])
            .args(args)
            .timeout(DEADLINE)
            .assert()
    };
    let recorder = ["--recorder", "recorder"];
    let conf = ["--recorder-config", "recorder.conf"];

    agent(&["--check"])
        .code(2)
        .stderr(predicate::str::contains("absent\n").and(predicate::str::contains("absent.conf:")));
    agent(&["--check", recorder[0], recorder[1]])
        .code(2)
        .stderr(predicate::str::contains("absent\n").not());
    agent(&[&["--check"], &recorder[..], &conf[..]].concat())
        .code(0)
        .stdout("eth1  es-1  A\n");
    for alone in [recorder, conf] {
        agent(&alone)
            .code(2)
            .stdout("")
            .stderr(predicate::str::contains("--check"));
    }
}
