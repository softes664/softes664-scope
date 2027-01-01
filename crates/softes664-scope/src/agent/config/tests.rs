// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Tests of `agent.toml`: defaults, refusals, `--check`.

use std::fs;
use std::num::NonZeroU32;

use super::*;
use crate::agent::ports::Network;
use crate::remote::address::SOCKET_PATH_LIMIT;

const PORTS: &str = r#"
[[port]]
name = "eth1"
end_system = "es-1"
network = "A"

[[port]]
name = "eth2"
end_system = "es-1"
network = "B"
"#;

fn ports() -> Vec<Port> {
    let port = |name: &str, network| Port {
        name: name.into(),
        end_system: "es-1".into(),
        network,
    };
    vec![port("eth1", Network::A), port("eth2", Network::B)]
}

fn mb(mb: u32) -> NonZeroU32 {
    NonZeroU32::new(mb).unwrap()
}

/// The example the packaging gives.
const EXAMPLE: &str = include_str!("../../../../../packaging/agent.toml");

/// The example has two channels of one End System and keeps every default.
#[test]
fn the_packaged_example_parses() {
    let port = |name: &str, network| Port {
        name: name.into(),
        end_system: "es-1".into(),
        network,
    };
    assert_eq!(
        parse(EXAMPLE),
        Ok(FileConfig {
            socket: DEFAULT_SOCKET.into(),
            data_dir: DEFAULT_DATA_DIR.into(),
            recorder: "/usr/local/bin/softes664-capture-agent".into(),
            recorder_config: "/etc/softes664-scope/capture-recorder.conf".into(),
            sysfs: "/sys".into(),
            sender_run: "/run/softes664-traffic-sender".into(),
            max_capture_mb: mb(2000),
            ports: vec![port("cap0", Network::A), port("cap1", Network::B)],
        })
    );
}

/// A key the example shows as a comment is one the file may have, at its default.
#[test]
fn the_keys_the_example_comments_out_are_the_defaults() {
    let shown: String = EXAMPLE
        .lines()
        .filter_map(|l| l.strip_prefix("#").filter(|l| l.contains(" = ")))
        .flat_map(|l| [l, "\n"])
        .collect();
    for key in [
        "socket",
        "data_dir",
        "recorder",
        "recorder_config",
        "max_capture_mb",
    ] {
        assert!(shown.contains(&format!("{key} = ")), "{key}: {shown}");
    }
    assert_eq!(parse(&format!("{shown}{EXAMPLE}")), parse(EXAMPLE));
}

/// The refusal of `text`, which names every one of `parts`.
#[track_caller]
fn refused(text: &str, parts: &[&str]) {
    let err = parse(text).expect_err(text);
    for part in parts {
        assert!(err.contains(part), "no {part:?} in {err:?} for {text}");
    }
}

