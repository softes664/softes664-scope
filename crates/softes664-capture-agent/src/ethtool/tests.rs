// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The requests to a card and its answers, their bytes laid out by hand from `linux/ethtool.h` and
//! `linux/net_tstamp.h`, the values those of the igb driver (Linux 7.0).

use super::*;
use crate::driver::KnownDriver;
use crate::sim::Igb;

/// The size and the filter are those of the C header as libc has them; it has none of ethtool.
#[cfg(target_os = "linux")]
const _: () = {
    use std::mem::offset_of;

    assert!(size_of::<libc::hwtstamp_config>() == STAMP_FILTER_BYTES);
    assert!(offset_of!(libc::hwtstamp_config, tx_type) == STAMP_TX_TYPE_AT);
    assert!(offset_of!(libc::hwtstamp_config, rx_filter) == STAMP_RX_FILTER_AT);
    assert!(libc::HWTSTAMP_FILTER_ALL == STAMP_FILTER_ALL.cast_unsigned());
};

/// The bytes of `words`, 32 bits each in the byte order of the host.
fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_ne_bytes()).collect()
}

/// `text` in a field of `room` bytes, zeros behind it.
fn field(text: &str, room: usize) -> Vec<u8> {
    let mut field = text.as_bytes().to_vec();
    assert!(field.len() < room, "{text}");
    field.resize(room, 0);
    field
}

/// The words a request begins with.
fn words_of(request: &Request, count: usize) -> Vec<u32> {
    request
        .bytes()
        .as_chunks()
        .0
        .iter()
        .take(count)
        .map(|word| u32::from_ne_bytes(*word))
        .collect()
}

/// An answer to a request for names: `struct ethtool_gstrings`, 32 bytes a name.
fn names_answer(set: u32, names: &[&str]) -> Vec<u8> {
    let count = u32::try_from(names.len()).unwrap();
    let mut answer = bytes(&[0x1b, set, count]);
    for name in names {
        answer.extend(field(name, 32));
    }
    answer
}

fn owned(names: &[&str]) -> Vec<String> {
    names.iter().map(|&name| name.to_owned()).collect()
}

/// The first statistics of igb in its order (`igb_gstrings_stats`), then two of
/// `igb_gstrings_net_stats` and one of a queue.
const IGB_STATISTICS: [&str; 24] = [
    "rx_packets",
    "tx_packets",
    "rx_bytes",
    "tx_bytes",
    "rx_broadcast",
    "tx_broadcast",
    "rx_multicast",
    "tx_multicast",
    "multicast",
    "collisions",
    "rx_crc_errors",
    "rx_no_buffer_count",
    "rx_missed_errors",
    "tx_aborted_errors",
    "tx_carrier_errors",
    "tx_window_errors",
    "tx_abort_late_coll",
    "tx_deferred_ok",
    "tx_single_coll_ok",
    "tx_multi_coll_ok",
    "tx_timeout_count",
    "rx_errors",
    "tx_errors",
    "rx_queue_0_drops",
];

/// Some features in the kernel's order (`netdev_features_strings`), padded with others so that
/// `rx-fcs` and `rx-all` lie in the second block of 32.
fn feature_names() -> Vec<String> {
    let mut names: Vec<String> = (0..64).map(|i| format!("other-{i}")).collect();
    for (place, name) in [
        (8, "rx-vlan-hw-parse"),
        (14, "rx-gro"),
        (16, "rx-lro"),
        (43, "rx-fcs"),
        (44, "rx-all"),
    ] {
        name.clone_into(&mut names[place]);
    }
    names
}

/// An answer to a request for the features: `struct ethtool_gfeatures` with two blocks of
/// `available`, `requested`, `active` and `never_changed`; the features at `active` are on.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "small numbers written in the test"
)]
fn features_answer(active: &[u32]) -> Vec<u8> {
    let mut blocks = [0_u32; 8];
    for place in active {
        blocks[usize::try_from(place / 32).unwrap() * 4 + 2] |= 1 << (place % 32);
    }
    let mut answer = bytes(&[0x3a, 2]);
    answer.extend(bytes(&blocks));
    answer
}

