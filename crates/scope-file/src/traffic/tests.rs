// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;

/// The comment of [`sample`].
const COMMENT: &str = "softes664-traffic/1 network=B speed=100 periods=3 frames=2 \
    table_sha256=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef \
    scenario_sha256=none";
/// The program of [`sample`].
const PROGRAM: &str = "scope-traffic 0.1.0";
/// Where the blocks of [`sample_file`] begin: section, interface, two frames; then its end.
const BLOCKS: [usize; 5] = [0, 220, 260, 352, 460];
/// The time of the second frame of [`sample`], ns: both halves of a stamp are used.
const SECOND_NS: u64 = 0x0102_0304_0506_0708;
/// What a frame of 60 bytes takes of the wire at each speed, ns.
const WIRE_60_NS: [(u32, u64); 3] = [(10, 67_200), (100, 6_720), (1000, 672)];

fn frame(t_ns: u64, len: usize) -> Frame {
    Frame {
        t_ns,
        bytes: vec![0xAA; len],
        bad_fcs: false,
    }
}

/// Two frames on B, the second one with a wrong FCS.
fn sample() -> Traffic {
    Traffic {
        net: Net::B,
        speed_mbps: 100,
        periods: 3,
        tool: PROGRAM.into(),
        table_sha256: [0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF].repeat(4)[..]
            .try_into()
            .unwrap(),
        scenario_sha256: None,
        frames: vec![
            frame(0, 60),
            Frame {
                t_ns: SECOND_NS,
                bytes: vec![0xBB; 61],
                bad_fcs: true,
            },
        ],
    }
}

/// The file of [`sample`], byte by byte.
fn sample_file() -> Vec<u8> {
    let parts: [&[u8]; 28] = [
        // Section Header Block, 220 bytes: byte order, version 1.0, section length -1
        &[0x0A, 0x0D, 0x0D, 0x0A, 0xDC, 0, 0, 0],
        &[0x4D, 0x3C, 0x2B, 0x1A, 1, 0, 0, 0],
        &[0xFF; 8],
        // opt_comment of 157 bytes, shb_userappl of 19 bytes, opt_endofopt
        &[1, 0, 157, 0],
        COMMENT.as_bytes(),
        &[0; 3],
        &[4, 0, 19, 0],
        PROGRAM.as_bytes(),
        &[0],
        &[0; 4],
        &[0xDC, 0, 0, 0],
        // Interface Description Block, 40 bytes: Ethernet, no snap length
        &[1, 0, 0, 0, 40, 0, 0, 0],
        &[1, 0, 0, 0, 0, 0, 0, 0],
        // if_name "B", if_tsresol 9, opt_endofopt
        &[2, 0, 1, 0, b'B', 0, 0, 0],
        &[9, 0, 1, 0, 9, 0, 0, 0],
        &[0; 4],
        &[40, 0, 0, 0],
        // Enhanced Packet Block, 92 bytes: interface 0, time 0, 60 bytes of 60
        &[6, 0, 0, 0, 92, 0, 0, 0],
        &[0; 12],
        &[60, 0, 0, 0, 60, 0, 0, 0],
        &[0xAA; 60],
        &[92, 0, 0, 0],
        // Enhanced Packet Block, 108 bytes: the high half of the time first, 61 bytes and padding
        &[6, 0, 0, 0, 108, 0, 0, 0, 0, 0, 0, 0],
        &[4, 3, 2, 1, 8, 7, 6, 5, 61, 0, 0, 0, 61, 0, 0, 0],
        &[0xBB; 61],
        &[0; 3],
        // epb_flags with bit 24, opt_endofopt
        &[2, 0, 4, 0, 0, 0, 0, 1, 0, 0, 0, 0],
        &[108, 0, 0, 0],
    ];
    parts.concat()
}

/// An option with its padding.
fn option(code: u16, value: &[u8]) -> Vec<u8> {
    let len = u16::try_from(value.len()).unwrap().to_le_bytes();
    let mut option = [&code.to_le_bytes()[..], &len, value].concat();
    option.resize(option.len().next_multiple_of(4), 0);
    option
}

