// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A capture file whose `meta` tag 15 says that the computer stamped the frames: no command opens
//! it.

use super::*;

/// The refusal, after the name of the file.
const REFUSAL: &str = "run.scope.pcapng: the computer stamped these frames, not a capture card: \
    their times are too coarse to judge the schedule by, so the file is not opened (any program \
    that reads pcapng shows its frames)\n";

/// The file, as `run.scope.pcapng` in the folder `name`.
fn file(name: &str) -> PathBuf {
    let path = tempdir(name).join("run.scope.pcapng");
    fs::write(&path, stamped_by_the_computer()).unwrap();
    path
}

/// `args` with the file `path` after the first of them end with status 1, nothing on stdout and
/// the refusal alone on stderr.
#[track_caller]
fn refused(path: &Path, args: &[&str]) {
    let out = scope()
        .arg(args[0])
        .arg(path)
        .args(&args[1..])
        .output()
        .unwrap();
    let err = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(1), "{args:?}: {err}");
    assert!(out.stdout.is_empty(), "{args:?}");
    assert!(err.ends_with(REFUSAL), "{args:?}: {err}");
    assert_eq!(err.lines().count(), 1, "{args:?}: {err}");
}

#[test]
fn info_refuses_it() {
    let path = file("computer_stamps_info");
    refused(&path, &["info"]);
    refused(&path, &["info", "--json"]);
    refused(&path, &["info", "--find", "vl 17"]);
    refused(&path, &["info", "--find", "vl 17", "--json"]);
}

#[test]
fn pack_refuses_it_and_writes_nothing() {
    let path = file("computer_stamps_pack");
    let table = data().join("tx_100.table.bin");
    let out = path.with_file_name("out.scope.pcapng");
    let out = out.to_str().unwrap();
    refused(&path, &["pack"]);
    refused(&path, &["pack", "--table", table.to_str().unwrap()]);
    refused(&path, &["pack", "-o", out, "--force"]);
    let left = fs::read_dir(path.parent().unwrap()).unwrap().count();
    assert_eq!(left, 1, "only the file itself");
}

#[cfg(feature = "gui")]
#[test]
fn view_refuses_it_before_a_window() {
    let path = file("computer_stamps_view");
    refused(&path, &["view"]);
    refused(&path, &["view", "--at", "5"]);
    refused(&path, &["view", "--find", "vl 17"]);
}