/// Verifies: TOR-CAPAG-014 (holds), TOR-CAPAG-011 (holds)
#[test]
fn the_driver_names_itself_its_version_and_the_firmware() {
    let request = driver_request();
    assert_eq!(request.call(), Call::Ethtool);
    // sizeof(struct ethtool_drvinfo): 4 + 5 * 32 + 12 + 5 * 4.
    assert_eq!(request.bytes().len(), 196);
    assert_eq!(words_of(&request, 2), [0x3, 0]);

    let mut answer = bytes(&[0x3]);
    answer.extend(field("igb", 32));
    answer.extend(field("7.0.0-5-generic", 32));
    answer.extend(field("1.63, 0x800009fa", 32));
    answer.extend(field("0000:01:00.0", 32));
    answer.resize(196, 0);
    let expected = Driver {
        name: "igb".to_owned(),
        version: "7.0.0-5-generic".to_owned(),
        firmware: "1.63, 0x800009fa".to_owned(),
    };
    assert_eq!(driver(&answer), Ok(expected));
    driver(&answer[..99]).unwrap_err();
}

/// Verifies: TOR-CAPAG-014 (holds)
#[test]
fn a_field_of_the_driver_without_an_ending_zero_is_taken_whole() {
    let mut answer = bytes(&[0x3]);
    answer.extend([b'd'; 32]);
    answer.resize(196, 0);
    let driver = driver(&answer).unwrap();
    assert_eq!(driver.name, "d".repeat(32));
    assert_eq!(
        (driver.version.as_str(), driver.firmware.as_str()),
        ("", "")
    );
}

/// Verifies: TOR-CAPAG-017 (holds), TOR-CAPAG-020 (holds)
#[test]
fn the_number_of_names_is_asked_with_the_bit_of_their_set() {
    // struct ethtool_sset_info: cmd, reserved, the 64 bits of the mask, one count.
    for (set, bit) in [(NameSet::Statistics, 1 << 1), (NameSet::Features, 1 << 4)] {
        let request = name_count_request(set);
        assert_eq!(request.bytes().len(), 20, "{set:?}");
        let mask = u64::from_ne_bytes(request.bytes()[8..16].try_into().unwrap());
        assert_eq!(
            (words_of(&request, 2), mask),
            (vec![0x37, 0], bit),
            "{set:?}"
        );
    }
    let answer = |mask: u64, count: u32| {
        let mut answer = bytes(&[0x37, 0]);
        answer.extend(mask.to_ne_bytes());
        answer.extend(count.to_ne_bytes());
        answer
    };
    assert_eq!(name_count(&answer(2, 58)), Ok(58));
    assert_eq!(name_count(&answer(2, 4096)), Ok(4096));
    // The driver has no such set, a set of nothing, one beyond every driver.
    for (mask, count) in [(0, 58), (2, 0), (2, 4097)] {
        name_count(&answer(mask, count)).unwrap_err();
    }
}

/// Verifies: TOR-CAPAG-017 (holds), TOR-CAPAG-020 (holds)
#[test]
fn names_are_asked_with_their_number_and_have_32_bytes_each() {
    let request = names_request(NameSet::Features, 2);
    assert_eq!(words_of(&request, 3), [0x1b, 4, 2]);
    assert!(request.bytes().len() >= 12 + 2 * 32);
    let answer = names_answer(1, &["rx_packets", "tx_packets"]);
    assert_eq!(names(&answer, 2), Ok(owned(&["rx_packets", "tx_packets"])));
}

/// Verifies: TOR-CAPAG-021 (fails)
#[test]
fn names_of_another_number_or_cut_short_are_an_error() {
    // The kernel answers 0 names when the number has changed.
    names(&bytes(&[0x1b, 1, 0]), 2).unwrap_err();
    let answer = names_answer(1, &["rx_packets", "tx_packets"]);
    names(&answer, 1).unwrap_err();
    names(&answer[..12 + 63], 2).unwrap_err();
    names(&answer[..11], 2).unwrap_err();
}

