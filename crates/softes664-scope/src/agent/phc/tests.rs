// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::collections::VecDeque;

use crate::agent::ports::Network;

use super::*;

/// A scripted clock: gives `script` in order and checks that the clock asked for is the one the
/// entry is for; after the script it repeats the last round.
fn scripted(rounds: &[[(usize, i64); 3]]) -> impl FnMut(usize) -> io::Result<i64> + use<> {
    let last = *rounds.last().expect("a round");
    let mut script: VecDeque<_> = rounds.iter().flatten().copied().collect();
    move |i| {
        if script.is_empty() {
            script.extend(last);
        }
        let (port, t) = script.pop_front().expect("refilled");
        assert_eq!(i, port, "clock read out of turn");
        Ok(t)
    }
}

fn reading(offsets: &[i64], error_ns: u64) -> Reading {
    Reading {
        offsets: offsets.to_vec(),
        error_ns,
        fallback: false,
    }
}

#[test]
fn the_tightest_round_counts() {
    let read = scripted(&[
        [(0, 1_000), (1, 6_900), (0, 2_000)],
        [(0, 3_000), (1, 8_050), (0, 3_100)],
        [(0, 4_000), (1, 9_700), (0, 4_800)],
    ]);
    assert_eq!(measure(2, read), Ok(reading(&[0, 5_000], 50)));
}

#[test]
fn every_round_is_looked_at() {
    let mut rounds = [[(0, 0), (1, 900), (0, 1_000)]; ROUNDS];
    rounds[ROUNDS - 1] = [(0, 5_000), (1, 5_710), (0, 5_020)];
    assert_eq!(measure(2, scripted(&rounds)), Ok(reading(&[0, 700], 10)));
}

#[test]
fn the_error_is_half_the_interval_rounded_up() {
    for (width, error) in [(0, 0), (1, 1), (2, 1), (101, 51)] {
        let read = scripted(&[[(0, 100), (1, 100), (0, 100 + width)]]);
        let got = measure(2, read).unwrap();
        assert_eq!(got.error_ns, error, "interval {width}");
    }
}

#[test]
fn three_ports_are_read_against_the_first() {
    // Time between two reads while each of the ports 1 and 2 is read: the larger error counts,
    // whichever port has it.
    for steps in [[10, 30], [30, 10]] {
        let (mut calls, mut t) = (0, 0);
        let got = measure(3, |j| {
            t += steps[calls / (3 * ROUNDS)];
            calls += 1;
            Ok(t + [0, 700, -40_000][j])
        });
        assert_eq!(got, Ok(reading(&[0, 700, -40_000], 30)), "{steps:?}");
        assert_eq!(calls, 2 * 3 * ROUNDS);
    }
}

#[test]
fn a_clock_behind_the_first_has_a_negative_offset() {
    let read = scripted(&[[(0, 1_000_000), (1, 10), (0, 1_000_020)]]);
    assert_eq!(measure(2, read), Ok(reading(&[0, -1_000_000], 10)));
}

#[test]
fn a_round_of_a_clock_that_goes_back_is_left_out() {
    let read = scripted(&[
        [(0, 1_000), (1, 1_000), (0, 999)],
        [(0, 2_000), (1, 2_510), (0, 2_020)],
        [(0, 3_000), (1, 3_000), (0, 2_000)],
    ]);
    assert_eq!(measure(2, read), Ok(reading(&[0, 500], 10)));
}

#[test]
fn a_first_clock_that_always_goes_back_is_an_error() {
    let read = scripted(&[[(0, 1_000), (1, 1_000), (0, 999)]]);
    let (port, why) = measure(2, read).unwrap_err();
    assert_eq!(port, 0);
    assert!(why.contains("back"), "{why}");
}