/// The exit code, stdout and stderr of `--check` on a file holding `text`.
fn checked(text: &str) -> (u8, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agent.toml");
    fs::write(&path, text).unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = check(&path, &Instead::default(), &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn a_full_file_parses() {
    let text = format!(
        r#"
socket = "/tmp/a/agent.sock"
data_dir = "/data/scope"
recorder = "/opt/recorder"
recorder_config = "/opt/recorder.conf"
sysfs = "/tmp/sys"
sender_run = "/tmp/sender"
max_capture_mb = 500
{PORTS}"#
    );
    assert_eq!(
        parse(&text),
        Ok(FileConfig {
            socket: "/tmp/a/agent.sock".into(),
            data_dir: "/data/scope".into(),
            recorder: "/opt/recorder".into(),
            recorder_config: "/opt/recorder.conf".into(),
            sysfs: "/tmp/sys".into(),
            sender_run: "/tmp/sender".into(),
            max_capture_mb: mb(500),
            ports: ports(),
        })
    );
}

#[test]
fn a_file_with_ports_only_gets_the_defaults() {
    assert_eq!(
        parse(PORTS),
        Ok(FileConfig {
            socket: "/run/softes664-scope/agent.sock".into(),
            data_dir: "/var/lib/softes664-scope".into(),
            recorder: "/usr/local/bin/softes664-capture-agent".into(),
            recorder_config: "/etc/softes664-scope/capture-recorder.conf".into(),
            sysfs: "/sys".into(),
            sender_run: "/run/softes664-traffic-sender".into(),
            max_capture_mb: mb(2000),
            ports: ports(),
        })
    );
}

#[test]
fn a_file_without_a_port_is_refused() {
    refused("", &["[[port]]"]);
    refused("socket = \"/tmp/agent.sock\"\n", &["[[port]]"]);
}

#[test]
fn a_port_listed_twice_is_refused() {
    refused(&format!("{PORTS}{PORTS}"), &["\"eth1\"", "twice"]);
}

/// A refused port name, a network that is none and a repeated port are named with their line.
#[test]
fn bad_port_entries_name_their_line() {
    for name in ["../x", "", ".", "..", "a b", "abcdefghijklmnop"] {
        refused(&PORTS.replace("eth1", name), &["line 3", "port name"]);
    }
    refused(&PORTS.replace("\"B\"", "\"C\""), &["line 10", "`C`"]);
    refused(&PORTS.replace("eth2", "eth1"), &["line 8", "\"eth1\""]);
}

#[test]
fn a_missing_key_of_a_port_is_named() {
    for key in ["name", "end_system", "network"] {
        let without: String = PORTS
            .lines()
            .filter(|l| !l.starts_with(key))
            .flat_map(|l| [l, "\n"])
            .collect();
        refused(&without, &[&format!("`{key}`")]);
    }
}

#[test]
fn bad_port_values_name_their_key() {
    for (good, bad, parts) in [
        ("\"eth2\"", "\"../eth2\"", ["port name", "../eth2"]),
        ("\"B\"", "\"C\"", ["network", "`C`"]),
    ] {
        refused(&PORTS.replace(good, bad), &parts);
    }
    let long = "e".repeat(41);
    for name in ["", ".hidden", "two words", "a/b", &long] {
        let text = PORTS.replacen("es-1", name, 1);
        refused(&text, &["\"eth1\"", "end_system", &format!("{name:?}")]);
    }
}

#[test]
fn an_end_system_has_one_port_per_network() {
    let twice = PORTS.replace("\"B\"", "\"A\"");
    refused(
        &twice,
        &["\"eth1\"", "\"eth2\"", "end_system \"es-1\"", "network A"],
    );
    let two = twice.replacen("es-1", "es-2", 1);
    let names: Vec<String> = parse(&two)
        .unwrap()
        .ports
        .into_iter()
        .map(|p| p.end_system)
        .collect();
    assert_eq!(names, ["es-2", "es-1"]);
}

#[test]
fn a_board_and_a_speed_of_a_port_are_refused() {
    let board = "board = \"es-1\"";
    refused(&PORTS.replace("end_system = \"es-1\"", board), &["`board`"]);
    for line in [board, "speed_mbps = 100", "speeds_mbps = [10, 100]"] {
        let key = line.split_once(' ').unwrap().0;
        refused(&format!("{PORTS}{line}\n"), &[&format!("`{key}`")]);
    }
}

#[test]
fn paths_that_are_not_absolute_name_their_key() {
    for key in [
        "socket",
        "data_dir",
        "recorder",
        "recorder_config",
        "sysfs",
        "sender_run",
    ] {
        for value in ["", "some/path", "~/path"] {
            refused(
                &format!("{key} = \"{value}\"\n{PORTS}"),
                &[key, &format!("{value:?}"), "absolute"],
            );
        }
    }
}

/// A maximum size of 0 would end every capture at once.
#[test]
fn a_maximum_size_that_is_no_number_of_mb_names_its_key() {
    for value in ["0", "-1", "\"2GB\""] {
        let text = format!("max_capture_mb = {value}\n{PORTS}");
        refused(&text, &["line 1", "max_capture_mb"]);
    }
}

/// The agent knows no configuration tables: a file that still names their folders is refused by the key.
#[test]
fn table_roots_is_an_unknown_key() {
    let text = format!("table_roots = [\"/srv/tables\"]\n{PORTS}");
    refused(&text, &["line 1", "unknown field `table_roots`"]);
}

#[test]
fn a_socket_path_over_the_platform_limit_is_refused() {
    let socket = |len: usize| format!("socket = \"/{}\"\n{PORTS}", "s".repeat(len - 1));
    let limit = if cfg!(target_os = "linux") { 108 } else { 104 };
    refused(&socket(limit), &["socket", &limit.to_string()]);
    assert!(parse(&socket(limit - 1)).is_ok());
}

/// The limit is the system's own: a path the check takes can be bound, the next longer cannot.
#[test]
fn the_socket_path_limit_is_the_one_of_bind() {
    let dir = tempfile::tempdir().unwrap();
    let path = |len: usize| {
        let base = dir.path().as_os_str().len() + 1;
        dir.path().join("s".repeat(len - base))
    };
    let bind = std::os::unix::net::UnixListener::bind;
    assert!(bind(path(SOCKET_PATH_LIMIT - 1)).is_ok());
    assert!(bind(path(SOCKET_PATH_LIMIT)).is_err());
}

#[test]
fn unknown_keys_and_syntax_errors_name_the_line() {
    refused(
        &format!("sokcet = \"/tmp/s\"\n{PORTS}"),
        &["line 1", "sokcet"],
    );
    refused(&format!("{PORTS}mac = 1\n"), &["mac"]);
    // a key of a former version, so that a file with it is not taken for one of this
    let former = "tcpdump = \"/usr/bin/tcpdump\"\n";
    refused(&format!("{former}{PORTS}"), &["line 1", "`tcpdump`"]);
    refused(&format!("sysfs \"/sys\"\n{PORTS}"), &["line 1"]);
}

#[test]
fn load_names_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agent.toml");
    assert!(load(&path).unwrap_err().contains("agent.toml"));
    fs::write(&path, "[[port]\n").unwrap();
    let err = load(&path).unwrap_err();
    assert!(
        err.contains("agent.toml") && err.contains("line 1"),
        "{err}"
    );
    fs::write(&path, PORTS).unwrap();
    assert_eq!(load(&path).unwrap().file.ports, ports());
}

#[test]
fn check_prints_the_ports_of_a_good_file() {
    let (code, out, err) = checked(PORTS);
    assert_eq!((code, err.as_str()), (0, ""));
    let lines: Vec<Vec<&str>> = out
        .lines()
        .map(|l| l.split_whitespace().collect())
        .collect();
    assert_eq!(lines, [["eth1", "es-1", "A"], ["eth2", "es-1", "B"]]);
}

#[test]
fn check_refuses_a_bad_file_with_the_reason() {
    let (code, out, err) = checked(&PORTS.replace("\"B\"", "\"C\""));
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(
        err.contains("agent.toml") && err.contains("network"),
        "{err}"
    );
}

#[test]
fn check_refuses_a_missing_file() {
    let dir = tempfile::tempdir().unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let absent = dir.path().join("absent.toml");
    let code = check(&absent, &Instead::default(), &mut out, &mut err);
    assert_eq!((code, out.len()), (2, 0));
    let err = String::from_utf8(err).unwrap();
    assert!(err.contains("absent.toml"), "{err}");
}