/// A block of the type `kind` with `parts` as its body.
fn block(kind: u32, parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    let len = u32::try_from(body.len() + 12).unwrap().to_le_bytes();
    [&kind.to_le_bytes()[..], &len, &body, &len].concat()
}

/// The fields of the section header before its options.
const SECTION: [u8; 16] = [
    0x4D, 0x3C, 0x2B, 0x1A, 1, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];

/// A section header with `comment`, made by `program`.
fn section_of(comment: &str, program: &[u8]) -> Vec<u8> {
    let (comment, program) = (option(1, comment.as_bytes()), option(4, program));
    block(0x0A0D_0D0A, &[&SECTION, &comment, &program, &[0; 4]])
}

/// A description of an interface named `name`.
fn interface_of(name: &str) -> Vec<u8> {
    let (name, unit) = (option(2, name.as_bytes()), option(9, &[9]));
    block(1, &[&[1, 0, 0, 0, 0, 0, 0, 0], &name, &unit, &[0; 4]])
}

/// The fields and the bytes of the packet block of a frame of `len` bytes at `t_ns`.
fn packet_of(t_ns: u64, len: usize) -> Vec<u8> {
    let (high, low) = ((t_ns >> 32) as u32, t_ns as u32);
    let bytes = u32::try_from(len).unwrap();
    let fields = [0, high, low, bytes, bytes].map(u32::to_le_bytes);
    let mut body = [&fields.concat()[..], &vec![0xAA; len]].concat();
    body.resize(body.len().next_multiple_of(4), 0);
    body
}

/// The file of `traffic`, whose frames are those of [`frame`], whatever rule it breaks.
fn file_of(traffic: &Traffic) -> Vec<u8> {
    let (net, frames) = (traffic.net.name(), traffic.frames.len());
    let sums = COMMENT.split_once(" table").unwrap().1;
    let comment = format!(
        "softes664-traffic/1 network={net} speed={} periods={} frames={frames} table{sums}",
        traffic.speed_mbps, traffic.periods
    );
    let mut file = section_of(&comment, traffic.tool.as_bytes());
    file.extend(interface_of(net));
    for f in &traffic.frames {
        file.extend(block(6, &[&packet_of(f.t_ns, f.bytes.len())]));
    }
    file
}

/// [`sample`] at `speed_mbps` with `frames`.
fn with(speed_mbps: u32, frames: Vec<Frame>) -> Traffic {
    Traffic {
        speed_mbps,
        frames,
        ..sample()
    }
}

/// `traffic` is written, and read back equal.
fn taken(traffic: &Traffic) {
    let file = write(traffic).unwrap();
    assert_eq!(read(&file).as_ref(), Ok(traffic));
    assert_eq!(file, file_of(traffic));
}

/// Neither is `traffic` written nor its file read.
fn refused(traffic: &Traffic, why: TrafficError) {
    assert_eq!(write(traffic), Err(why));
    assert_eq!(read(&file_of(traffic)), Err(why));
}

/// [`sample_file`] with its block `i` replaced by `blocks`.
fn replaced(i: usize, blocks: &[u8]) -> Vec<u8> {
    let file = sample_file();
    [&file[..BLOCKS[i]], blocks, &file[BLOCKS[i + 1]..]].concat()
}

/// The block `i` of [`sample_file`].
fn block_of_sample(i: usize) -> Vec<u8> {
    sample_file()[BLOCKS[i]..BLOCKS[i + 1]].to_vec()
}

/// [`sample_file`] with the bytes from `at` on replaced by `bytes`.
fn patched(at: usize, bytes: &[u8]) -> Vec<u8> {
    let mut file = sample_file();
    file[at..at + bytes.len()].copy_from_slice(bytes);
    file
}