#[test]
fn a_read_error_names_the_clock() {
    for bad in 0..3 {
        let got = measure(3, |i| {
            if i == bad {
                Err(io::Error::other("gone"))
            } else {
                Ok(0)
            }
        });
        assert_eq!(got, Err((bad, "gone".into())), "clock {bad}");
    }
}

#[test]
fn readings_at_the_ends_of_the_range_do_not_wrap() {
    let read = |i: usize| Ok(if i == 0 { i64::MIN } else { i64::MAX });
    assert_eq!(measure(2, read), Ok(reading(&[0, i64::MAX], 0)));
}

/// The reading of `n` clocks that answer `samples`; read in turn they are 7 ns apart, see
/// [`in_turn`].
fn against_system(
    n: usize,
    samples: impl FnMut(usize) -> io::Result<Vec<Sample>>,
) -> Result<Reading, ReadFail> {
    measure_devices(n, samples, |i| Ok([0, 7, 14][i]))
}

/// The reading of `n` clocks in [`against_system`] that were read in turn.
fn in_turn(n: usize) -> Reading {
    Reading {
        fallback: true,
        ..reading(&[0, 7, 14][..n], 0)
    }
}

#[test]
fn the_tightest_sample_of_each_port_counts() {
    let ports = [
        // 4000 ns ahead of the system clock, half an interval of 5 ns
        vec![
            [1_000, 5_900, 2_000],
            [2_000, 6_005, 2_010],
            [3_000, 7_300, 3_500],
        ],
        // 5998 ns ahead, 2.5 ns
        vec![[4_000, 10_900, 5_000], [5_000, 11_000, 5_005]],
    ];
    let got = against_system(2, |i| Ok(ports[i].clone()));
    assert_eq!(got, Ok(reading(&[0, 1_998], 8)));
}

#[test]
fn the_largest_error_of_the_ports_counts() {
    for widths in [[10, 20, 60], [10, 60, 20]] {
        let mut asked = Vec::new();
        let got = against_system(3, |i| {
            asked.push(i);
            let half = widths[i] / 2;
            Ok(vec![[
                1_000 - half,
                1_000 + [0, 700, -40_000][i],
                1_000 + half,
            ]])
        });
        assert_eq!(got, Ok(reading(&[0, 700, -40_000], 35)), "{widths:?}");
        assert_eq!(asked, [0, 1, 2, 0]);
    }
}

#[test]
fn a_sample_with_a_negative_interval_is_left_out() {
    let port = vec![[2_000, 2_000, 1_999], [3_000, 3_110, 3_020]];
    let got = against_system(2, |_| Ok(port.clone()));
    assert_eq!(got, Ok(reading(&[0, 0], 20)));
}

#[test]
fn a_port_without_a_usable_sample_is_an_error() {
    for bad in 0..2 {
        let got = against_system(2, |i| {
            Ok(vec![[2_000, 2_000, if i == bad { 1_999 } else { 2_010 }]])
        });
        let (port, why) = got.unwrap_err();
        assert_eq!(port, bad);
        assert!(why.contains("back"), "{why}");
    }
}

/// Two clocks, the second 700 ns ahead, all read with an interval of 100 ns. The system clock falls
/// back by `step` ns before the last call of each of the first `tries` readings. Gives the reading
/// and the number of calls.
fn with_steps(step: i64, tries: usize) -> (Result<Reading, ReadFail>, usize) {
    let (mut calls, mut system) = (0, 1_000_000);
    let got = against_system(2, |i| {
        calls += 1;
        if calls % 3 == 0 && calls / 3 <= tries {
            system -= step;
        }
        let clock = 5_000_000 + [0, 700][i];
        Ok(vec![[system - 50, clock, system + 50]])
    });
    (got, calls)
}

