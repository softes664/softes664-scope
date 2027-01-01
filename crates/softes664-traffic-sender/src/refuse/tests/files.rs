// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The files of a request: what is no traffic file, for another speed, or no pair.

use scope_core::frame::Net;
use scope_file::traffic::{Frame, Traffic, TrafficError, write};

use super::super::*;
use crate::request::PortFile;

/// The traffic of `net`: a frame, one with a wrong FCS among two.
fn traffic(net: Net) -> Traffic {
    let frame = |t_ns, bad_fcs| Frame {
        t_ns,
        bytes: vec![0x5A; 60],
        bad_fcs,
    };
    Traffic {
        net,
        speed_mbps: 100,
        periods: 3,
        tool: "scope-traffic 0.3.0".to_owned(),
        table_sha256: [1; 32],
        scenario_sha256: Some([2; 32]),
        frames: vec![frame(0, false), frame(500_000, true)],
    }
}

/// The request at 100 Mb/s to send `files` on `tx1` and `tx2`.
fn request(files: &[Vec<u8>]) -> Request {
    let ports = ["tx1", "tx2"].into_iter().zip(files);
    let file = |(port, bytes): (&str, &Vec<u8>)| PortFile {
        port: port.to_owned(),
        bytes: bytes.clone(),
    };
    Request {
        speed_mbps: 100,
        files: ports.map(file).collect(),
    }
}

/// Why a pair is refused whose second file `change` has changed.
fn pair_with(change: impl FnOnce(&mut Traffic)) -> Option<NoPair> {
    let mut b = traffic(Net::B);
    change(&mut b);
    let files = [traffic(Net::A), b].map(|traffic| write(&traffic).unwrap());
    match read_files(request(&files)) {
        Ok(_) => None,
        Err(Refusal::NoPair(why)) => Some(why),
        Err(other) => panic!("{other:?}"),
    }
}

#[test]
fn the_files_of_a_run_are_read() {
    let (a, b) = (traffic(Net::A), traffic(Net::B));
    // In any order of the networks, and one alone.
    for both in [vec![&a, &b], vec![&b, &a], vec![&a], vec![&b]] {
        let bytes: Vec<_> = both.iter().map(|traffic| write(traffic).unwrap()).collect();
        let files = read_files(request(&bytes)).unwrap();
        assert_eq!(files.len(), both.len());
        for (((file, traffic), bytes), port) in
            files.iter().zip(&both).zip(&bytes).zip(["tx1", "tx2"])
        {
            assert_eq!((&*file.port, &file.traffic), (port, *traffic));
            assert_eq!(file.file_sha256, sha256::hex(&sha256::digest(bytes)));
        }
    }
    let networks = [&a, &b].map(|traffic| {
        let files = read_files(request(&[write(traffic).unwrap()])).unwrap();
        files[0].network()
    });
    assert_eq!(networks, [Network::A, Network::B]);
}

#[test]
fn what_is_no_traffic_file_is_refused() {
    let good = write(&traffic(Net::A)).unwrap();
    for (bytes, why) in [
        (vec![], TrafficError::Cut { at: 0 }),
        (
            good[..good.len() - 1].to_vec(),
            traffic::read(&good[..good.len() - 1]).unwrap_err(),
        ),
    ] {
        let refusal = read_files(request(&[good.clone(), bytes])).unwrap_err();
        let port = "tx2".to_owned();
        assert_eq!(refusal, Refusal::NoTrafficFile { port, why });
        assert!(refusal.to_string().contains("tx2"), "{refusal}");
    }
}

#[test]
fn a_file_for_another_speed_is_refused() {
    let mut other = traffic(Net::B);
    other.speed_mbps = 10;
    let files = [traffic(Net::A), other].map(|traffic| write(&traffic).unwrap());
    let refusal = read_files(request(&files)).unwrap_err();
    let (port, file, asked) = ("tx2".to_owned(), 10, 100);
    assert_eq!(refusal, Refusal::FileSpeed { port, file, asked });
}

/// `count` frames, one every `every` ns, and then those at `more`.
fn dense(count: u64, every: u64, more: &[u64]) -> Traffic {
    let mut dense = traffic(Net::B);
    let frame = dense.frames[0].clone();
    let times = (0..count).map(|n| n * every).chain(more.iter().copied());
    let frames = times.map(|t_ns| Frame {
        t_ns,
        ..frame.clone()
    });
    dense.frames = frames.collect();
    dense
}

/// 1900 frames are in the ring of the card at a time, and each has to be there for 62 ms.
#[test]
fn a_file_that_the_ring_cannot_hold_in_time_is_refused() {
    let read = |traffic: &Traffic| {
        let files = [
            write(&self::traffic(Net::A)).unwrap(),
            write(traffic).unwrap(),
        ];
        read_files(request(&files)).map(|files| files.len())
    };
    let too_dense = |frame, lead_us| {
        let port = "tx2".to_owned();
        Err(Refusal::TooDense {
            port,
            frame,
            lead_us,
        })
    };
    // From the first frame to the one 1900 places behind it, just 62 ms and 1 ns less.
    let every = 32_000;
    assert_eq!(read(&dense(1_900, every, &[62_000_000])), Ok(2));
    let refusal = read(&dense(1_900, every, &[61_999_999]));
    assert_eq!(refusal, too_dense(1_901, 61_999));
    let said = refusal.unwrap_err().to_string();
    for word in ["tx2", "1901", "61999", "62000"] {
        assert!(said.contains(word), "{word}: {said}");
    }
    // As many as there are in a ring may follow each other without a gap.
    assert_eq!(read(&dense(1_900, 7_000, &[])), Ok(2));
    // The frame with the least lead is named, not the first one with too little.
    let more = [50_000_000, 50_007_000, 60_000_000, 60_007_000];
    assert_eq!(read(&dense(1_900, 20_000, &more)), too_dense(1_902, 49_987));
}

#[test]
fn files_that_do_not_belong_together_are_refused() {
    assert_eq!(pair_with(|_| ()), None);
    // Each network has frames of its own.
    assert_eq!(pair_with(|b| b.frames.clear()), None);
    let tools = ["scope-traffic 0.3.0", "scope-traffic 0.3.1"].map(str::to_owned);
    let tool = tools[1].clone();
    for (found, why) in [
        (pair_with(|b| b.net = Net::A), NoPair::Network(Network::A)),
        (pair_with(|b| b.table_sha256[31] = 0), NoPair::Table),
        (
            pair_with(|b| b.scenario_sha256 = Some([3; 32])),
            NoPair::Scenario,
        ),
        (pair_with(|b| b.scenario_sha256 = None), NoPair::Scenario),
        (pair_with(|b| b.periods = 4), NoPair::Periods([3, 4])),
        (pair_with(|b| b.tool = tool), NoPair::Tool(tools)),
    ] {
        assert_eq!(found, Some(why));
    }
}
