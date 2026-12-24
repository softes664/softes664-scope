// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Opening a run: the trio and its packed file give the same run; missing table or console,
//! a cut last period, bad files; a capture of another program (`plain.rs`).

use std::fs;
use std::path::{Path, PathBuf};

use scope_core::model::{IfaceStats, LbSource, Meta, Net, Run, RunStats, Warning, WarningKind};
use scope_file::blocks::Stats;
use scope_file::pcapng::Writer;
use scope_file::{OpenErrorKind, open, trio};

mod plain;

/// The warning of every trio: a pcap does not count lost frames.
const NO_COUNTS: WarningKind = WarningKind::DropsUnknown { partly: false };

/// `tests/data` of the repo.
fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data")
}

/// An empty scratch directory for one test.
fn scratch(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("open")
        .join(name);
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// Copies the `tx_100` files named by `exts` (e.g. `pcap`, `table.bin`) into `dir`.
fn copy_case(dir: &Path, exts: &[&str]) -> PathBuf {
    for e in exts {
        fs::copy(
            data().join(format!("tx_100.{e}")),
            dir.join(format!("tx_100.{e}")),
        )
        .unwrap();
    }
    dir.join("tx_100.pcap")
}

/// Packs a trio into `<case>.scope.pcapng` next to it and opens that file.
fn pack_and_open(pcap: &Path) -> Run {
    let out = trio::packed_path(pcap);
    trio::read(pcap, None, None)
        .unwrap()
        .write(&out, true)
        .unwrap();
    open(&out).unwrap()
}

/// `run` without its table file name (the trio's table file, or the packed file itself), to
/// compare a trio's run with its packed file's.
fn same(mut run: Run) -> Run {
    run.table_file = None;
    run
}

/// Kinds of the run-level warnings, in order.
fn run_warnings(run: &Run) -> Vec<WarningKind> {
    run.warnings
        .iter()
        .filter(|w| w.net.is_none())
        .map(|w| w.kind)
        .collect()
}

#[test]
fn trio_paths_follow_the_case_name() {
    let p = Path::new("some/dir/tx_100.pcap");
    assert_eq!(trio::case(p), "tx_100");
    assert_eq!(trio::table_path(p), Path::new("some/dir/tx_100.table.bin"));
    assert_eq!(
        trio::console_path(p),
        Path::new("some/dir/tx_100.console.log")
    );
    assert_eq!(
        trio::packed_path(p),
        Path::new("some/dir/tx_100.scope.pcapng")
    );
}

/// Copies the `tx_100` trio into `dir` in the run folder layout: `tx_100.bin.pcap`, and the
/// table `tables/tx_100.bin` and console log `tx_100.bin.log` when asked for.
fn copy_run_folder_case(dir: &Path, table: bool, log: bool) -> PathBuf {
    let pcap = dir.join("tx_100.bin.pcap");
    fs::copy(data().join("tx_100.pcap"), &pcap).unwrap();
    if table {
        fs::create_dir_all(dir.join("tables")).unwrap();
        fs::copy(
            data().join("tx_100.table.bin"),
            dir.join("tables/tx_100.bin"),
        )
        .unwrap();
    }
    if log {
        fs::copy(
            data().join("tx_100.console.log"),
            dir.join("tx_100.bin.log"),
        )
        .unwrap();
    }
    pcap
}

#[test]
fn run_folder_paths_drop_the_bin_of_the_case_name() {
    let p = Path::new("some/dir/tx_100.bin.pcap");
    assert_eq!(trio::case(p), "tx_100");
    assert_eq!(trio::table_path(p), Path::new("some/dir/tx_100.table.bin"));
    assert_eq!(
        trio::console_path(p),
        Path::new("some/dir/tx_100.console.log")
    );
    assert_eq!(
        trio::packed_path(p),
        Path::new("some/dir/tx_100.scope.pcapng")
    );
}

#[test]
fn run_folder_layout_gives_the_trio_run() {
    let dir = scratch("run_folder_layout");
    let pcap = copy_run_folder_case(&dir, true, true);
    assert_eq!(trio::find_table(&pcap), dir.join("tables/tx_100.bin"));
    assert_eq!(trio::find_console(&pcap), dir.join("tx_100.bin.log"));
    let src = trio::read(&pcap, None, None).unwrap();
    assert_eq!(src.console_file, Some(dir.join("tx_100.bin.log")));
    let run = open(&pcap).unwrap();
    assert_eq!(run.warnings, [Warning::run(NO_COUNTS)]);
    assert_eq!(
        run.table_file.as_deref(),
        Some(dir.join("tables/tx_100.bin").as_path())
    );
    let old = open(&data().join("tx_100.pcap")).unwrap();
    assert_eq!(same(run), same(old));
}

#[test]
fn run_folder_layout_without_table_or_log_warns() {
    let dir = scratch("run_folder_no_table");
    let pcap = copy_run_folder_case(&dir, false, true);
    assert_eq!(trio::find_table(&pcap), trio::table_path(&pcap));
    assert_eq!(
        run_warnings(&open(&pcap).unwrap()),
        [WarningKind::NoTable, NO_COUNTS]
    );

    let dir = scratch("run_folder_no_log");
    let pcap = copy_run_folder_case(&dir, true, false);
    // the tcpdump stderr next to the capture is never the console log
    fs::write(dir.join("tx_100.bin.tcpdump.log"), "tcpdump: listening\n").unwrap();
    assert_eq!(trio::find_console(&pcap), trio::console_path(&pcap));
    assert_eq!(trio::read(&pcap, None, None).unwrap().console_file, None);
    assert_eq!(
        run_warnings(&open(&pcap).unwrap()),
        [WarningKind::NoConsole, NO_COUNTS]
    );
}

#[test]
fn old_trio_names_win_over_the_run_folder_layout() {
    let dir = scratch("both_layouts");
    let pcap = copy_run_folder_case(&dir, false, false);
    fs::copy(
        data().join("tx_100.table.bin"),
        dir.join("tx_100.table.bin"),
    )
    .unwrap();
    fs::copy(
        data().join("tx_100.console.log"),
        dir.join("tx_100.console.log"),
    )
    .unwrap();
    fs::create_dir_all(dir.join("tables")).unwrap();
    fs::write(dir.join("tables/tx_100.bin"), b"junk").unwrap();
    fs::write(dir.join("tx_100.bin.log"), "junk\n").unwrap();
    assert_eq!(trio::find_table(&pcap), dir.join("tx_100.table.bin"));
    assert_eq!(trio::find_console(&pcap), dir.join("tx_100.console.log"));
    let run = open(&pcap).unwrap();
    assert_eq!(run.warnings, [Warning::run(NO_COUNTS)]);
}

#[test]
fn old_trio_never_takes_run_folder_names() {
    // without `.bin` in the stem, `tables/<stem>` and `<stem>.log` are not looked at
    let dir = scratch("old_no_run_folder");
    let pcap = copy_case(&dir, &["pcap"]);
    fs::create_dir_all(dir.join("tables")).unwrap();
    fs::copy(data().join("tx_100.table.bin"), dir.join("tables/tx_100")).unwrap();
    fs::copy(data().join("tx_100.console.log"), dir.join("tx_100.log")).unwrap();
    assert_eq!(trio::find_table(&pcap), trio::table_path(&pcap));
    assert_eq!(trio::find_console(&pcap), trio::console_path(&pcap));
    assert_eq!(
        run_warnings(&open(&pcap).unwrap()),
        [
            WarningKind::NoTable,
            WarningKind::NoConsole,
            NO_COUNTS,
            WarningKind::SpeedUnknown
        ]
    );
}

#[test]
fn run_folder_table_that_cannot_be_read_warns_naming_it() {
    let dir = scratch("run_folder_junk_table");
    let pcap = copy_run_folder_case(&dir, false, true);
    fs::create_dir_all(dir.join("tables")).unwrap();
    fs::write(dir.join("tables/tx_100.bin"), b"junk").unwrap();
    let run = open(&pcap).unwrap();
    assert_unusable_table(&run, "tx_100.bin", "not a configuration table");
    assert_eq!(
        run.table_file.as_deref(),
        Some(dir.join("tables/tx_100.bin").as_path())
    );
}

#[test]
fn table_and_log_are_found_each_in_its_own_layout() {
    // the trio's table with the run folder's log
    let dir = scratch("mixed_old_table");
    let pcap = copy_run_folder_case(&dir, false, true);
    fs::copy(
        data().join("tx_100.table.bin"),
        dir.join("tx_100.table.bin"),
    )
    .unwrap();
    assert_eq!(trio::find_table(&pcap), dir.join("tx_100.table.bin"));
    assert_eq!(trio::find_console(&pcap), dir.join("tx_100.bin.log"));
    let run = open(&pcap).unwrap();
    assert_eq!(run.warnings, [Warning::run(NO_COUNTS)]);
    // the run folder's table with the trio's log
    let dir = scratch("mixed_old_log");
    let pcap = copy_run_folder_case(&dir, true, false);
    fs::copy(
        data().join("tx_100.console.log"),
        dir.join("tx_100.console.log"),
    )
    .unwrap();
    assert_eq!(trio::find_table(&pcap), dir.join("tables/tx_100.bin"));
    assert_eq!(trio::find_console(&pcap), dir.join("tx_100.console.log"));
    let run = open(&pcap).unwrap();
    assert_eq!(run.warnings, [Warning::run(NO_COUNTS)]);
}

#[test]
fn one_bin_is_stripped_and_never_to_an_empty_case() {
    let p = Path::new("d/.bin.pcap");
    assert_eq!(trio::case(p), ".bin");
    assert_eq!(trio::find_table(p), Path::new("d/.bin.table.bin"));
    assert_eq!(trio::find_console(p), Path::new("d/.bin.console.log"));
    let dir = scratch("bin_bin");
    let pcap = dir.join("tx_100.bin.bin.pcap");
    fs::copy(data().join("tx_100.pcap"), &pcap).unwrap();
    assert_eq!(trio::case(&pcap), "tx_100.bin");
    assert_eq!(
        trio::packed_path(&pcap),
        dir.join("tx_100.bin.scope.pcapng")
    );
    fs::create_dir_all(dir.join("tables")).unwrap();
    fs::copy(
        data().join("tx_100.table.bin"),
        dir.join("tables/tx_100.bin.bin"),
    )
    .unwrap();
    fs::copy(
        data().join("tx_100.console.log"),
        dir.join("tx_100.bin.bin.log"),
    )
    .unwrap();
    assert_eq!(trio::find_table(&pcap), dir.join("tables/tx_100.bin.bin"));
    assert_eq!(trio::find_console(&pcap), dir.join("tx_100.bin.bin.log"));
}

#[cfg(unix)]
#[test]
fn run_folder_table_that_cannot_be_checked_is_an_error_naming_it() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("run_folder_locked_tables");
    let pcap = copy_run_folder_case(&dir, true, true);
    let tables = dir.join("tables");
    fs::set_permissions(&tables, fs::Permissions::from_mode(0o000)).unwrap();
    let checked = dir.join("tables/tx_100.bin").try_exists();
    let result = open(&pcap);
    fs::set_permissions(&tables, fs::Permissions::from_mode(0o755)).unwrap();
    if checked.is_ok() {
        // a user who reads every directory (root): nothing to check
        return;
    }
    let err = result.unwrap_err();
    assert!(matches!(err.kind, OpenErrorKind::Io(_)), "{err:?}");
    assert_eq!(err.file, dir.join("tables/tx_100.bin"));
}