#[test]
fn a_step_of_the_system_clock_repeats_the_reading() {
    let good = Ok(reading(&[0, 700], 100));
    // the two readings of port 0 may differ by the sum of their errors; the difference adds to the
    // error, as the other port was read before or after the step
    let stepped = Ok(reading(&[0, 700], 200));
    assert_eq!(with_steps(100, 1), (stepped.clone(), 3));
    assert_eq!(with_steps(-100, 1), (stepped, 3));
    assert_eq!(with_steps(101, 1), (good.clone(), 6));
    assert_eq!(with_steps(-101, 1), (good.clone(), 6));
    assert_eq!(with_steps(101, TRIES - 1), (good, 3 * TRIES));
}

#[test]
fn a_system_clock_that_keeps_stepping_means_reading_in_turn() {
    assert_eq!(with_steps(101, TRIES), (Ok(in_turn(2)), 3 * TRIES));
}

#[test]
fn a_step_inside_a_sample_is_within_the_error() {
    // Both clocks are the system clock 1 ms ahead. It falls back by 1 ms inside the first sample,
    // whose interval is then 0.1 us instead of 1000.1.
    let mut port_0 = [[0, 999_550, 100], [0, 1_000_500, 1_000]].into_iter();
    let got = against_system(2, |i| {
        let sample = if i == 0 { port_0.next() } else { None };
        Ok(vec![sample.unwrap_or([0, 1_000_050, 100])])
    })
    .unwrap();
    assert!(!got.fallback);
    assert!(
        got.offsets[1].unsigned_abs() <= got.error_ns,
        "the clocks are equal: {got:?}"
    );
}

#[test]
fn a_step_of_any_size_at_any_time_is_within_the_error() {
    // Port 1 is 700 ns ahead of port 0. Each reading of a port has three samples, the clock read at
    // the same place in all; the system clock steps once, before its reading `at`.
    const TRUE_OFFSET: i64 = 700;
    const INTERVALS: [[i64; 3]; 3] = [[900, 100, 1_300], [900, 400, 1_300], [900, 1_000, 1_300]];
    for step in [50, 300, 399, 500, 800, 1_200, 2_000, 1_000_000].map(|s| [-s, s]) {
        for (step, at) in step
            .into_iter()
            .flat_map(|s| (0..=18).map(move |at| (s, at)))
        {
            for place in [0, 50, 100] {
                let (mut t, mut system_reads) = (1_000_000, 0);
                let mut intervals = INTERVALS.into_iter().cycle();
                let mut system = |t: i64| {
                    let stepped = system_reads >= at;
                    system_reads += 1;
                    if stepped { t + step } else { t }
                };
                let got = against_system(2, |i| {
                    let sample = |width: i64| {
                        t += 10_000;
                        let before = system(t);
                        let clock = t + width * place / 100 + [0, TRUE_OFFSET][i];
                        [before, clock, system(t + width)]
                    };
                    Ok(intervals.next().unwrap().map(sample).to_vec())
                })
                .unwrap();
                let what = format!("step {step} before reading {at}, clock at {place} %");
                assert!(!got.fallback, "{what}");
                let off = got.offsets[1].abs_diff(TRUE_OFFSET);
                assert!(off <= got.error_ns, "{what}: {got:?}");
                assert!(got.error_ns <= 2_000, "{what}: {got:?}");
            }
        }
    }
}

#[test]
fn a_refused_request_means_reading_in_turn() {
    for errno in [libc::EOPNOTSUPP, libc::ENOTTY, libc::EINVAL] {
        for bad in 0..3 {
            let got = against_system(3, |i| {
                if i == bad {
                    Err(io::Error::from_raw_os_error(errno))
                } else {
                    Ok(vec![[0, 0, 0]])
                }
            });
            assert_eq!(got, Ok(in_turn(3)), "errno {errno}, port {bad}");
        }
    }
}

#[test]
fn another_error_of_the_request_names_the_port() {
    for errno in [libc::EACCES, libc::ENODEV, libc::EIO, libc::EINTR] {
        let error = || io::Error::from_raw_os_error(errno);
        for bad in 0..2 {
            let got = against_system(2, |i| {
                if i == bad {
                    Err(error())
                } else {
                    Ok(vec![[0, 0, 0]])
                }
            });
            assert_eq!(got, Err((bad, error().to_string())), "errno {errno}");
        }
    }
}