#[test]
fn a_file_of_two_frames_has_these_bytes() {
    let file = sample_file();
    assert_eq!(file.len(), BLOCKS[4]);
    assert_eq!(write(&sample()).unwrap(), file);
    assert_eq!(read(&file), Ok(sample()));
}

#[test]
fn a_file_may_have_no_frame() {
    let none = with(100, Vec::new());
    taken(&none);
    assert_eq!(write(&none).unwrap().len(), BLOCKS[2]);
}

#[test]
fn network_a_and_a_scenario_are_read_back() {
    let traffic = Traffic {
        net: Net::A,
        periods: u64::MAX,
        scenario_sha256: Some([0xF0; 32]),
        ..sample()
    };
    let file = write(&traffic).unwrap();
    let line = format!("scenario_sha256={}", "f0".repeat(32));
    assert!(file.windows(line.len()).any(|w| w == line.as_bytes()));
    assert_eq!(read(&file), Ok(traffic));
}

#[test]
fn the_wrong_fcs_is_the_right_one_inverted_lowest_byte_first() {
    // the right one of these bytes is 0xCBF43926
    assert_eq!(wrong_fcs(b"123456789"), [0xD9, 0xC6, 0x0B, 0x34]);
}

#[test]
fn a_file_cut_at_any_length_is_refused() {
    let file = sample_file();
    for len in 0..file.len() {
        let at = *BLOCKS.iter().rfind(|&&at| at <= len).unwrap();
        // between two frames only their number tells
        let want = match BLOCKS.iter().position(|&b| b == len) {
            Some(i @ 2..) => TrafficError::Count {
                told: 2,
                found: i as u64 - 2,
            },
            _ => TrafficError::Cut { at: at as u64 },
        };
        assert_eq!(read(&file[..len]), Err(want), "{len} bytes");
    }
}

/// No byte can be changed without a refusal or another [`Traffic`]; nothing of it panics.
#[test]
fn every_changed_byte_is_refused_or_read_as_what_it_says() {
    let file = sample_file();
    // the reserved field of the interface
    let ignored = [BLOCKS[1] + 10, BLOCKS[1] + 11];
    for at in (0..file.len()).filter(|at| !ignored.contains(at)) {
        for change in (0..8).map(|bit| 1 << bit).chain([0xFF]) {
            let mut changed = file.clone();
            changed[at] ^= change;
            if let Ok(traffic) = read(&changed) {
                assert_eq!(write(&traffic).as_ref(), Ok(&changed), "byte {at}");
            }
        }
    }
    for at in ignored {
        assert_eq!(read(&patched(at, &[1])), Ok(sample()));
    }
}

#[test]
fn blocks_too_many_missing_or_in_another_order_are_refused() {
    let [section, interface, first, second] = [0, 1, 2, 3].map(block_of_sample);
    let kind = |at: usize, found, want| TrafficError::Kind {
        at: at as u64,
        found,
        want,
    };
    let count = |found| TrafficError::Count { told: 2, found };
    let statistics = block(5, &[&[0; 12]]);
    let cases: [(&[&[u8]], TrafficError); 11] = [
        (&[], TrafficError::Cut { at: 0 }),
        (&[&interface, &first, &second], kind(0, 1, SHB)),
        (&[&section], TrafficError::Cut { at: 220 }),
        (&[&section, &first, &second], kind(220, 6, 1)),
        (&[&section, &first, &interface, &second], kind(220, 6, 1)),
        (&[&section, &interface, &first], count(1)),
        (&[&section, &interface, &first, &second, &second], count(3)),
        (&[&section, &interface, &interface, &first], kind(260, 1, 6)),
        (&[&section, &interface, &first, &section], kind(352, SHB, 6)),
        (
            &[&section, &interface, &statistics, &first],
            kind(260, 5, 6),
        ),
        (
            &[&section, &interface, &first, &second, &statistics],
            kind(460, 5, 6),
        ),
    ];
    for (i, (blocks, why)) in cases.into_iter().enumerate() {
        assert_eq!(read(&blocks.concat()), Err(why), "case {i}");
    }
}

