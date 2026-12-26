// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The figure of the stamps: errors put into the clocks and the stamps come out of it again.

use super::*;

/// 50 ppm fast.
fn fast(t: i64) -> i64 {
    TAI_NS + t / 20_000
}

/// Drifts in a curve: 25 us over 5 s, 60 times as much bend as was seen between two crystals.
fn curved(t: i64) -> i64 {
    let ms = t / 1_000_000;
    TAI_NS - 7 * SECOND + ms * ms / 1000
}

#[test]
fn a_constant_difference_is_the_figure() {
    let o = Bench::new().check_stamps().passes();
    for key in [
        "stamp_acc_ns",
        "difference_min_ns",
        "difference_median_ns",
        "difference_max_ns",
    ] {
        assert_eq!(o.number(key), DELAY_NS, "{key}");
    }
    assert_eq!(o.number("spread_ns"), 0);
    assert_eq!(o.number("tx_stamps"), 1344);
    assert_eq!(o.number("outside_bursts"), 1344);
    assert_eq!(o.number("outside_bursts_stamped"), 1344);
    assert_eq!(o.number("reading_error_ns"), 1200);
    assert_eq!(o.number("reading_bend_ns"), 0);
    assert_eq!(o.number("system_step_ns"), 0);
    assert_eq!(o.number("launch_frames"), 0);
}

#[test]
fn a_difference_below_zero_counts_without_its_sign() {
    let mut b = Bench::new();
    for f in &mut b.frames {
        f.stamp_ns -= 1000;
    }
    let o = b.check_stamps().passes();
    assert_eq!(o.number("stamp_acc_ns"), 360);
    assert_eq!(o.number("difference_median_ns"), -360);
}

#[test]
fn a_rate_of_a_clock_does_not_show() {
    for (tx, rx) in [(tai as Ahead, fast as Ahead), (fast, tai)] {
        let o = Bench::with_clocks(tx, rx).check_stamps().passes();
        // two times rounded to 1 ns
        assert!((638..=642).contains(&o.number("stamp_acc_ns")));
        assert!(o.number("spread_ns") <= 4);
    }
}

#[test]
fn a_drift_in_a_curve_does_not_show() {
    let o = Bench::with_clocks(fast, curved).check_stamps().passes();
    // between two readings the curve is 0.25 us from the line
    let bend = o.number("reading_bend_ns");
    assert!((900..=1100).contains(&bend), "{bend}");
    let acc = o.number("stamp_acc_ns");
    assert!((DELAY_NS - 5..=DELAY_NS + 255).contains(&acc), "{acc}");
    assert!((DELAY_NS - 255..=DELAY_NS + 5).contains(&o.number("difference_min_ns")));
}

#[test]
fn a_clock_that_counts_from_its_start_is_as_good() {
    fn young(t: i64) -> i64 {
        TAI_NS - T0 + 100 * SECOND + t / 100_000
    }
    let o = Bench::with_clocks(tai, young).check_stamps().passes();
    assert!((638..=642).contains(&o.number("stamp_acc_ns")));
}

#[test]
fn one_frame_that_is_off_makes_the_figure() {
    let mut b = Bench::new();
    b.frames[700].stamp_ns += 5000;
    let o = b.check_stamps().passes();
    assert_eq!(o.number("stamp_acc_ns"), 5640);
    assert_eq!(o.number("difference_min_ns"), 640);
    assert_eq!(o.number("difference_median_ns"), 640);
    let spread = o.number("spread_ns");
    assert!((4980..=5020).contains(&spread), "{spread}");
}

#[test]
fn a_difference_of_a_millisecond_fails() {
    let mut b = Bench::new();
    b.frames[700].stamp_ns += 999_359;
    let o = b.check_stamps().passes();
    assert_eq!(o.number("stamp_acc_ns"), 999_999);
    b.frames[700].stamp_ns += 1;
    b.check_stamps().fails_with(&["a stamp is 1000000 ns off"]);
}

#[test]
fn a_frame_without_a_transmit_stamp_is_reported_apart() {
    let mut b = Bench::new();
    b.sendings[0].log[700].1 = None;
    b.frames[700].stamp_ns += 900_000;
    let o = b.check_stamps().passes();
    assert_eq!(o.number("stamp_acc_ns"), 640);
    assert_eq!(o.number("tx_stamps"), 1343);
    assert_eq!(o.number("launch_frames"), 1);
    // counted from its launch
    assert_eq!(o.number("launch_difference_min_ns"), 900_680);
    assert_eq!(o.number("launch_difference_max_ns"), 900_680);
}

#[test]
fn a_frame_that_is_not_the_one_sent_is_not_measured() {
    let mut b = Bench::new();
    b.frames[700].stamp_ns += 5000;
    b.frames[700].bytes[60] ^= 1;
    let o = b.check_stamps().fails_with(&["have other bytes than sent"]);
    assert_eq!(o.number("stamp_acc_ns"), 640);
}

/// A run with 100 frames back to back after a frame of VL 17.
fn with_burst() -> Bench {
    let mut b = Bench::new();
    b.sendings.clear();
    b.frames.clear();
    let burst = Fault::Burst {
        net: Nets::A,
        vl: 17,
        after_nth: 17,
        count: 100,
    };
    b.send(schedule(24, vec![burst]), T0, tai, tai);
    b
}