#[test]
fn a_clock_that_fails_in_turn_too_is_an_error() {
    let got = measure_devices(
        2,
        |_| Err(io::Error::from_raw_os_error(libc::EOPNOTSUPP)),
        |_| Err(io::Error::other("gone")),
    );
    assert_eq!(got, Err((0, "gone".into())));
}

#[test]
fn samples_at_the_ends_of_the_range_do_not_wrap() {
    let got = against_system(2, |i| {
        Ok(vec![
            [
                [i64::MIN, i64::MIN, i64::MAX],
                [i64::MIN, i64::MAX, i64::MAX],
            ][i],
        ])
    });
    let got = got.unwrap();
    assert_eq!(got.offsets[0], 0);
    assert!(got.offsets[1] > i64::MAX / 2, "{got:?}");
    assert_eq!(got.error_ns, i64::MAX.unsigned_abs());
}

#[test]
fn readings_of_the_first_port_far_apart_do_not_wrap() {
    let mut port_0 = [[0, i64::MIN, i64::MAX], [0, 0, i64::MAX]].into_iter();
    let got = against_system(2, |i| {
        let sample = if i == 0 { port_0.next() } else { None };
        Ok(vec![sample.unwrap_or([0, 0, i64::MAX])])
    });
    assert!(got.unwrap().error_ns >= i64::MAX.unsigned_abs());
}

#[test]
fn a_time_out_of_range_is_an_error() {
    assert_eq!(
        time_ns(1_765_670_400, 5).unwrap(),
        1_765_670_400_000_000_005
    );
    assert_eq!(time_ns(-1, 5).unwrap(), -999_999_995);
    assert!(time_ns(i64::MAX, 0).is_err());
    assert!(time_ns(i64::MAX / 1_000_000_000, 999_999_999).is_err());
}

/// A sysfs root where port `pa` has the entries `entries` in `device/ptp`.
fn sysfs(entries: &[&str]) -> tempfile::TempDir {
    let sys = tempfile::tempdir().unwrap();
    let ptp = sys.path().join("class/net/pa/device/ptp");
    fs::create_dir_all(&ptp).unwrap();
    for e in entries {
        fs::create_dir(ptp.join(e)).unwrap();
    }
    sys
}

#[test]
fn the_device_of_a_port_comes_from_sysfs() {
    for entry in ["ptp3", "ptp12"] {
        let sys = sysfs(&[entry]);
        let path = sys.path().join("dev").join(entry);
        assert_eq!(device_path(sys.path(), "pa"), Ok(path));
    }
    // Only cards made of files have their devices elsewhere.
    assert_eq!(devices_dir(Path::new("/sys")), Path::new("/dev"));
}

#[test]
fn a_clock_is_checked_by_opening_it() {
    let sys = sysfs(&["ptp3"]);
    let device = sys.path().join("dev/ptp3");
    let why = check(sys.path(), "pa").unwrap_err();
    assert!(why.starts_with(&format!("{}: ", device.display())), "{why}");
    fs::create_dir(sys.path().join("dev")).unwrap();
    fs::write(&device, "").unwrap();
    assert_eq!(check(sys.path(), "pa"), Ok(()));
}

#[test]
fn a_port_without_one_device_is_an_error() {
    for (entries, word) in [
        (&[][..], "no clock"),
        (&["power", "ptp", "ptpx", "ptp1x"][..], "no clock"),
        (&["ptp0", "ptp1"][..], "more than one clock"),
    ] {
        let sys = sysfs(entries);
        let why = device_path(sys.path(), "pa").unwrap_err();
        assert!(why.contains(word), "{entries:?}: {why}");
    }
}