/// A kernel that gives all names there are, one more than their number was before.
///
/// Verifies: TOR-CAPAG-017 (fails), TOR-CAPAG-020 (fails), TOR-CAPAG-021 (fails)
#[test]
fn one_name_more_than_asked_for_has_room_and_is_an_error() {
    for set in [NameSet::Statistics, NameSet::Features] {
        let mut card = Igb::new(0);
        card.gives_all = true;
        let there = u32::try_from(card.names(set.number()).len()).unwrap();
        let mut request = names_request(set, there - 1);
        card.answer(&mut request, false, 0, 0).unwrap();
        assert!(!card.overrun, "{set:?}");
        let error = names(request.bytes(), there - 1).unwrap_err();
        let given = format!("{there} names instead of {}", there - 1);
        assert!(error.to_string().contains(&given), "{error}");
    }
}

/// Verifies: TOR-CAPAG-020 (holds), TOR-CAPAG-032 (holds)
#[test]
fn the_counters_are_found_by_their_names() {
    let statistics =
        Statistics::of(&owned(&IGB_STATISTICS), &KnownDriver::Igb.counter_names()).unwrap();
    let request = statistics.request();
    assert_eq!(words_of(&request, 2), [0x1d, 24]);
    assert!(request.bytes().len() >= 8 + 24 * 8);

    let mut answer = bytes(&[0x1d, 24]);
    for place in 0..24_u64 {
        answer.extend((place + (place << 32)).to_ne_bytes());
    }
    let expected = Counters {
        missed: 12 + (12 << 32),
        errors: 21 + (21 << 32),
        tx_timeouts: 20 + (20 << 32),
    };
    assert_eq!(statistics.read(&answer), Ok(expected));
}

/// Verifies: TOR-CAPAG-021 (fails)
#[test]
fn a_changed_number_of_statistics_is_an_error() {
    let statistics =
        Statistics::of(&owned(&IGB_STATISTICS), &KnownDriver::Igb.counter_names()).unwrap();
    // Linux 7.0 gives none then; a kernel that gives all it has names their number.
    let mut answer = bytes(&[0x1d, 0]);
    answer.resize(8 + 24 * 8, 0);
    statistics.read(&answer).unwrap_err();
    answer[4..8].copy_from_slice(&25_u32.to_ne_bytes());
    statistics.read(&answer).unwrap_err();
    // An answer that ends before the last counter.
    answer[4..8].copy_from_slice(&24_u32.to_ne_bytes());
    statistics.read(&answer[..8 + 21 * 8]).unwrap_err();
}

/// Verifies: TOR-CAPAG-020 (fails), TOR-CAPAG-032 (fails)
#[test]
fn a_counter_that_is_missing_or_there_twice_is_an_error() {
    for name in ["rx_missed_errors", "rx_errors", "tx_timeout_count"] {
        let mut names = owned(&IGB_STATISTICS);
        names.push(name.to_owned());
        let error = Statistics::of(&names, &KnownDriver::Igb.counter_names()).unwrap_err();
        assert!(error.to_string().contains(name), "{error}");
        names.retain(|other| other != name);
        let error = Statistics::of(&names, &KnownDriver::Igb.counter_names()).unwrap_err();
        assert!(error.to_string().contains(name), "{error}");
    }
}

/// Verifies: TOR-CAPAG-017 (holds)
#[test]
fn a_feature_is_on_by_its_bit_among_the_active_ones() {
    let features = Features::of(feature_names());
    let request = features.request();
    assert_eq!(words_of(&request, 2), [0x3a, 2]);
    assert_eq!(request.bytes().len(), 8 + 2 * 16);

    for (name, place) in [
        ("rx-vlan-hw-parse", 8),
        ("rx-gro", 14),
        ("rx-lro", 16),
        ("rx-fcs", 43),
        ("rx-all", 44),
    ] {
        let others: Vec<u32> = (0..64).filter(|&other| other != place).collect();
        assert_eq!(
            features.is_off(&features_answer(&others), name),
            Ok(true),
            "{name}"
        );
        assert_eq!(
            features.is_off(&features_answer(&[place]), name),
            Ok(false),
            "{name}"
        );
    }
}

/// Verifies: TOR-CAPAG-017 (holds)
#[test]
fn a_feature_is_switched_off_alone() {
    let features = Features::of(feature_names());
    // struct ethtool_sfeatures: cmd, size, then `valid` and `requested` of each block.
    let request = features.off_request("rx-gro").unwrap();
    assert_eq!(request.bytes(), bytes(&[0x3b, 2, 1 << 14, 0, 0, 0]));
    let request = features.off_request("rx-all").unwrap();
    assert_eq!(request.bytes(), bytes(&[0x3b, 2, 0, 0, 1 << 12, 0]));
}

