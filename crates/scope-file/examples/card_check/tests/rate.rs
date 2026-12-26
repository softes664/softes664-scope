// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The rates of the clocks.

use super::*;

const HOUR: i64 = 3600 * SECOND;
/// Time between two readings here.
const STEP: i64 = 10 * SECOND;
const START: i64 = T0 - TAI_NS;

/// Hours of readings of the clock `name` and of the time service, which a test changes.
struct Hours {
    dir: TempDir,
    /// System clock, offset, and system less monotonic clock.
    readings: Vec<(i64, i64, i64)>,
    /// System clock, and the offset reported.
    ntp: Vec<(i64, Option<i64>)>,
}

impl Hours {
    /// `long` ns of a clock that is `ahead`, and of a time service that is synchronised and
    /// reports 200 ns.
    fn new(long: i64, ahead: Ahead) -> Self {
        let every = |step: i64| (0..=long / step).map(move |k| k * step);
        Self {
            dir: tempfile::tempdir().unwrap(),
            readings: every(STEP).map(|t| (START + t, ahead(t), 0)).collect(),
            ntp: every(60 * SECOND)
                .map(|t| (START + t - 5 * SECOND, Some(200)))
                .chain([(START + long + 5 * SECOND, Some(200))])
                .collect(),
        }
    }

    fn check(&self) -> Outcome {
        self.check_with(&[])
    }

    /// The same with more arguments.
    fn check_with(&self, more: &[&str]) -> Outcome {
        let mut clocks = String::new();
        for (at, offset, step) in &self.readings {
            let _ = writeln!(clocks, "p1a {at} {offset} 3000 {step}");
        }
        let mut ntp = String::from("# time service\n");
        for (at, offset) in &self.ntp {
            let _ = match offset {
                Some(o) => writeln!(ntp, "{at} 1 {o}"),
                None => writeln!(ntp, "{at} 0 -"),
            };
        }
        self.check_args(&clocks, &ntp, more).unwrap()
    }

    fn check_texts(&self, clocks: &str, ntp: &str) -> Result<Outcome, String> {
        self.check_args(clocks, ntp, &[])
    }

    fn check_args(&self, clocks: &str, ntp: &str, more: &[&str]) -> Result<Outcome, String> {
        let (c, n) = (self.dir.path().join("clocks"), self.dir.path().join("ntp"));
        fs::write(&c, clocks).unwrap();
        fs::write(&n, ntp).unwrap();
        let args = ["rate".into(), "--clocks".into(), c.into()];
        let more: Vec<OsString> = more.iter().map(Into::into).collect();
        run(&[&args[..], &["--ntp".into(), n.into()], &more].concat())
    }
}

/// 12 ppm slow.
fn slow(t: i64) -> i64 {
    TAI_NS - t / 1000 * 12 / 1000
}

#[test]
fn a_constant_rate_is_the_figure() {
    let o = Hours::new(3 * HOUR, slow).check().passes();
    assert_eq!(o.get("readings"), Some("p1a 1081"));
    assert_eq!(o.get("reading_width_max_ns"), Some("p1a 3000"));
    assert_eq!(o.get("hours"), Some("p1a 3"));
    assert_eq!(o.get("rate_min_ppb"), Some("p1a -12000"));
    assert_eq!(o.get("rate_max_ppb"), Some("p1a -12000"));
    assert_eq!(o.get("timebase_ppb"), Some("p1a 12000"));
    assert_eq!(o.get("reference_offset_max_ns"), Some("p1a 200"));
    assert_eq!(o.get("reference_error_ppb"), Some("p1a 0"));
}

#[test]
fn a_clock_that_is_asked_for_needs_readings() {
    let hours = Hours::new(3 * HOUR, slow);
    hours.check_with(&["--clock", "p1a"]).passes();
    let o = hours.check_with(&["--clock", "p1a", "--clock", "p1b"]);
    o.fails_with(&["clock p1b: no reading"]);
}

#[test]
fn the_worst_hour_is_the_figure_and_rounds_up() {
    // 1 ppm, and 3 ppm in the hour from 1:30 to 2:30, between two whole hours
    fn warm(t: i64) -> i64 {
        TAI_NS + t / 1_000_000 + 1 + (t - HOUR * 3 / 2).clamp(0, HOUR) / 500_000
    }
    let o = Hours::new(4 * HOUR, warm).check().passes();
    assert_eq!(o.get("rate_min_ppb"), Some("p1a 1000"));
    assert_eq!(o.get("timebase_ppb"), Some("p1a 3000"));
    fn a_little(t: i64) -> i64 {
        TAI_NS - i64::from(t >= HOUR)
    }
    let o = Hours::new(3 * HOUR, a_little).check().passes();
    assert_eq!(o.get("timebase_ppb"), Some("p1a 1"));
}

#[test]
fn every_clock_is_measured() {
    let h = Hours::new(3 * HOUR, slow);
    let mut clocks = String::new();
    for (at, offset, _) in &h.readings {
        let t = at - START;
        let _ = writeln!(clocks, "p1a {at} {offset} 3000 0");
        let _ = writeln!(
            clocks,
            "eno2 {} {} 900 0",
            at + 40_000,
            TAI_NS + t / 200_000
        );
    }
    let mut ntp = String::new();
    for (at, _) in &h.ntp {
        let _ = writeln!(ntp, "{at} 1 -300");
    }
    let o = h.check_texts(&clocks, &ntp).unwrap();
    assert!(o.passed, "{}", o.text);
    for line in [
        "timebase_ppb p1a 12000",
        "timebase_ppb eno2 5000",
        "reference_offset_max_ns eno2 300",
    ] {
        assert!(o.text.lines().any(|l| l == line), "{}", o.text);
    }
}