#[test]
fn a_missing_port_names_the_folder() {
    let sys = sysfs(&["ptp0"]);
    let why = device_path(sys.path(), "pb").unwrap_err();
    assert!(why.contains("class/net/pb/device/ptp"), "{why}");
}

#[test]
fn fake_readings_are_parsed() {
    let clock = |start, stop| FakeClock {
        first: start,
        last: stop,
    };
    assert_eq!(
        parse_fake("pa=0,0;pb=2000000,2000400"),
        Ok((
            vec![
                ("pa".into(), clock(Some(0), Some(0))),
                ("pb".into(), clock(Some(2_000_000), Some(2_000_400))),
            ],
            None
        ))
    );
    assert_eq!(
        parse_fake("pa=-,-5;wait:/a=b;pb=7,-"),
        Ok((
            vec![
                ("pa".into(), clock(None, Some(-5))),
                ("pb".into(), clock(Some(7), None)),
            ],
            Some("/a=b".into())
        ))
    );
}

#[test]
fn malformed_fake_readings_are_errors() {
    for (text, part) in [
        ("junk", "junk"),
        ("pa", "pa"),
        ("pa=1", "pa=1"),
        ("pa=1,2,3", "pa=1,2,3"),
        ("pa=1,x", "pa=1,x"),
        ("pa=1,", "pa=1,"),
        ("=1,2", "=1,2"),
        ("pa=0,0;pb", "pb"),
        ("pa=0,0;", "\"\""),
        ("pa=0,9223372036854775808", "9223372036854775808"),
        ("pa=0,0;pa=1,1", "pa"),
    ] {
        let why = parse_fake(text).unwrap_err();
        assert!(why.contains(part), "{text:?}: {why}");
    }
}

fn ports(names: &[&str]) -> Vec<Port> {
    names
        .iter()
        .map(|n| Port {
            name: (*n).into(),
            end_system: "es-1".into(),
            network: Network::A,
        })
        .collect()
}

/// The clocks of ports `names` with the readings `fake`, and the sender for the first frames; the
/// sysfs root does not exist.
fn open_fake(names: &[&str], fake: &str) -> Option<(PortClocks, Sender<usize>)> {
    PortClocks::open(
        Path::new("/nonexistent"),
        &ports(names),
        Some(OsStr::new(fake)),
    )
}

/// The offsets of a capture in which the ports `heard` have a frame each, in this order.
fn offsets(names: &[&str], fake: &str, heard: &[usize]) -> Option<ClockOffsets> {
    let (clocks, first_frame) = open_fake(names, fake).expect("clocks");
    for port in heard {
        first_frame.send(*port).unwrap();
    }
    drop(first_frame);
    clocks.into_offsets()
}

#[test]
fn both_readings_become_the_offsets_of_the_file() {
    for heard in [[0, 1], [1, 0]] {
        assert_eq!(
            offsets(&["pa", "pb"], "pa=0,0;pb=2000000,2000400", &heard),
            Some(ClockOffsets {
                start: vec![0, 2_000_000],
                stop: vec![0, 2_000_400],
                error_ns: 0,
            })
        );
    }
}

/// A port that has had no frame gives no offsets, however many the others have.
#[test]
fn the_first_reading_needs_a_frame_of_every_port() {
    let fake = "pa=0,0;pb=1,1;pc=2,2";
    for heard in [&[][..], &[0], &[1, 2], &[0, 2, 2]] {
        assert_eq!(offsets(&["pa", "pb", "pc"], fake, heard), None, "{heard:?}");
    }
    assert!(offsets(&["pa", "pb", "pc"], fake, &[2, 0, 1]).is_some());
}

