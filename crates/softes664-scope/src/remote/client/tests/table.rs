// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The configuration table of a capture.

use super::*;
use crate::test_data::table_of;

#[test]
fn a_table_is_read_and_checked() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.bin");
    let table = |bytes: &[u8]| {
        fs::write(&path, bytes).unwrap();
        CaptureTable::read(&path)
    };
    for mbps in [10, 100] {
        let bytes = table_of(mbps);
        let read = table(&bytes).unwrap();
        assert_eq!((read.bytes(), read.speed_mbps()), (&bytes[..], mbps));
    }
    // what its schedule holds is not judged here
    let mut late = table_of(100);
    let at = late.len() - 8;
    late[at..at + 4].fill(0xFF);
    assert_eq!(table(&late).unwrap().bytes(), late);
    for (bytes, why) in [
        (table_of(0), "t.bin: the table has no link speed"),
        (
            table_of(1000),
            "This table is for 1000 Mb/s. Capture supports 10 and 100 Mb/s.",
        ),
        (b"junk".to_vec(), "t.bin: not a configuration table"),
    ] {
        let err = table(&bytes).unwrap_err();
        assert!(matches!(&err, Error::Table(m) if m.contains(why)), "{err}");
    }
    let err = CaptureTable::read(&dir.path().join("none.bin")).unwrap_err();
    assert!(
        matches!(&err, Error::Io(m) if m.contains("none.bin")),
        "{err}"
    );
}