#[test]
fn a_block_with_wrong_lengths_is_refused() {
    let at = BLOCKS[2];
    let length = |len: u32| (patched(at + 4, &len.to_le_bytes()), len);
    for (file, len) in [length(0), length(8), length(91), length(93)] {
        let why = TrafficError::BlockLength { at: at as u64, len };
        assert_eq!(read(&file), Err(why));
    }
    for len in [204, u32::MAX - 3] {
        assert_eq!(read(&length(len).0), Err(TrafficError::Cut { at: 260 }));
    }
    let why = TrafficError::BlockLengths {
        at: 260,
        first: 92,
        last: 96,
    };
    assert_eq!(read(&patched(BLOCKS[3] - 4, &[96])), Err(why));
    // too short for the fields, for the frame and for its padding
    let packet = packet_of(0, 61);
    for len in [0, 16, 20, 80, 81] {
        let file = replaced(2, &block(6, &[&packet[..len]]));
        let why = match len % 4 {
            0 => TrafficError::Short { at: 260 },
            _ => TrafficError::BlockLength {
                at: 260,
                len: 12 + 81,
            },
        };
        assert_eq!(read(&file), Err(why), "a body of {len} bytes");
    }
    let short = |i, kind| (replaced(i, &block(kind, &[&[]])), i);
    for (file, i) in [short(0, SHB), short(1, IDB)] {
        let at = BLOCKS[i] as u64;
        assert_eq!(read(&file), Err(TrafficError::Short { at }));
    }
}

#[test]
fn padding_that_is_not_zero_is_refused() {
    // behind the comment, the program, the name, the unit and the second frame
    for (at, i) in [(187, 0), (211, 0), (241, 1), (249, 1), (443, 3)] {
        let at_block = BLOCKS[i] as u64;
        assert_eq!(sample_file()[at], 0);
        let why = TrafficError::Padding { at: at_block };
        assert_eq!(read(&patched(at, &[1])), Err(why), "byte {at}");
    }
}

#[test]
fn another_section_header_is_refused() {
    let cases: [(usize, &[u8], TrafficError); 4] = [
        (8, &[0, 0, 0, 0], TrafficError::ByteOrder(0)),
        (12, &[2, 0], TrafficError::Version(2, 0)),
        (14, &[2, 0], TrafficError::Version(1, 2)),
        (16, &[0; 8], TrafficError::SectionLength(0)),
    ];
    for (at, bytes, why) in cases {
        assert_eq!(read(&patched(at, bytes)), Err(why));
    }
    let [comment, program] = [option(1, COMMENT.as_bytes()), option(4, PROGRAM.as_bytes())];
    let (hardware, end) = (option(2, b"a card"), vec![0; 4]);
    let options: [&[&[u8]]; 8] = [
        &[&end],
        &[&comment, &end],
        &[&program, &end],
        &[&program, &comment, &end],
        &[&comment, &comment, &program, &end],
        &[&comment, &hardware, &program, &end],
        &[&comment, &program, &end, &end],
        // an end with a value
        &[&comment, &program, &[0, 0, 4, 0, 0, 0, 0, 0], &end],
    ];
    for (i, options) in options.into_iter().enumerate() {
        let file = replaced(0, &block(SHB, &[&SECTION, &options.concat()]));
        let why = TrafficError::Options { at: 0 };
        assert_eq!(read(&file), Err(why), "case {i}");
    }
    // no opt_endofopt
    let file = replaced(0, &block(SHB, &[&SECTION, &comment, &program]));
    assert_eq!(read(&file), Err(TrafficError::Short { at: 0 }));
}

