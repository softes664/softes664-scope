// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the systemd units of the package say, as text; systemd itself does not run here.

use std::path::Path;

use softes664_traffic_sender::locks::RUN_FOLDER;

const SERVICE: &str = include_str!("../../../packaging/softes664-traffic-sender@.service");
const SOCKET: &str = include_str!("../../../packaging/softes664-traffic-sender.socket");

/// The program, as the units and the install script name it.
const PROGRAM: &str = "/usr/local/bin/softes664-traffic-sender";

/// The settings of `unit` in their order, each with its section: `Service.ExecStart`.
fn settings(unit: &str) -> Vec<(String, &str)> {
    let mut section = "";
    let mut settings = Vec::new();
    for line in unit.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            section = name;
            continue;
        }
        let (key, value) = line.split_once('=').expect("a setting");
        settings.push((format!("{section}.{key}"), value));
    }
    settings
}

/// The one value of `key` in `unit`.
fn value<'a>(unit: &'a str, key: &str) -> &'a str {
    let mut values = settings(unit).into_iter().filter(|(name, _)| name == key);
    let (_, value) = values.next().unwrap_or_else(|| panic!("no {key}"));
    assert!(values.next().is_none(), "{key} twice");
    value
}

/// The program is root: a setting that is missing, one more right or another limit is a decision, so
/// each of them stands here too.
#[test]
fn the_service_has_these_rights_and_no_other_setting() {
    let serve = format!(
        "{PROGRAM} serve --config /etc/softes664-scope/capture-recorder.conf --agent-data $AGENT_DATA $PORTS"
    );
    let put_back = format!("{PROGRAM} put-back");
    let mut wanted = vec![
        ("Unit.Description", "Traffic sender of softes664-scope"),
        ("Unit.CollectMode", "inactive-or-failed"),
        ("Service.ExecStart", &*serve),
        ("Service.ExecStopPost", &*put_back),
        ("Service.StandardInput", "socket"),
        ("Service.StandardOutput", "socket"),
        ("Service.StandardError", "journal"),
        (
            "Service.CapabilityBoundingSet",
            "CAP_NET_ADMIN CAP_NET_RAW CAP_SYS_NICE CAP_IPC_LOCK",
        ),
        ("Service.SupplementaryGroups", "softes664-scope"),
        ("Service.LimitMEMLOCK", "infinity"),
        ("Service.LimitRTPRIO", "50"),
        ("Service.NoNewPrivileges", "yes"),
        ("Service.ProtectSystem", "strict"),
        ("Service.PrivateTmp", "yes"),
        ("Service.ProtectHome", "yes"),
        ("Service.RuntimeDirectory", "softes664-traffic-sender"),
        ("Service.RuntimeDirectoryPreserve", "yes"),
        ("Service.KillMode", "mixed"),
        ("Service.TimeoutStopSec", "180"),
    ];
    let service = settings(SERVICE);
    let mut given: Vec<(&str, &str)> = service
        .iter()
        .map(|(key, value)| (&**key, *value))
        .collect();
    given.sort_unstable();
    wanted.sort_unstable();
    assert_eq!(given, wanted);
}

/// systemd makes the folder in which the program and the agent look by their own default.
#[test]
fn the_folder_of_the_notes_is_the_one_of_the_program() {
    let made = Path::new("/run").join(value(SERVICE, "Service.RuntimeDirectory"));
    assert_eq!(made, Path::new(RUN_FOLDER));
}

#[test]
fn the_socket_takes_one_connection_of_the_group_of_the_agent() {
    for (key, wanted) in [
        ("Socket.Accept", "yes"),
        ("Socket.MaxConnections", "1"),
        ("Socket.SocketGroup", "softes664-scope"),
        ("Socket.SocketMode", "0660"),
        ("Install.WantedBy", "sockets.target"),
    ] {
        assert_eq!(value(SOCKET, key), wanted, "{key}");
    }
}