/// Verifies: TOR-CAPAG-017 (fails)
#[test]
fn a_feature_without_a_name_or_an_answer_of_another_form_is_an_error() {
    let features = Features::of(feature_names());
    let error = features
        .is_off(&features_answer(&[]), "rx-gone")
        .unwrap_err();
    assert!(error.to_string().contains("rx-gone"), "{error}");
    features.off_request("rx-gone").unwrap_err();
    // The kernel names the number of blocks it needs.
    let mut answer = features_answer(&[]);
    answer[4..8].copy_from_slice(&3_u32.to_ne_bytes());
    features.is_off(&answer, "rx-gro").unwrap_err();
    features
        .is_off(&features_answer(&[])[..24], "rx-all")
        .unwrap_err();
}

/// Verifies: TOR-CAPAG-017 (holds)
#[test]
fn igb_with_one_combined_channel_has_one_receive_queue() {
    // struct ethtool_channels: cmd, the four largest numbers, then rx, tx, other, combined.
    assert_eq!(
        channels_request().bytes(),
        bytes(&[0x3c, 0, 0, 0, 0, 0, 0, 0, 0])
    );
    let one = Channels::read(&bytes(&[0x3c, 0, 0, 1, 8, 0, 0, 1, 1])).unwrap();
    assert!(one.is_one_queue());
    // A driver with separate queues.
    let one = Channels::read(&bytes(&[0x3c, 8, 8, 0, 0, 1, 4, 0, 0])).unwrap();
    assert!(one.is_one_queue());
}

/// Verifies: TOR-CAPAG-017 (holds)
#[test]
fn more_queues_are_changed_to_one_as_igb_takes_it() {
    let several = Channels::read(&bytes(&[0x3c, 0, 0, 1, 8, 0, 0, 1, 8])).unwrap();
    assert!(!several.is_one_queue());
    // igb refuses rx or tx above 0 and any other than its 1 (`igb_set_channels`).
    let words = words_of(&several.change_request(KnownDriver::Igb.one_queue()), 9);
    assert_eq!((words[0], &words[5..]), (0x3d, &[0, 0, 1, 1][..]));
    // Without MSI-X igb reports 0 others, and that is what it is given back.
    let several = Channels::read(&bytes(&[0x3c, 0, 0, 0, 8, 0, 0, 0, 2])).unwrap();
    assert_eq!(
        words_of(&several.change_request(KnownDriver::Igb.one_queue()), 9)[5..],
        [0, 0, 0, 1]
    );
    let mixed = Channels::read(&bytes(&[0x3c, 8, 8, 0, 8, 1, 1, 0, 1])).unwrap();
    assert!(!mixed.is_one_queue());
    Channels::read(&bytes(&[0x3c, 0, 0, 1, 8, 0, 0, 1])).unwrap_err();
}

/// The dump of a card with the version word `version` and `count` words, each its own place, as far
/// as the recorder reads them.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "small numbers written in the test"
)]
fn registers_answer(version: u32, count: u32) -> Vec<u8> {
    let mut answer = bytes(&[0x4, version, count * 4]);
    answer.extend((0..count).flat_map(|place| (0x0100_0000 + place).to_ne_bytes()));
    answer
}

/// Verifies: TOR-CAPAG-020 (holds)
#[test]
fn rfc_and_rjc_are_words_90_and_92_of_the_dump_of_igb() {
    let request = registers_request(KnownDriver::Igb.register_dump());
    // struct ethtool_regs: cmd, version, the bytes of data; the data ends after word 92.
    assert_eq!(words_of(&request, 3), [0x4, 0, 93 * 4]);
    assert_eq!(request.bytes().len(), 12 + 93 * 4);
    // `1 << 24 | revision << 16 | device`: an I350 and an I340.
    for version in [0x0101_1521, 0x0101_150E] {
        let expected = Registers {
            rfc: 0x0100_0000 + 90,
            rjc: 0x0100_0000 + 92,
        };
        assert_eq!(
            registers(
                &registers_answer(version, 93),
                KnownDriver::Igb.register_dump()
            ),
            Ok(expected)
        );
    }
}