#[test]
fn another_program_is_refused() {
    for tool in [
        "",
        "scope-traffic",
        "scope-traffic ",
        "scope-traffic 0.1.0 ",
        "scope-traffic 0.1.0\n",
        "scope-traffic 0.1\u{e9}",
        "Scope-traffic 0.1.0",
        "softes664-scope 0.1.0",
    ] {
        let tool = tool.into();
        refused(&Traffic { tool, ..sample() }, TrafficError::Tool);
    }
    let file = replaced(0, &section_of(COMMENT, b"scope-traffic \xFF"));
    assert_eq!(read(&file), Err(TrafficError::Tool));
    // as much as an option holds, and one byte more
    let program = |digits| Traffic {
        tool: format!("scope-traffic {}", "1".repeat(digits)),
        ..sample()
    };
    let longest = program(65_535 - 14);
    assert_eq!(read(&write(&longest).unwrap()), Ok(longest));
    assert_eq!(write(&program(65_536 - 14)), Err(TrafficError::Tool));
}

/// [`sample_file`] with `comment`.
fn commented(comment: &str) -> Vec<u8> {
    replaced(0, &section_of(comment, PROGRAM.as_bytes()))
}

#[test]
fn a_field_missing_doubled_or_in_another_place_is_refused() {
    let words: Vec<&str> = COMMENT.split(' ').collect();
    assert_eq!(read(&commented(&words.join(" "))), Ok(sample()));
    let name = |i: usize| words[i].split_once('=').unwrap().0;
    let refused = |words: &[&str], why: &str| {
        let line = words.join(" ");
        match read(&commented(&line)) {
            Err(TrafficError::Field(name)) => assert_eq!(name, why, "{line}"),
            Err(TrafficError::AfterFields) => assert_eq!(why, "", "{line}"),
            other => panic!("{line}: {other:?}"),
        }
    };
    for i in 1..words.len() {
        let mut missing = words.clone();
        missing.remove(i);
        refused(&missing, name(i));
        let mut doubled = words.clone();
        doubled.insert(i, words[i]);
        // the second one stands in the place of the next field
        refused(&doubled, if i + 1 < words.len() { name(i + 1) } else { "" });
        if i + 1 < words.len() {
            let mut swapped = words.clone();
            swapped.swap(i, i + 1);
            refused(&swapped, name(i));
        }
    }
    for line in [
        String::new(),
        COMMENT.replacen("/1", "/2", 1),
        format!(" {COMMENT}"),
        words[1..].join(" "),
    ] {
        assert_eq!(read(&commented(&line)), Err(TrafficError::Marker), "{line}");
    }
    for end in [" ", " more=1"] {
        let line = format!("{COMMENT}{end}");
        assert_eq!(read(&commented(&line)), Err(TrafficError::AfterFields));
    }
    let mut section = block_of_sample(0);
    section[28] = 0xFF;
    assert_eq!(read(&replaced(0, &section)), Err(TrafficError::Marker));
}

