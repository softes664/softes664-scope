// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The densest traffic to try a pair of cards with: a row of the shortest frames every 128 ms.

use std::path::PathBuf;
use std::{env, fs};

use scope_core::frame::Net;
use scope_decode::rules::rules;
use scope_decode::table::decode;
use scope_file::scenario::generate;
use scope_file::traffic::{self, Frame, Traffic, sha256};
use softes664_traffic_sender::refuse::read_files;
use softes664_traffic_sender::request::{PortFile, Request};

#[path = "../../scope-file/tests/common/table.rs"]
#[expect(dead_code, reason = "other tests have a use for the rest")]
mod table;

/// The frames of a row, how far apart they start in us, the speed, and the name of the table.
const ROWS: [(u16, u32, u32, &str); 3] = [
    (64, 7, 100, "row-64"),
    (256, 7, 100, "row-256"),
    (64, 70, 10, "row-64-at-10"),
];

/// The tables keep every rule, and the sender takes the traffic made of them as a pair.
#[test]
fn the_files_of_a_row_are_taken() {
    for (count, apart_us, speed, _) in ROWS {
        taken(count, apart_us, speed);
    }
}

fn taken(count: u16, apart_us: u32, speed: u32) {
    let bytes = table::row(count, apart_us).table(speed);
    let decoded = decode(&bytes).unwrap();
    assert_eq!(decoded.diagnostics, []);
    assert_eq!(rules(&decoded.table), []);
    let planned = generate(&decoded.table, 10, None).unwrap().planned;
    let files = [Net::A, Net::B].map(|net| {
        let of_net = planned.iter().filter(|frame| frame.net == net);
        let traffic = Traffic {
            net,
            speed_mbps: speed,
            periods: 10,
            tool: "scope-traffic test".to_owned(),
            table_sha256: sha256(&bytes),
            scenario_sha256: None,
            frames: of_net
                .map(|frame| Frame {
                    t_ns: frame.t_ns.try_into().unwrap(),
                    bytes: frame.bytes.clone(),
                    bad_fcs: false,
                })
                .collect(),
        };
        PortFile {
            port: format!("tx-{}", net.name()),
            bytes: traffic::write(&traffic).unwrap(),
        }
    });
    let request = Request {
        speed_mbps: speed,
        files: files.into(),
    };
    let taken = read_files(request).unwrap();
    let frames: Vec<_> = taken.iter().map(|file| file.traffic.frames.len()).collect();
    assert_eq!(frames, [usize::from(count) * 10; 2]);
}

/// Writes each table as `NAME.table.bin` into the folder `SCOPE_ROW_OUT`, for `scope-traffic --table`.
#[test]
#[ignore = "writes files into the folder that SCOPE_ROW_OUT names"]
fn the_tables_of_the_rows() {
    let folder = PathBuf::from(env::var_os("SCOPE_ROW_OUT").expect("SCOPE_ROW_OUT"));
    for (count, apart_us, speed, name) in ROWS {
        let file = folder.join(format!("{name}.table.bin"));
        fs::write(file, table::row(count, apart_us).table(speed)).unwrap();
    }
}