#[test]
fn less_than_three_hours_give_no_figure() {
    let o = Hours::new(3 * HOUR - STEP, slow).check();
    assert_eq!(o.get("timebase_ppb"), None);
    o.fails_with(&["clock p1a: no figure: 2 hours count, 3 are needed"]);
    Hours::new(HOUR / 2, slow)
        .check()
        .fails_with(&["0 hours count"]);
}

#[test]
fn an_hour_without_a_synchronised_time_service_does_not_count() {
    let mut h = Hours::new(4 * HOUR, slow);
    // at 0:30: the hours from 0:31 on are good, 3 of them
    h.ntp[30].1 = None;
    let o = h.check().passes();
    assert_eq!(o.get("hours"), Some("p1a 3"));
    // and at 2:00
    h.ntp[120].1 = None;
    let o = h.check();
    assert_eq!(o.get("timebase_ppb"), None);
    o.fails_with(&["2 hours count"]);
}

#[test]
fn the_time_service_is_asked_from_the_beginning_to_the_end() {
    // the first line only after the first reading, the last one before the last
    let mut h = Hours::new(3 * HOUR, slow);
    h.ntp.remove(0);
    h.check().fails_with(&["2 hours count"]);
    let mut h = Hours::new(3 * HOUR, slow);
    h.ntp.pop();
    h.check().fails_with(&["2 hours count"]);
    // one line missing in between is no gap, two are
    let mut h = Hours::new(3 * HOUR, slow);
    h.ntp.remove(90);
    h.check().passes();
    h.ntp.remove(90);
    h.check().fails_with(&["2 hours count"]);
}

#[test]
fn an_hour_with_a_step_of_the_system_clock_does_not_count() {
    let stepped = |step: i64| {
        let mut h = Hours::new(3 * HOUR, slow);
        for r in &mut h.readings[540..] {
            *r = (r.0 + step, r.1 - step, r.2 + step);
        }
        h.check()
    };
    // 1 ms in an hour is 278 ppb
    let o = stepped(1_000_000).passes();
    assert_eq!(o.get("timebase_ppb"), Some("p1a 12278"));
    for step in [1_000_001, -1_000_001, 30 * SECOND] {
        let o = stepped(step);
        assert_eq!(o.get("timebase_ppb"), None);
        o.fails_with(&["2 hours count"]);
    }
}

#[test]
fn small_steps_that_add_up_do_not_count_either() {
    let mut h = Hours::new(3 * HOUR, slow);
    for (k, r) in (0i64..).zip(&mut h.readings) {
        let step = k / 60 * 400_000;
        *r = (r.0 + step, r.1 - step, r.2 + step);
    }
    h.check().fails_with(&["0 hours count"]);
}

#[test]
fn readings_missing_within_an_hour_do_no_harm_and_at_its_end_they_do() {
    let mut h = Hours::new(3 * HOUR, slow);
    h.readings.drain(100..200);
    h.check().passes();
    let mut h = Hours::new(3 * HOUR, slow);
    // from the readings before 0:10 there is none an hour later
    h.readings.drain(355..420);
    let o = h.check();
    o.fails_with(&["2 hours count"]);
}

#[test]
fn a_clock_that_was_set_gives_no_figure() {
    // 10 s at 100 ppm and two widths are 1006 us; the clock itself loses 120 us in them
    let set = |by: i64| {
        let mut h = Hours::new(4 * HOUR, slow);
        for r in &mut h.readings[700..] {
            r.1 += by;
        }
        h.check()
    };
    set(1_126_000).passes();
    let o = set(1_126_001);
    assert_eq!(o.get("timebase_ppb"), None);
    o.fails_with(&["clock p1a: no figure: it moved by 1006001 ns"]);
}

#[test]
fn a_rate_no_line_can_say_fails() {
    fn wild(t: i64) -> i64 {
        // within what two widths allow from reading to reading
        TAI_NS + t / 100_000 * 10 + t / 10_000_000
    }
    Hours::new(3 * HOUR, wild)
        .check()
        .fails_with(&["its rate is 100100 ppb off"]);
}

#[test]
fn inputs_that_cannot_be_read_are_refused() {
    let h = Hours::new(HOUR, slow);
    let good = "p1a 5 5 5 5\n";
    for (clocks, ntp, why) in [
        ("", "5 1 5\n", "clocks: no reading"),
        ("p1a 5\n", "5 1 5\n", "clocks: line 1"),
        (good, "5 1 5\n5 1 5\n", "ntp: line 2: not after"),
        (good, "5 1 -\n", "ntp: line 1: not of the form"),
        (good, "5 yes 5\n", "ntp: line 1: not of the form"),
        (good, "5 0 1.5\n", "ntp: line 1: not of the form"),
        (good, "5 1\n", "ntp: line 1: not of the form"),
    ] {
        let e = h.check_texts(clocks, ntp).map(|o| o.text).unwrap_err();
        assert!(e.contains(why), "{e}");
    }
}