#[test]
fn a_malformed_value_is_refused() {
    let sum = &COMMENT[COMMENT.find("0123").unwrap()..][..64];
    let numbers = ["", "x", "+1", "-1", "0x1", "1.0", "18446744073709551616"];
    let upper = sum.to_uppercase();
    let sums = ["", &sum[1..], &sum[2..], &format!("{sum}0"), &upper, "none"];
    let cases: [(&'static str, &str, Vec<&str>); 6] = [
        ("network", "B", vec!["", "b", "C", "AB"]),
        (
            "speed",
            "100",
            [&numbers[..], &["0100", "4294967296"]].concat(),
        ),
        ("periods", "3", [&numbers[..], &["03", "00"]].concat()),
        ("frames", "2", [&numbers[..], &["02"]].concat()),
        ("table_sha256", sum, sums.to_vec()),
        ("scenario_sha256", "none", [&sums[..5], &["None"]].concat()),
    ];
    for (name, right, wrong) in cases {
        for value in wrong {
            let (from, to) = (format!(" {name}={right}"), format!(" {name}={value}"));
            assert!(COMMENT.contains(&from), "{from}");
            let line = COMMENT.replacen(&from, &to, 1);
            let why = TrafficError::Field(name);
            assert_eq!(read(&commented(&line)), Err(why), "{line}");
        }
    }
}

#[test]
fn another_number_of_frames_is_refused() {
    for told in [0, 1, 3, u64::MAX] {
        let line = COMMENT.replacen("frames=2", &format!("frames={told}"), 1);
        let why = TrafficError::Count { told, found: 2 };
        assert_eq!(read(&commented(&line)), Err(why));
    }
}

#[test]
fn a_speed_or_no_period_that_no_file_has_is_refused() {
    for speed in [0, 1, 99, 2500, u32::MAX] {
        refused(&with(speed, vec![frame(0, 60)]), TrafficError::Speed(speed));
    }
    let traffic = Traffic {
        periods: 0,
        ..with(100, Vec::new())
    };
    refused(&traffic, TrafficError::Periods);
}

#[test]
fn another_interface_is_refused() {
    let at = BLOCKS[1] as u64;
    for (byte, value, why) in [
        (228, 101, TrafficError::LinkType { at, found: 101 }),
        (232, 1, TrafficError::SnapLength { at, found: 1 }),
        (240, b'A', TrafficError::InterfaceName { at }),
        (248, 6, TrafficError::Resolution { at }),
    ] {
        assert_eq!(read(&patched(byte, &[value])), Err(why));
    }
    let interface = interface_of("A");
    assert_eq!(
        read(&replaced(1, &interface)),
        Err(TrafficError::InterfaceName { at })
    );
    let (name, unit, mac) = (option(2, b"B"), option(9, &[9]), option(6, &[2; 6]));
    let options: [&[&[u8]]; 5] = [
        &[],
        &[&name],
        &[&unit],
        &[&unit, &name],
        &[&name, &mac, &unit],
    ];
    for (i, options) in options.into_iter().enumerate() {
        let body = [&[1, 0, 0, 0, 0, 0, 0, 0], &options.concat()[..], &[0; 4]].concat();
        let file = replaced(1, &block(IDB, &[&body]));
        assert_eq!(read(&file), Err(TrafficError::Options { at }), "case {i}");
    }
}

#[test]
fn another_packet_block_is_refused() {
    let at = BLOCKS[2] as u64;
    let file = patched(268, &[1]);
    assert_eq!(read(&file), Err(TrafficError::Interface { at, found: 1 }));
    let why = TrafficError::OriginalLength {
        at,
        captured: 60,
        original: 64,
    };
    assert_eq!(read(&patched(284, &[64])), Err(why));

    let packet = packet_of(0, 60);
    let right = option(2, &0x0100_0000_u32.to_le_bytes());
    let end = [0; 4];
    let options = |options: &[&[u8]]| {
        let body = [&packet, &options.concat()[..]].concat();
        read(&replaced(2, &block(EPB, &[&body])))
    };
    let mut bad = sample();
    bad.frames[0].bad_fcs = true;
    assert_eq!(options(&[&right, &end]), Ok(bad));
    // inbound; a wrong FCS and outbound; bit 25; bits 24 and 25; bit 7, the highest of the lowest byte; none
    for flags in [1, 0x0100_0002, 0x0200_0000, 0x0300_0000, 1 << 7, 0_u32] {
        let flags = option(2, &flags.to_le_bytes());
        assert_eq!(options(&[&flags, &end]), Err(TrafficError::Flags { at }));
    }
    let short = option(2, &[0, 1]);
    assert_eq!(options(&[&short, &end]), Err(TrafficError::Flags { at }));
    let comment = option(1, b"seen");
    let others: [&[&[u8]]; 5] = [
        &[&end],
        &[&comment, &end],
        &[&right, &right, &end],
        &[&comment, &right, &end],
        &[&right, &end, &end],
    ];
    for (i, case) in others.into_iter().enumerate() {
        assert_eq!(options(case), Err(TrafficError::Options { at }), "case {i}");
    }
    assert_eq!(options(&[&right]), Err(TrafficError::Short { at }));
}

#[test]
fn a_frame_has_60_to_1514_bytes() {
    for len in [60, 61, 62, 63, 1514] {
        taken(&with(100, vec![frame(0, len)]));
    }
    for len in [0, 59, 1515, 65_536 + 60] {
        let why = TrafficError::Length { frame: 1, len };
        refused(&with(100, vec![frame(0, 60), frame(200_000, len)]), why);
    }
}

#[test]
fn a_frame_is_not_later_than_the_latest_time() {
    assert_eq!(LATEST_NS, 4_611_686_018_427_387_904);
    taken(&with(100, vec![frame(0, 60), frame(LATEST_NS, 60)]));
    for t_ns in [LATEST_NS + 1, u64::MAX] {
        let why = TrafficError::Time { frame: 1, t_ns };
        refused(&with(100, vec![frame(0, 60), frame(t_ns, 60)]), why);
    }
}

#[test]
fn times_rise() {
    for t_ns in [500_000, 499_999, 0] {
        let frames = vec![frame(0, 60), frame(500_000, 60), frame(t_ns, 60)];
        let why = TrafficError::NotRising { frame: 2, t_ns };
        refused(&with(100, frames), why);
    }
}

#[test]
fn a_frame_starts_when_the_one_before_it_has_ended() {
    for (speed, wire) in WIRE_60_NS {
        let start = 1_000;
        let free_ns = start + wire;
        let pair = |t_ns| with(speed, vec![frame(start, 60), frame(t_ns, 1514)]);
        taken(&pair(free_ns));
        let t_ns = free_ns - 1;
        let why = TrafficError::Overlap {
            frame: 1,
            t_ns,
            free_ns,
        };
        refused(&pair(t_ns), why);
    }
    // the longest frame, 1538 bytes with preamble, FCS and gap
    let pair = |t_ns| with(1000, vec![frame(0, 1514), frame(t_ns, 60)]);
    taken(&pair(12_304));
    let why = TrafficError::Overlap {
        frame: 1,
        t_ns: 12_303,
        free_ns: 12_304,
    };
    refused(&pair(12_303), why);
}

#[test]
fn every_refusal_is_one_line() {
    let at = 260;
    let (frame, t_ns) = (7, 1_000);
    for error in [
        TrafficError::Cut { at },
        TrafficError::Kind {
            at,
            found: 5,
            want: 6,
        },
        TrafficError::BlockLength { at, len: 3 },
        TrafficError::BlockLengths {
            at,
            first: 12,
            last: 16,
        },
        TrafficError::Short { at },
        TrafficError::Padding { at },
        TrafficError::Options { at },
        TrafficError::ByteOrder(1),
        TrafficError::Version(1, 2),
        TrafficError::SectionLength(40),
        TrafficError::Marker,
        TrafficError::Field("speed"),
        TrafficError::AfterFields,
        TrafficError::Tool,
        TrafficError::Speed(99),
        TrafficError::Periods,
        TrafficError::Count { told: 2, found: 1 },
        TrafficError::LinkType { at, found: 101 },
        TrafficError::SnapLength { at, found: 1 },
        TrafficError::InterfaceName { at },
        TrafficError::Resolution { at },
        TrafficError::Interface { at, found: 1 },
        TrafficError::OriginalLength {
            at,
            captured: 60,
            original: 64,
        },
        TrafficError::Flags { at },
        TrafficError::Length { frame, len: 59 },
        TrafficError::Time { frame, t_ns },
        TrafficError::NotRising { frame, t_ns },
        TrafficError::Overlap {
            frame,
            t_ns,
            free_ns: 1_001,
        },
    ] {
        let line = error.to_string();
        assert!(!line.is_empty() && !line.contains('\n'), "{line}");
        // the place it is about stands in it
        let told = format!("{error:?}");
        let place = [("at: 260", "byte 260"), ("frame: 7", "frame 7")];
        for (field, word) in place {
            assert_eq!(told.contains(field), line.contains(word), "{line}");
        }
    }
}