#[test]
fn open_trio_gives_the_reference_run() {
    let run = open(&data().join("tx_100.pcap")).unwrap();
    assert_eq!(run.warnings, [Warning::run(NO_COUNTS)]);
    assert_eq!(run.channels.len(), 1);
    let ch = &run.channels[0];
    assert_eq!(ch.net, Net::A);
    assert_eq!(ch.iface, "pcap");
    assert_eq!(ch.frames.len(), 2240);
    let fit = ch.fit.unwrap();
    assert_eq!(fit.entry, 0);
    assert!((fit.drift_ppm + 0.157).abs() < 0.01, "{}", fit.drift_ppm);
    assert!((fit.spread_ns - 1570).abs() <= 1, "{}", fit.spread_ns);
    let counts: Vec<(u16, usize)> = ch.vls.iter().map(|r| (r.vl_id, r.frames.len())).collect();
    assert_eq!(counts, [(0x11, 640), (0x12, 320), (0x13, 1280)]);
    assert_eq!(run.meta.tpm, Some(3000));
    assert_eq!(run.meta.periods, Some(40));
    assert_eq!(run.meta.lb_a_ns, Some(195_000));
    assert_eq!(run.meta.late_max_a_ns, Some(9_666));
    assert_eq!(run.meta.lb_source, Some(LbSource::Console));
    assert!(run.meta.start_utc_ns.is_some());
}