/// Takes the stamps of the frames of `log` in a burst, or of the others, but for the first `keep`.
fn unstamp(b: &mut Bench, in_burst: bool, keep: usize) {
    let log = &mut b.sendings[0].log;
    let near = |a: i64, b: i64| b - a < 500_000;
    let burst: Vec<bool> = (0..log.len())
        .map(|i| {
            (i > 0 && near(log[i - 1].0, log[i].0))
                || (i + 1 < log.len() && near(log[i].0, log[i + 1].0))
        })
        .collect();
    let of = log.iter_mut().zip(burst).filter(|(_, b)| *b == in_burst);
    for ((_, stamp), _) in of.skip(keep) {
        *stamp = None;
    }
}

#[test]
fn a_burst_needs_no_stamps() {
    let mut b = with_burst();
    unstamp(&mut b, true, 1);
    let o = b.check_stamps().passes();
    // the 100 frames and the one they follow
    assert_eq!(o.number("outside_bursts"), 1343);
    assert_eq!(o.number("tx_stamps"), 1344);
    assert_eq!(o.number("launch_frames"), 100);
    assert_eq!(o.number("stamp_acc_ns"), 640);
}

#[test]
fn too_few_stamps_give_no_figure() {
    let mut b = with_burst();
    // 90 % of 1343 is 1208.7
    unstamp(&mut b, false, 1209);
    b.check_stamps().passes();
    unstamp(&mut b, false, 1208);
    b.check_stamps().has_no_figure("1208 of the 1343 frames");
}

#[test]
fn no_stamp_gives_no_figure() {
    let mut b = Bench::new();
    unstamp(&mut b, false, 0);
    b.check_stamps()
        .has_no_figure("no frame has a transmit stamp");
}

/// The readings without those of `name` in the seconds `gone`.
fn without(b: &Bench, name: &str, gone: std::ops::Range<i64>) -> String {
    let first = T0 - TAI_NS;
    let keep = |l: &&str| {
        let mut words = l.split(' ');
        let own = words.next() == Some(name);
        let at: i64 = words.next().unwrap().parse().unwrap_or(0);
        !(own && gone.contains(&(at - first).div_euclid(SECOND)))
    };
    let lines: Vec<&str> = b.clocks.lines().filter(keep).collect();
    lines.join("\n")
}

#[test]
fn a_gap_in_the_readings_gives_no_figure() {
    for name in ["tx", "rx"] {
        let mut b = Bench::new();
        // 2 s from reading to reading are near enough
        b.clocks = without(&b, name, 1..2);
        b.check_stamps().passes();
        b.clocks = without(&b, name, 0..3);
        let o = b.check_stamps();
        assert_eq!(o.number("tx_stamps"), 1344);
        o.has_no_figure("");
        // none before the first frame, none after the last
        for gone in [-2..1, 2..99] {
            b.clocks = readings(&[("tx", tai), ("rx", tai)], 20);
            b.clocks = without(&b, name, gone);
            b.check_stamps().has_no_figure("");
        }
    }
}

#[test]
fn a_clock_that_went_back_gives_no_figure() {
    fn set_back(t: i64) -> i64 {
        if t < SECOND { TAI_NS } else { 0 }
    }
    let mut b = Bench::new();
    b.clocks = readings(&[("tx", tai), ("rx", set_back)], 20);
    b.check_stamps().has_no_figure("the clock rx went back");
}

#[test]
fn a_step_of_the_system_clock_is_told_and_a_large_one_gives_no_figure() {
    // from 1 s on the system clock is `step` ahead of what it was: all offsets fall by it
    let stepped = |step: i64| {
        let mut b = Bench::new();
        let mut text = String::new();
        for line in b.clocks.lines().skip(1) {
            let words: Vec<&str> = line.split(' ').collect();
            let n: Vec<i64> = words[1..].iter().map(|w| w.parse().unwrap()).collect();
            let by = if n[0] > T0 - TAI_NS + SECOND { step } else { 0 };
            let (system, offset, since) = (n[0] + by, n[1] - by, n[3] + by);
            let _ = writeln!(text, "{} {system} {offset} {} {since}", words[0], n[2]);
        }
        b.clocks = text;
        b.check_stamps()
    };
    let o = stepped(1_000_000).passes();
    assert_eq!(o.number("system_step_ns"), 1_000_000);
    assert!((638..=1700).contains(&o.number("stamp_acc_ns")));
    stepped(-1_000_001).has_no_figure("the system clock made a step of 1000001 ns");
}

#[test]
fn readings_that_cannot_be_used_are_refused() {
    let b = Bench::new();
    let refused = |clocks: &str, tx: &str, why: &str| {
        let mut args = b.write(&b.file());
        fs::write(b.path("clocks"), clocks).unwrap();
        args.push("--clocks".into());
        args.push(b.path("clocks").into());
        args.extend(["--tx-clock", tx, "--rx-clock", "rx"].map(OsString::from));
        let e = run(&args).map(|o| o.text).expect_err("refused");
        assert!(e.contains("clocks: ") && e.contains(why), "{e}");
    };
    refused(&b.clocks, "eth9", "no reading of a clock eth9");
    refused("", "tx", "no reading of a clock tx");
    let last = b.clocks.lines().last().unwrap();
    for line in [
        "rx",
        "rx 1 2 3",
        "rx 1 2 3 4 5",
        "rx 1 2 x 4",
        "rx -5 2 3 4",
        last,
    ] {
        let text = format!("{}{line}\n", b.clocks);
        let number = format!("line {}: ", text.lines().count());
        refused(&text, "tx", &number);
    }
}