/// Verifies: TOR-CAPAG-020 (fails), TOR-CAPAG-021 (fails)
#[test]
fn a_dump_of_another_form_is_an_error() {
    for version in [0, 0x0001_1521, 0x0201_1521, 0x8101_1521] {
        registers(
            &registers_answer(version, 93),
            KnownDriver::Igb.register_dump(),
        )
        .unwrap_err();
    }
    registers(
        &registers_answer(0x0101_1521, 92),
        KnownDriver::Igb.register_dump(),
    )
    .unwrap_err();
    // The room is that of the request, whatever the driver has written of it.
    let mut answer = registers_answer(0x0101_1521, 93);
    answer[8..12].copy_from_slice(&(92_u32 * 4).to_ne_bytes());
    registers(&answer, KnownDriver::Igb.register_dump()).unwrap_err();
    // The driver names more bytes than came.
    let answer = registers_answer(0x0101_1521, 93);
    registers(&answer[..12 + 92 * 4], KnownDriver::Igb.register_dump()).unwrap_err();
}

/// An answer to a request for the link settings: `struct ethtool_link_settings`, the number of mask
/// words at byte 15.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "small numbers written in the test"
)]
fn link_settings_answer(speed: u32, mask_words: i8) -> Vec<u8> {
    let mut answer = bytes(&[0x4c, speed]);
    answer.resize(48 + 3 * 4 * usize::from(mask_words.unsigned_abs()), 0);
    answer[15] = mask_words.to_ne_bytes()[0];
    answer
}

/// Verifies: TOR-CAPAG-034 (holds)
#[test]
fn the_link_settings_come_after_the_number_of_mask_words() {
    let first = link_settings_request(MaskWords::NONE);
    assert_eq!((first.bytes().len(), first.bytes()[15]), (48, 0));
    assert_eq!(words_of(&first, 2), [0x4c, 0]);
    let answer = link_settings(&link_settings_answer(0, -4), MaskWords::NONE).unwrap();
    let LinkSettings::MaskWords(words) = answer else {
        panic!("{answer:?}");
    };
    let second = link_settings_request(words);
    assert_eq!((second.bytes().len(), second.bytes()[15]), (48 + 3 * 16, 4));
    for speed in [10, 100, 1000] {
        assert_eq!(
            link_settings(&link_settings_answer(speed, 4), words),
            Ok(LinkSettings::Speed(Some(speed)))
        );
    }
}

/// Verifies: TOR-CAPAG-034 (fails)
#[test]
fn a_speed_of_nothing_or_of_all_bits_is_unknown() {
    let answer = link_settings(&link_settings_answer(0, -4), MaskWords::NONE).unwrap();
    let LinkSettings::MaskWords(words) = answer else {
        panic!("{answer:?}");
    };
    for speed in [0, 0xFFFF, 0xFFFF_FFFF] {
        assert_eq!(
            link_settings(&link_settings_answer(speed, 4), words),
            Ok(LinkSettings::Speed(None)),
            "{speed:#x}"
        );
    }
}

/// Verifies: TOR-CAPAG-034 (fails)
#[test]
fn link_settings_of_another_form_are_an_error() {
    // No number at all, one that no positive number answers, the speed for a number not asked.
    for mask_words in [0, i8::MIN, 4] {
        link_settings(&link_settings_answer(1000, mask_words), MaskWords::NONE).unwrap_err();
    }
    link_settings(&link_settings_answer(1000, -4)[..15], MaskWords::NONE).unwrap_err();
    // Another number than the one asked for.
    link_settings(&link_settings_answer(1000, 3), MaskWords(4)).unwrap_err();
}

/// An answer to a request for the time stamping: `struct ethtool_ts_info`, igb's flags.
fn stamping_answer(clock: i32) -> Vec<u8> {
    let mut answer = bytes(&[0x41, 0x5F]);
    answer.extend(clock.to_ne_bytes());
    answer.extend(bytes(&[0b11, 0, 0, 0, 0b11, 0, 0, 0]));
    answer
}

/// Verifies: TOR-CAPAG-032 (holds)
#[test]
fn the_clock_of_the_card_is_named_by_its_index() {
    let request = stamping_request();
    assert_eq!(
        (request.bytes().len(), words_of(&request, 1)),
        (44, vec![0x41])
    );
    assert_eq!(clock_index(&stamping_answer(0)), Ok(0));
    assert_eq!(clock_index(&stamping_answer(3)), Ok(3));
}