#[test]
fn trio_and_its_packed_file_give_the_same_run() {
    let dir = scratch("same");
    let pcap = copy_case(&dir, &["pcap", "table.bin", "console.log"]);
    let trio_run = open(&pcap).unwrap();
    let packed = pack_and_open(&pcap);
    assert_eq!(same(packed), same(trio_run));
}

#[test]
fn packed_file_keeps_the_board_name() {
    let dir = scratch("board");
    let pcap = copy_case(&dir, &["pcap", "table.bin", "console.log"]);
    let mut src = trio::read(&pcap, None, None).unwrap();
    src.meta.board = Some("es-2".into());
    let out = dir.join("b.scope.pcapng");
    src.write(&out, true).unwrap();
    assert_eq!(open(&out).unwrap().meta.board.as_deref(), Some("es-2"));
}

#[test]
fn trio_without_table_gives_channels_only() {
    let dir = scratch("no_table");
    let pcap = copy_case(&dir, &["pcap", "console.log"]);
    let run = open(&pcap).unwrap();
    assert_eq!(run_warnings(&run), [WarningKind::NoTable, NO_COUNTS]);
    assert!(run.table.is_none());
    let ch = &run.channels[0];
    assert_eq!(ch.net, Net::A);
    assert!(ch.fit.is_none());
    // VLs from the 0x03 rule, no slots
    let counts: Vec<(u16, usize)> = ch.vls.iter().map(|r| (r.vl_id, r.frames.len())).collect();
    assert_eq!(counts, [(0x11, 640), (0x12, 320), (0x13, 1280)]);
    assert!(ch.vls.iter().all(|r| r.slots.is_empty()));
    // speed from the console: 100 Mb/s, 80 ns per byte of preamble, frame, FCS and IFG
    assert_eq!(run.meta.speed_mbps, Some(100));
    assert_eq!(run.count(WarningKind::SpeedUnknown), 0);
    for f in &ch.frames {
        assert_eq!(f.wire_ns, Some((i64::from(f.captured) + 24) * 80));
    }
    assert_eq!(same(pack_and_open(&pcap)), same(run.clone()));
}

