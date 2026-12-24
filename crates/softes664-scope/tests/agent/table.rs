// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The `table` command: the bytes of a file under a table root, and nothing else; a `start`
//! without a table.

use super::*;

fn table_line(path: &Path) -> String {
    format!(r#"{{"cmd":"table","path":"{}"}}"#, path.display())
}

#[test]
fn table_gives_the_bytes_of_a_file_under_a_root() {
    let env = Env::new("");
    let path = env.root().join("t.table.bin");
    // the client decodes it, not the agent
    for bytes in [fs::read(data("tx_100.table.bin")).unwrap(), b"junk".into()] {
        fs::write(&path, &bytes).unwrap();
        let server = env.serve();
        let mut c = server.connect();
        let size = bytes.len() as u64;
        assert_eq!(c.cmd(&table_line(&path)), Event::Data { size });
        assert_eq!(c.payload(size).unwrap(), bytes);
        let sha256 = sha256_hex(&bytes);
        assert_eq!(c.ev(), Event::Done { sha256 });
    }
}

/// A larger one, with base64, would not fit into the line of a `start`.
#[test]
fn table_gives_at_most_32_mib() {
    let env = Env::new("");
    let path = env.root().join("t.table.bin");
    let file = fs::File::create(&path).unwrap();
    let server = env.serve();
    let mut c = server.connect();
    file.set_len((32 << 20) + 1).unwrap();
    let msg = error_msg(c.cmd(&table_line(&path)), "table");
    assert!(msg.contains("larger than 32 MiB"), "{msg}");
    let size = 32 << 20;
    file.set_len(size).unwrap();
    assert_eq!(c.cmd(&table_line(&path)), Event::Data { size });
}

#[test]
fn table_is_confined_to_the_roots() {
    let env = Env::new("");
    let outside = env.dir.path().join("outside.table.bin");
    fs::copy(data("tx_100.table.bin"), &outside).unwrap();
    let link = env.root().join("link.table.bin");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let dotdot = env.root().join("../../../outside.table.bin");
    let server = env.serve();
    let mut c = server.connect();
    for (path, why) in [
        (outside, "root"),
        (link, "root"),
        (dotdot, "root"),
        (env.root().join("none.bin"), "none.bin"),
        (env.root(), "not a file"),
        ("t.table.bin".into(), "t.table.bin"),
    ] {
        let msg = error_msg(c.cmd(&table_line(&path)), "table");
        assert!(msg.contains(why), "{path:?}: {msg}");
    }
}

/// A `start` with a speed and no table: the file has no `table` block and the speed in its meta;
/// the card runs at that speed until the stop and is put back then.
#[test]
fn a_start_without_a_table_captures_at_its_speed() {
    let env = Env::new("cap0=idle");
    env.set_sys("cap0", "card", AUTO);
    let server = env.serve();
    let mut c = server.connect();
    let line = r#"{"cmd":"start","ports":["cap0"],"speed_mbps":10}"#;
    let file = started_file(c.cmd(line));
    assert_eq!(env.card("cap0"), fixed(10));
    assert!(matches!(c.cmd(&stop_line(&file)), Event::Stopped(_)));
    assert_eq!(env.card("cap0"), AUTO);
    let cap = env.capture(&file);
    assert_eq!(cap.table, None);
    assert_eq!(cap.meta.unwrap().speed_mbps, Some(10));
}
