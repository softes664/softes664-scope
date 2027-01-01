// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The query matcher on the first bench capture (`tests/data/sabre_tx100.scope.pcapng`): its
//! counts are those of `tests/data/README.md`.

use std::path::Path;

use scope_core::model::Run;
use scope_core::query;
use scope_file::open;

fn sabre() -> Run {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/sabre_tx100.scope.pcapng");
    open(&path).expect("sabre_tx100 opens")
}

fn count(run: &Run, s: &str) -> usize {
    let q = query::parse(s).unwrap_or_else(|e| panic!("`{s}`: {e}"));
    query::find(run, &q)
        .unwrap_or_else(|e| panic!("`{s}`: {e}"))
        .len()
}

#[test]
fn vl_and_traffic_words_count_the_frames_of_the_readme() {
    let run = sabre();
    assert_eq!(count(&run, "vl 17"), 640);
    assert_eq!(count(&run, "vl 18"), 320);
    assert_eq!(count(&run, "vl 19"), 1280);
    assert_eq!(count(&run, "vlframes"), 2240);
    assert_eq!(count(&run, "arp"), 6);
    assert_eq!(count(&run, "tftp"), 73);
    assert_eq!(count(&run, "arp tftp"), 79);
    assert_eq!(count(&run, "other"), 79);
    assert_eq!(count(&run, "net A vl 17"), 640);
}

#[test]
fn no_frame_is_from_the_host() {
    // the committed file has no interface MAC (asserted in `sabre_tx100.rs`)
    assert_eq!(count(&sabre(), "host"), 0);
}