#[test]
fn trio_without_table_and_console_has_unknown_speed() {
    let dir = scratch("no_table_no_console");
    let pcap = copy_case(&dir, &["pcap"]);
    let run = open(&pcap).unwrap();
    assert_eq!(
        run_warnings(&run),
        [
            WarningKind::NoTable,
            WarningKind::NoConsole,
            NO_COUNTS,
            WarningKind::SpeedUnknown
        ]
    );
    assert!(run.channels[0].frames.iter().all(|f| f.wire_ns.is_none()));
    assert_eq!(same(pack_and_open(&pcap)), same(run.clone()));
}

#[test]
fn trio_without_console_has_unknown_lb() {
    let dir = scratch("no_console");
    let pcap = copy_case(&dir, &["pcap", "table.bin"]);
    let run = open(&pcap).unwrap();
    assert_eq!(run_warnings(&run), [WarningKind::NoConsole, NO_COUNTS]);
    assert_eq!(run.meta.lb_a_ns, None);
    assert_eq!(run.meta.late_max_a_ns, None);
    assert_eq!(run.meta.lb_source, None);
    let ch = &run.channels[0];
    assert_eq!(ch.fit.unwrap().entry, 0);
    assert!(ch.frames.iter().all(|f| f.slot.is_some()));
    assert_eq!(same(pack_and_open(&pcap)), same(run.clone()));
}

#[test]
fn unusable_console_is_warned_in_trio_and_packed_file() {
    let dir = scratch("console_unusable");
    let pcap = copy_case(&dir, &["pcap", "table.bin"]);
    fs::write(trio::console_path(&pcap), "es_tx_run: net net=0 lb=0x249\n").unwrap();
    let run = open(&pcap).unwrap();
    assert_eq!(
        run_warnings(&run),
        [WarningKind::ConsoleUnusable, NO_COUNTS]
    );
    assert_eq!(same(pack_and_open(&pcap)), same(run.clone()));
}