/// The end of a capture does not wait for ever for a first reading.
#[test]
fn a_reading_that_does_not_end_is_given_up() {
    let dir = tempfile::tempdir().unwrap();
    let gate = dir.path().join("gate");
    let fake = format!("pa=0,0;pb=1,1;wait:{}", gate.display());
    let t0 = std::time::Instant::now();
    assert_eq!(offsets(&["pa", "pb"], &fake, &[0, 1]), None);
    assert!(t0.elapsed() >= FIRST_LIMIT);
    fs::write(&gate, "").unwrap();
    assert!(offsets(&["pa", "pb"], &fake, &[0, 1]).is_some());
}

#[test]
fn the_larger_error_of_start_and_stop_goes_to_the_file() {
    for (at_start, at_stop) in [(300, 40), (40, 300)] {
        assert_eq!(
            file_offsets(reading(&[0, 5], at_start), reading(&[0, 7], at_stop)),
            ClockOffsets {
                start: vec![0, 5],
                stop: vec![0, 7],
                error_ns: 300,
            }
        );
    }
}

#[test]
fn offsets_follow_the_order_of_the_ports() {
    let fake = "pa=100,100;pb=250,260;pc=50,50";
    let offsets = offsets(&["pc", "pa", "pb"], fake, &[0, 1, 2]).expect("readable clocks");
    assert_eq!(offsets.start, [0, 50, 200]);
    assert_eq!(offsets.stop, [0, 50, 210]);
}

#[test]
fn a_clock_that_is_not_readable_both_times_gives_no_offsets() {
    for fake in ["pa=0,0;pb=2000000,-", "pa=0,0;pb=-,0", "pa=0,0", "pb=0,0"] {
        assert_eq!(offsets(&["pa", "pb"], fake, &[0, 1]), None, "{fake}");
    }
}

#[test]
fn one_port_and_a_malformed_override_open_nothing() {
    assert!(open_fake(&["pa"], "pa=0,0").is_none());
    assert!(open_fake(&["pa", "pb"], "junk").is_none());
}

#[test]
fn ports_without_a_clock_open_nothing() {
    let sys = sysfs(&[]);
    for fake in [None, Some(OsStr::new(""))] {
        assert!(PortClocks::open(sys.path(), &ports(&["pa", "pb"]), fake).is_none());
    }
}

#[test]
fn the_log_line_names_the_ports() {
    let names = ["pa", "pb", "pc"].map(String::from);
    assert_eq!(
        describe(Moment::First, &names[..2], &reading(&[0, 2_000_000], 0)),
        "port clocks after the first frames: pb 2000000 ns from pa, ± 0 ns"
    );
    assert_eq!(
        describe(Moment::Last, &names, &reading(&[0, -160, 5], 90)),
        "port clocks after the stop: pb \u{2212}160 ns, pc 5 ns from pa, ± 90 ns"
    );
}

#[test]
fn the_log_line_names_the_fallback() {
    let names = ["pa", "pb"].map(String::from);
    assert_eq!(
        describe(Moment::First, &names, &in_turn(2)),
        "port clocks after the first frames: pb 7 ns from pa, ± 0 ns (fallback: clock_gettime)"
    );
}

#[test]
fn a_file_that_is_no_clock_cannot_be_read() {
    let file = tempfile::tempfile().unwrap();
    assert!(clock_ns(&file).is_err());
    assert!(samples(&file).is_err());
}

/// `struct ptp_sys_offset_extended` and its request in `linux/ptp_clock.h`, checked when the tests
/// are built: `_IOWR('=', 9, 1216 bytes)`, in the 32 bits the kernel looks at.
#[cfg(target_os = "linux")]
const _: () = {
    assert!(size_of::<libc::ptp_sys_offset_extended>() == 16 + 25 * 3 * 16);
    assert!(libc::PTP_SYS_OFFSET_EXTENDED as u32 == 0xC4C0_3D09);
};

#[test]
fn clock_id_follows_the_kernel_macro() {
    // (~fd << 3) | 3
    assert_eq!(clock_id(0), -5);
    assert_eq!(clock_id(3), -29);
}