/// Verifies: TOR-CAPAG-032 (fails)
#[test]
fn a_card_without_a_clock_is_an_error() {
    let error = clock_index(&stamping_answer(-1)).unwrap_err();
    assert!(error.to_string().contains("no clock"), "{error}");
    clock_index(&stamping_answer(3)[..11]).unwrap_err();
}

/// Verifies: TOR-CAPAG-015 (holds)
#[test]
fn the_stamp_filter_is_set_to_all_frames_and_the_transmit_type_kept() {
    // struct hwtstamp_config: flags, tx_type, rx_filter; HWTSTAMP_FILTER_ALL is 1.
    let read = stamp_filter_request();
    assert_eq!(
        (read.call(), read.bytes()),
        (Call::StampFilterRead, &[0_u8; 12][..])
    );
    let filter = StampFilter::read(&bytes(&[0, 1, 12])).unwrap();
    assert!(!filter.is_all());
    let set = filter.all_request();
    assert_eq!(
        (set.call(), set.bytes()),
        (Call::StampFilterSet, &bytes(&[0, 1, 1])[..])
    );
    assert!(StampFilter::read(&bytes(&[0, 0, 1])).unwrap().is_all());
}

/// Verifies: TOR-CAPAG-015 (fails)
#[test]
fn every_other_filter_is_not_all_frames() {
    // HWTSTAMP_FILTER_NONE, _SOME and those of PTP and NTP.
    for filter in (0..=15).filter(|&filter| filter != 1) {
        assert!(
            !StampFilter::read(&bytes(&[0, 1, filter])).unwrap().is_all(),
            "{filter}"
        );
    }
    StampFilter::read(&bytes(&[0, 1])).unwrap_err();
}

/// Asserts that `read` takes `whole` and none of its beginnings.
fn assert_whole<T>(what: &str, whole: &[u8], read: impl Fn(&[u8]) -> Result<T, OsError>) {
    assert!(read(whole).is_ok(), "{what}");
    for length in 0..whole.len() {
        assert!(read(&whole[..length]).is_err(), "{what} of {length} bytes");
    }
}

/// Every answer ends with the last byte the recorder reads of it.
///
/// Verifies: TOR-CAPAG-003 (holds), TOR-CAPAG-021 (fails)
#[test]
fn an_answer_cut_short_anywhere_is_an_error() {
    let mut texts = bytes(&[0x3]);
    texts.extend(field("igb", 32));
    texts.extend(field("7.0.0", 32));
    texts.extend(field("1.63", 32));
    assert_whole("driver", &texts, driver);

    assert_whole("number of names", &bytes(&[0x37, 0, 2, 0, 24]), name_count);
    let names_of = |answer: &[u8]| names(answer, 24);
    assert_whole("names", &names_answer(1, &IGB_STATISTICS), names_of);

    let statistics =
        Statistics::of(&owned(&IGB_STATISTICS), &KnownDriver::Igb.counter_names()).unwrap();
    let mut answer = bytes(&[0x1d, 24]);
    answer.resize(8 + 22 * 8, 0);
    assert_whole("statistics", &answer, |answer| statistics.read(answer));

    let features = Features::of(feature_names());
    let is_off = |answer: &[u8]| features.is_off(answer, "rx-all");
    assert_whole("features", &features_answer(&[])[..8 + 16 + 12], is_off);

    let answer = bytes(&[0x3c, 0, 0, 1, 8, 0, 0, 1, 1]);
    assert_whole("channels", &answer, Channels::read);
    let answer = registers_answer(0x0101_1521, 93);
    let counters = |answer: &[u8]| registers(answer, KnownDriver::Igb.register_dump());
    assert_whole("registers", &answer, counters);
    let answer = link_settings_answer(0, -4);
    let asked = |answer: &[u8]| link_settings(answer, MaskWords::NONE);
    assert_whole("link settings", &answer[..16], asked);
    assert_whole("stamping", &stamping_answer(3)[..12], clock_index);
    assert_whole("stamp filter", &bytes(&[0, 1, 1]), StampFilter::read);
}