#[test]
fn console_meta_with_tpm_zero_in_our_file_is_unusable() {
    // a console source with tpm 0 (unusable timer) gives the same warning as the trio path
    let src = trio::read(&data().join("tx_100.pcap"), None, None).unwrap();
    let out = scratch("tpm_zero").join("cap.scope.pcapng");
    let meta = Meta {
        tpm: Some(0),
        from_trio: false,
        ..src.meta.clone()
    };
    assert_eq!(meta.lb_source, Some(LbSource::Console));
    let mut w = Writer::create(&out, &meta, &[Some(Net::A)], src.table_bytes.as_deref()).unwrap();
    w.add_interface("cap0").unwrap();
    let ch = &src.channels[0];
    for (s, r) in ch.stamps.iter().zip(&ch.ranges) {
        w.write_frame(0, *s, &ch.data[r.clone()]).unwrap();
    }
    drop(w);
    let run = open(&out).unwrap();
    assert!(
        run_warnings(&run).contains(&WarningKind::ConsoleUnusable),
        "{:?}",
        run_warnings(&run)
    );
}

/// `tx_100.pcap` without the frames of its last period (39).
fn cut_last_period(dst: &Path) -> usize {
    let d = fs::read(data().join("tx_100.pcap")).unwrap();
    let u32_at = |p: usize| u32::from_le_bytes(d[p..p + 4].try_into().unwrap());
    let stamp = |p: usize| i64::from(u32_at(p)) * 1_000_000_000 + i64::from(u32_at(p + 4));
    let first = stamp(24);
    // period 39 starts 39 x 128 ms after the first frame (entry 0); the last entry of period 38
    // is well before that, and drift over 5 s is under 1 us
    let cut = first + 39 * 128_000_000 - 100_000;
    let mut out = d[..24].to_vec();
    let (mut pos, mut dropped) = (24, 0);
    while pos < d.len() {
        let end = pos + 16 + u32_at(pos + 8) as usize;
        if stamp(pos) < cut {
            out.extend_from_slice(&d[pos..end]);
        } else {
            dropped += 1;
        }
        pos = end;
    }
    fs::write(dst, out).unwrap();
    dropped
}

#[test]
fn cut_last_period_lists_its_slots_as_missing() {
    let dir = scratch("cut_period");
    let pcap = copy_case(&dir, &["table.bin", "console.log"]);
    assert_eq!(cut_last_period(&pcap), 56);
    let check = |run: &Run| {
        let ch = &run.channels[0];
        assert_eq!(ch.frames.len(), 2240 - 56);
        assert_eq!(run.count(WarningKind::Missing), 56);
        let empty: Vec<u32> = ch
            .vls
            .iter()
            .flat_map(|r| r.slots.iter())
            .filter(|s| s.frame.is_none())
            .map(|s| s.period)
            .collect();
        assert_eq!(empty, vec![39; 56]);
    };
    let run = open(&pcap).unwrap();
    check(&run);
    let packed = pack_and_open(&pcap);
    check(&packed);
    assert_eq!(same(packed), same(run));
}

#[test]
fn truncated_pcap_warns_with_the_frames_read() {
    let dir = scratch("truncated");
    let pcap = copy_case(&dir, &["table.bin", "console.log"]);
    let d = fs::read(data().join("tx_100.pcap")).unwrap();
    fs::write(&pcap, &d[..d.len() - 10]).unwrap();
    let run = open(&pcap).unwrap();
    assert_eq!(
        run_warnings(&run),
        [WarningKind::FileTruncated { frames: 2239 }, NO_COUNTS]
    );
    assert_eq!(run.channels[0].frames.len(), 2239);
}

