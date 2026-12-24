// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Our pcapng read by other tools: `tcpdump -r` and `tshark -r` see every frame.
//! A tool that is not on PATH is skipped (printed "skipped").

use std::path::{Path, PathBuf};
use std::process::Command;

use scope_core::model::{LbSource, Meta, Net};
use scope_file::blocks::Stats;
use scope_file::pcap;
use scope_file::pcapng::Writer;

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data")
}

/// `tx_100` written as our pcapng (meta, table, one interface, stats); returns path and count.
fn write_tx100(name: &str) -> (PathBuf, usize) {
    let p = pcap::read(&std::fs::read(data_dir().join("tx_100.pcap")).unwrap()).unwrap();
    let table = std::fs::read(data_dir().join("tx_100.table.bin")).unwrap();
    let meta = Meta {
        board: Some("tx_100".into()),
        tpm: Some(3000),
        lb_a_ns: Some(195_000),
        lb_source: Some(LbSource::Console),
        periods: Some(40),
        speed_mbps: Some(100),
        ..Meta::default()
    };
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let mut w = Writer::create(&path, &meta, &[Some(Net::A)], Some(&table)).unwrap();
    w.add_interface("cap0").unwrap();
    let c = &p.channel;
    for (s, r) in c.stamps.iter().zip(&c.ranges) {
        w.write_frame(0, *s, &c.data[r.clone()]).unwrap();
    }
    let n = c.stamps.len();
    w.finish(&Stats {
        frames: vec![n as u64],
        drops: vec![0],
        stop_utc_ns: None,
        clocks: None,
    })
    .unwrap();
    (path, n)
}

/// Lines a tool prints for the file, or `None` when the tool is not on PATH.
fn tool_lines(tool: &str, args: &[&str], path: &Path) -> Option<Vec<String>> {
    let out = match Command::new(tool).args(args).arg(path).output() {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => panic!("{tool}: {e}"),
    };
    assert!(
        out.status.success(),
        "{tool} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

#[test]
fn tcpdump_reads_every_frame() {
    let (path, n) = write_tx100("compat_tcpdump.scope.pcapng");
    let Some(lines) = tool_lines("tcpdump", &["-n", "-r"], &path) else {
        println!("skipped: tcpdump not on PATH");
        return;
    };
    assert_eq!(lines.len(), n);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn tshark_reads_every_frame() {
    let (path, n) = write_tx100("compat_tshark.scope.pcapng");
    let Some(lines) = tool_lines("tshark", &["-n", "-r"], &path) else {
        println!("skipped: tshark not on PATH");
        return;
    };
    assert_eq!(lines.len(), n);
    std::fs::remove_file(&path).unwrap();
}