/// Asserts that `run` has `tx_100`'s frames as a channel without slots and one run-wide
/// `TableUnusable` warning whose text names `file` and `what`.
fn assert_unusable_table(run: &Run, file: &str, what: &str) {
    assert!(run.table.is_none());
    assert_eq!(
        run.table_file.as_deref().and_then(Path::file_name),
        Some(std::ffi::OsStr::new(file))
    );
    let kinds = run_warnings(run);
    let bad: Vec<_> = kinds
        .iter()
        .filter_map(|k| match k {
            WarningKind::TableUnusable(e) => Some(e.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(bad.len(), 1, "{kinds:?}");
    assert!(bad[0].contains(what), "{}", bad[0]);
    assert!(!kinds.contains(&WarningKind::NoTable), "{kinds:?}");
    let ch = &run.channels[0];
    assert_eq!(ch.frames.len(), 2240);
    assert!(ch.vls.iter().all(|r| r.slots.is_empty()));
    assert_eq!(ch.fit, None);
}

/// `tx_100`'s table changed by `edit`.
fn bad_table(edit: impl Fn(&mut Vec<u8>)) -> Vec<u8> {
    let mut t = fs::read(data().join("tx_100.table.bin")).unwrap();
    edit(&mut t);
    t
}

#[test]
fn wrong_table_version_opens_with_a_warning_naming_the_table_file() {
    let dir = scratch("bad_table");
    let pcap = copy_case(&dir, &["pcap", "console.log"]);
    fs::write(trio::table_path(&pcap), bad_table(|t| t[5] = 3)).unwrap();
    let run = open(&pcap).unwrap();
    assert_unusable_table(&run, "tx_100.table.bin", "version 3");
    // packed as it is: the packed file opens the same way, naming itself
    let packed = pack_and_open(&pcap);
    assert_unusable_table(&packed, "tx_100.scope.pcapng", "version 3");
}

#[test]
fn table_that_is_not_a_table_or_cut_opens_with_a_warning() {
    let dir = scratch("junk_table");
    let pcap = copy_case(&dir, &["pcap", "console.log"]);
    fs::write(trio::table_path(&pcap), b"junk").unwrap();
    assert_unusable_table(
        &open(&pcap).unwrap(),
        "tx_100.table.bin",
        "not a configuration table",
    );
    fs::write(
        trio::table_path(&pcap),
        bad_table(|t| t.truncate(t.len() - 1)),
    )
    .unwrap();
    assert_unusable_table(&open(&pcap).unwrap(), "tx_100.table.bin", "shorter");
}

#[test]
fn table_entry_outside_the_period_opens_with_a_warning_naming_the_entry() {
    let dir = scratch("entry_time");
    let pcap = copy_case(&dir, &["pcap", "console.log"]);
    // entry 1's time (u32 BE, after the port records) at 128 ms
    let t = bad_table(|t| {
        let be = |at: usize, n: usize| {
            t[at..at + n]
                .iter()
                .fold(0usize, |v, &b| v << 8 | usize::from(b))
        };
        let at = be(60, 4) + 56 * be(50, 2) + 8;
        t[at..at + 4].copy_from_slice(&128_000u32.to_be_bytes());
    });
    fs::write(trio::table_path(&pcap), t).unwrap();
    let run = open(&pcap).unwrap();
    assert_unusable_table(&run, "tx_100.table.bin", "entry 1 at 128000 us");
}

#[test]
fn wrong_table_in_our_file_opens_with_a_warning_naming_our_file() {
    let dir = scratch("bad_table_block");
    let out = dir.join("bad.scope.pcapng");
    let mut src = trio::read(&data().join("tx_100.pcap"), None, None).unwrap();
    src.table_bytes = Some(bad_table(|t| t[5] = 3));
    src.write(&out, true).unwrap();
    assert_unusable_table(&open(&out).unwrap(), "bad.scope.pcapng", "version 3");
}

#[test]
fn given_table_or_log_must_exist() {
    let pcap = data().join("tx_100.pcap");
    let missing = data().join("nope.table.bin");
    let err = trio::read(&pcap, Some(&missing), None).unwrap_err();
    assert!(matches!(err.kind, OpenErrorKind::Io(_)), "{err:?}");
    assert!(err.to_string().contains("nope.table.bin"), "{err}");
    let missing = data().join("nope.console.log");
    let err = trio::read(&pcap, None, Some(&missing)).unwrap_err();
    assert!(err.to_string().contains("nope.console.log"), "{err}");
}

#[test]
fn missing_or_bad_file_is_an_error_naming_it() {
    let dir = scratch("bad_file");
    let err = open(&dir.join("absent.pcap")).unwrap_err();
    assert!(err.to_string().contains("absent.pcap"), "{err}");
    let junk = dir.join("junk.pcap");
    fs::write(&junk, b"not a capture file at all").unwrap();
    let err = open(&junk).unwrap_err();
    assert!(matches!(err.kind, OpenErrorKind::Pcap(_)), "{err:?}");
    assert!(err.to_string().contains("junk.pcap"), "{err}");
    let cut = dir.join("cut.scope.pcapng");
    fs::write(&cut, [0x0A, 0x0D, 0x0D, 0x0A, 0x1c, 0, 0]).unwrap();
    let err = open(&cut).unwrap_err();
    assert!(matches!(err.kind, OpenErrorKind::Pcapng(_)), "{err:?}");
    assert!(err.to_string().contains("cut.scope.pcapng"), "{err}");
}

#[test]
fn only_a_packed_trio_can_miss_its_console_log() {
    // a captured file never had one; without the board's values nothing is said about them
    let src = trio::read(&data().join("tx_100.pcap"), None, None).unwrap();
    let dir = scratch("no_lb_tags");
    for (from_trio, want) in [(false, vec![]), (true, vec![WarningKind::NoConsole])] {
        let meta = Meta {
            speed_mbps: Some(100),
            from_trio,
            ..Meta::default()
        };
        let out = dir.join(format!("{from_trio}.scope.pcapng"));
        let nets = [Some(Net::A)];
        let table = src.table_bytes.as_deref();
        let mut w = Writer::create(&out, &meta, &nets, table).unwrap();
        w.add_interface("cap0").unwrap();
        let ch = &src.channels[0];
        for (&stamp, range) in ch.stamps.iter().zip(&ch.ranges) {
            w.write_frame(0, stamp, &ch.data[range.clone()]).unwrap();
        }
        w.finish(&Stats::default()).unwrap();
        let run = open(&out).unwrap();
        let want = [want, vec![NO_COUNTS]].concat();
        assert_eq!(run_warnings(&run), want, "packed: {from_trio}");
        assert_eq!(run.meta.lb_source, None);
        assert_eq!(run.allowed_jitter_ns(Net::A), Some(196_960));
    }
}

/// Stop time of the capture files below.
const STOP: i64 = 1_796_919_300_000_000_000;

/// Our captured file (as the capture agent writes it): `tx_100`'s frames on interface `cap0`
/// (A) and an idle interface `port2` (B); `stats` as given, or no `stats` block (`None`,
/// interrupted writer).
fn captured(name: &str, stats: Option<Stats>) -> PathBuf {
    let src = trio::read(&data().join("tx_100.pcap"), None, None).unwrap();
    let out = scratch(name).join("cap.scope.pcapng");
    let meta = Meta {
        board: Some("bench".into()),
        from_trio: false,
        ..src.meta.clone()
    };
    let mut w = Writer::create(
        &out,
        &meta,
        &[Some(Net::A), Some(Net::B)],
        src.table_bytes.as_deref(),
    )
    .unwrap();
    w.add_interface("cap0").unwrap();
    w.add_interface("port2").unwrap();
    let ch = &src.channels[0];
    for (s, r) in ch.stamps.iter().zip(&ch.ranges) {
        w.write_frame(0, *s, &ch.data[r.clone()]).unwrap();
    }
    match stats {
        Some(st) => {
            w.finish(&st).unwrap();
        }
        None => drop(w),
    }
    out
}

fn iface(name: &str, net: Net, frames: Option<u64>, drops: Option<u64>) -> IfaceStats {
    IfaceStats {
        iface: name.into(),
        net: Some(net),
        frames,
        drops,
    }
}

/// The `Drops` warnings of a run: (network, n).
fn drops_warnings(run: &Run) -> Vec<(Option<Net>, u64)> {
    run.warnings
        .iter()
        .filter_map(|w| match w.kind {
            WarningKind::Drops { n } => Some((w.net, n)),
            _ => None,
        })
        .collect()
}

#[test]
fn stats_with_no_drops_reach_the_run() {
    let f = captured(
        "drops0",
        Some(Stats {
            frames: vec![2240, 0],
            drops: vec![0, 0],
            stop_utc_ns: Some(STOP),
            clocks: None,
        }),
    );
    let run = open(&f).unwrap();
    assert_eq!(
        run.stats,
        Some(RunStats {
            ifaces: vec![
                iface("cap0", Net::A, Some(2240), Some(0)),
                iface("port2", Net::B, Some(0), Some(0)),
            ],
            stop_utc_ns: Some(STOP),
        })
    );
    assert_eq!(drops_warnings(&run), []);
    // the idle B channel (the table schedules nothing on B) adds no warning at all
    assert_eq!(run.channels.len(), 2);
    assert_eq!(
        (run.channels[1].net, run.channels[1].frames.len()),
        (Net::B, 0)
    );
    assert_eq!(run.warnings, []);
}

#[test]
fn drops_on_one_interface_give_a_run_wide_warning() {
    let f = captured(
        "drops5",
        Some(Stats {
            frames: vec![2240, 0],
            drops: vec![0, 5],
            stop_utc_ns: Some(STOP),
            clocks: None,
        }),
    );
    let run = open(&f).unwrap();
    let st = run.stats.as_ref().unwrap();
    assert_eq!(st.ifaces[1], iface("port2", Net::B, Some(0), Some(5)));
    assert_eq!(st.drops(), Some(vec![(Some(Net::A), 0), (Some(Net::B), 5)]));
    assert_eq!(drops_warnings(&run), [(Some(Net::B), 5)]);
    // and nothing else
    assert_eq!(run.warnings.len(), 1);
    let w = run
        .warnings
        .iter()
        .find(|w| matches!(w.kind, WarningKind::Drops { .. }))
        .unwrap();
    assert_eq!((w.t_ns, w.frame), (0, None));
}

#[test]
fn stats_without_the_drops_tag_have_unknown_drops() {
    let f = captured(
        "drops_absent",
        Some(Stats {
            frames: vec![2240, 0],
            drops: Vec::new(),
            stop_utc_ns: Some(STOP),
            clocks: None,
        }),
    );
    let run = open(&f).unwrap();
    assert_eq!(
        run.stats,
        Some(RunStats {
            ifaces: vec![
                iface("cap0", Net::A, Some(2240), None),
                iface("port2", Net::B, Some(0), None),
            ],
            stop_utc_ns: Some(STOP),
        })
    );
    assert_eq!(run.stats.as_ref().unwrap().drops(), None);
    assert_eq!(drops_warnings(&run), []);
}

#[test]
fn file_without_stats_block_has_unknown_stats() {
    let f = captured("no_stats", None);
    let run = open(&f).unwrap();
    assert_eq!(
        run.stats,
        Some(RunStats {
            ifaces: vec![
                iface("cap0", Net::A, None, None),
                iface("port2", Net::B, None, None),
            ],
            stop_utc_ns: None,
        })
    );
}

#[test]
fn trio_and_its_packed_file_have_no_stats() {
    let dir = scratch("trio_stats");
    let pcap = copy_case(&dir, &["pcap", "table.bin", "console.log"]);
    let trio_run = open(&pcap).unwrap();
    assert!(trio_run.meta.from_trio);
    assert_eq!(trio_run.stats, None);
    let packed = pack_and_open(&pcap);
    assert!(packed.meta.from_trio);
    assert_eq!(packed.stats, None);
    assert_eq!(drops_warnings(&packed), []);
}

#[test]
fn write_without_overwrite_keeps_a_file_that_appeared_meanwhile() {
    // the output did not exist when pack looked, another process created it before the write:
    // it is kept (the check and the create are one step), nothing else is left behind
    let dir = scratch("write_race");
    let pcap = copy_case(&dir, &["pcap", "table.bin", "console.log"]);
    let src = trio::read(&pcap, None, None).unwrap();
    let out = dir.join("out.scope.pcapng");
    fs::write(&out, b"theirs").unwrap();
    let e = src.write(&out, false).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&out).unwrap(), b"theirs");
    // overwrite: replaced whole through a temporary file that does not stay
    src.write(&out, true).unwrap();
    assert_eq!(fs::read(&out).unwrap(), src.write_to(Vec::new()).unwrap());
    let names: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| {
            Path::new(n)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("tmp"))
        })
        .collect();
    assert_eq!(names, Vec::<String>::new());
    // a fresh path is created
    let fresh = dir.join("fresh.scope.pcapng");
    src.write(&fresh, false).unwrap();
    assert_eq!(fs::read(&fresh).unwrap(), fs::read(&out).unwrap());
}

#[test]
fn packed_file_keeps_the_interface_mac() {
    // Source::write_to writes the channel's MAC back as if_MACaddr (pack and re-save keep it).
    let dir = scratch("mac_kept");
    let src = dir.join("in.scope.pcapng");
    let mac = [0x02, 0x00, 0x00, 0x00, 0x00, 0x07];
    let mut w = Writer::create(&src, &Meta::default(), &[Some(Net::A)], None).unwrap();
    w.add_interface_with_mac("cap0", Some(mac)).unwrap();
    w.write_frame(0, 1_000, &[0x03; 60]).unwrap();
    drop(w);
    let source = scope_file::read(&src).unwrap();
    assert_eq!(source.channels[0].mac, Some(mac));
    let bytes = source.write_to(Vec::new()).unwrap();
    let cap = scope_file::pcapng::read(&bytes).unwrap();
    assert_eq!(cap.channels[0].mac, Some(mac));
}
