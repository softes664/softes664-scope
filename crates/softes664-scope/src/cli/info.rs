// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `info`: a summary of a capture on stdout (End System, channels, speed, VLs with frame
//! counts, the fit per channel, the allowed jitter, the board's Lb and `late_max`, warnings),
//! as text or as JSON (`docs/info-json.md`); with
//! `--find`, the matches of a query instead.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::path::Path;
use std::process::ExitCode;

use scope_core::frame::fmt_vl;
use scope_core::model::{
    Channel, CopySkew, HOST_CAVEAT, LbSource, MAX_COPY_SKEW_NS, Net, Run, WarningKind,
    other_counts, other_list,
};
use scope_core::text::{self, sign};
use serde::Serialize;

mod find;

/// Prints the summary of the capture at `path`, as JSON when `json` is set; fails when the file
/// cannot be opened. With `find`, prints the matches of that query instead (`info --find`).
pub fn run(path: &Path, json: bool, find: Option<&str>) -> ExitCode {
    if let Some(text) = find {
        return find::run(path, json, text);
    }
    match scope_file::open(path) {
        Ok(run) => {
            let text = if json {
                let s = Summary::of(path, &run);
                serde_json::to_string_pretty(&s).expect("summary serializes") + "\n"
            } else {
                summary(path, &run)
            };
            print_out(&text)
        }
        Err(e) => {
            eprintln!("softes664-scope info: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Writes `text` to stdout. A reader that closed the pipe early (`info FILE | head`) is a success;
/// any other write error is reported and fails.
fn print_out(text: &str) -> ExitCode {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => {
            eprintln!("softes664-scope info: {e}");
            ExitCode::FAILURE
        }
        _ => ExitCode::SUCCESS,
    }
}

/// Version of the JSON schema; bumped when a field is renamed or removed.
const SCHEMA: u32 = 1;

/// The numbers of a run that the text and the JSON summary share (`docs/info-json.md`).
#[derive(Debug, Serialize)]
pub(crate) struct Summary {
    schema: u32,
    file: String,
    board: Option<String>,
    speed_mbps: Option<u32>,
    timer_ticks_per_ms: Option<u32>,
    periods: Option<u32>,
    allowed_jitter_ns: PerNet,
    lb_ns: PerNet,
    lb_source: Option<&'static str>,
    late_max_ns: PerNet,
    drops: Option<Vec<IfaceDrops>>,
    copy_skew: Option<SkewSummary>,
    channels: Vec<ChannelSummary>,
    warnings: WarningCounts,
}

/// A value per network, `null` when unknown.
#[derive(Debug, Serialize)]
struct PerNet {
    #[serde(rename = "A")]
    a: Option<i64>,
    #[serde(rename = "B")]
    b: Option<i64>,
}

/// Frames one capture interface dropped.
#[derive(Debug, Serialize)]
struct IfaceDrops {
    iface: String,
    net: Option<&'static str>,
    drops: Option<u64>,
}

/// The time between the copies of a frame on A and B; all but `measured` are `null` when it was
/// not measured, `max_ns` also without a pair.
#[derive(Debug, Default, Serialize)]
struct SkewSummary {
    measured: bool,
    error_ns: Option<i64>,
    pairs: Option<usize>,
    over_limit: Option<usize>,
    max_ns: Option<i64>,
}

/// One channel: its frames, clock fit and VL rows.
#[derive(Debug, Serialize)]
struct ChannelSummary {
    net: &'static str,
    iface: String,
    frames: usize,
    fit: Option<FitSummary>,
    vls: Vec<VlSummary>,
}

/// The clock fit of a channel; a drift that is not finite serializes as `null`.
#[derive(Debug, Serialize)]
struct FitSummary {
    entry: u16,
    offset_ns: i64,
    drift_ppm: f64,
    spread_ns: i64,
}

/// One VL row; the schedule fields are `null` for a VL not in the table.
#[derive(Debug, Serialize)]
struct VlSummary {
    vl: u16,
    frames: usize,
    slots: Option<usize>,
    bag_ns: Option<i64>,
    lmax: Option<u16>,
}

/// Warnings in all and per kind ([`WarningKind::key`]), only the kinds present.
#[derive(Debug, Serialize)]
struct WarningCounts {
    total: usize,
    by_kind: BTreeMap<&'static str, usize>,
}

impl Summary {
    /// The shared numbers of `run`, read from `path`.
    pub(crate) fn of(path: &Path, run: &Run) -> Self {
        let m = &run.meta;
        let mut by_kind = BTreeMap::new();
        for w in &run.warnings {
            *by_kind.entry(w.kind.key()).or_insert(0) += 1;
        }
        Self {
            schema: SCHEMA,
            file: path.display().to_string(),
            board: m.board.clone(),
            speed_mbps: run.speed_mbps(),
            timer_ticks_per_ms: m.tpm,
            periods: m.periods,
            allowed_jitter_ns: PerNet {
                a: run.allowed_jitter_ns(Net::A),
                b: run.allowed_jitter_ns(Net::B),
            },
            lb_ns: PerNet {
                a: m.lb_a_ns,
                b: m.lb_b_ns,
            },
            lb_source: m.lb_source.map(|l| match l {
                LbSource::Console => "console",
                LbSource::Manual => "manual",
            }),
            late_max_ns: PerNet {
                a: m.late_max_a_ns,
                b: m.late_max_b_ns,
            },
            drops: run.stats.as_ref().map(|st| {
                st.ifaces
                    .iter()
                    .map(|i| IfaceDrops {
                        iface: i.iface.clone(),
                        net: i.net.map(Net::name),
                        drops: i.drops,
                    })
                    .collect()
            }),
            copy_skew: SkewSummary::of(run),
            channels: run.channels.iter().map(ChannelSummary::of).collect(),
            warnings: WarningCounts {
                total: run.warnings.len(),
                by_kind,
            },
        }
    }
}

impl SkewSummary {
    /// `None` when the run has no copies to compare.
    fn of(run: &Run) -> Option<Self> {
        match run.copy_skew {
            CopySkew::NotApplicable => None,
            CopySkew::NoClocks => Some(Self::default()),
            CopySkew::Measured {
                error_ns,
                pairs,
                max_ns,
                ..
            } => Some(Self {
                measured: true,
                error_ns: Some(error_ns),
                pairs: Some(pairs),
                over_limit: Some(run.count(WarningKind::CopySkew)),
                max_ns,
            }),
        }
    }
}

impl ChannelSummary {
    fn of(ch: &Channel) -> Self {
        Self {
            net: ch.net.name(),
            iface: ch.iface.clone(),
            frames: ch.frames.len(),
            fit: ch.fit.map(|f| FitSummary {
                entry: f.entry,
                offset_ns: f.offset_ns,
                drift_ppm: f.drift_ppm,
                spread_ns: f.spread_ns,
            }),
            vls: ch
                .vls
                .iter()
                .map(|r| {
                    let in_table = r.bag_ns > 0;
                    VlSummary {
                        vl: r.vl_id,
                        frames: r.frames.len(),
                        slots: in_table.then(|| r.slots.iter().filter(|s| !s.outside).count()),
                        bag_ns: in_table.then_some(r.bag_ns),
                        lmax: in_table.then_some(r.lmax),
                    }
                })
                .collect(),
        }
    }
}

/// `t` ns as ms with 6 decimals (`−0.001570 ms`).
fn ms(t: i64) -> String {
    let a = t.unsigned_abs();
    format!("{}{}.{:06} ms", sign(t < 0), a / 1_000_000, a % 1_000_000)
}

/// `t` ns with its unit, `−160 ns`.
fn ns(t: i64) -> String {
    format!("{}{} ns", sign(t < 0), t.unsigned_abs())
}

/// `A x ns, B y ns`, `-` for an unknown value, `-` alone when both are unknown.
fn per_net(a: Option<i64>, b: Option<i64>) -> String {
    if a.is_none() && b.is_none() {
        return "-".into();
    }
    let v = |x: Option<i64>| x.map_or_else(|| "-".into(), ns);
    format!("A {}, B {}", v(a), v(b))
}

fn or_dash<T: ToString>(v: Option<T>) -> String {
    v.map_or_else(|| "-".into(), |v| v.to_string())
}

/// `other traffic: 79 (ARP 6, TFTP 73)` per network with other traffic: the frames per protocol
/// over all its interfaces, `on A` in front when both networks have some.
fn other_lines(s: &mut String, run: &Run) {
    let has = |n: Net| {
        run.warnings
            .iter()
            .any(|w| w.kind == WarningKind::Other && w.net == Some(n))
    };
    let nets: Vec<Net> = [Net::A, Net::B].into_iter().filter(|&n| has(n)).collect();
    for &net in &nets {
        let total: usize = other_counts(run, net).iter().map(|(_, n)| n).sum();
        let list = other_list(run, net);
        let on = if nets.len() > 1 {
            format!(" on {}", net.name())
        } else {
            String::new()
        };
        let _ = writeln!(s, "  other traffic{on}: {total} ({list})");
    }
}

/// The A/B skew of a run as text, `None` when the run has no copies to compare.
fn run_skew_text(skew: CopySkew) -> Option<String> {
    match skew {
        CopySkew::Measured {
            error_ns,
            pairs,
            max_ns: Some(max),
            ..
        } => Some(format!(
            "max {} (B \u{2212} A) ± {}, {pairs} pairs, limit {}",
            ns(max),
            ns(error_ns),
            ns(MAX_COPY_SKEW_NS)
        )),
        _ => skew.why_no_max().map(str::to_owned),
    }
}

/// The head lines of the text summary: file, run values, drops (the run's own text of them, as
/// the viewer shows it), A/B skew.
fn head_lines(s: &mut String, sm: &Summary, run: &Run) {
    let _ = writeln!(s, "file: {}", sm.file);
    let _ = writeln!(s, "end system: {}", sm.board.as_deref().unwrap_or("-"));
    let _ = writeln!(
        s,
        "speed: {}",
        sm.speed_mbps
            .map_or_else(|| "-".into(), |v| format!("{v} Mb/s"))
    );
    let _ = writeln!(
        s,
        "timer: {}",
        sm.timer_ticks_per_ms
            .map_or_else(|| "-".into(), |v| format!("{v} ticks/ms"))
    );
    let _ = writeln!(s, "periods: {}", or_dash(sm.periods));
    for (name, v) in [
        ("allowed jitter", &sm.allowed_jitter_ns),
        (run.meta.lb_name(), &sm.lb_ns),
        ("late_max (board)", &sm.late_max_ns),
    ] {
        let _ = writeln!(s, "{name}: {}", per_net(v.a, v.b));
    }
    if let Some(st) = &run.stats {
        let _ = writeln!(s, "drops: {}", st.drops_text(", "));
    }
    if let Some(skew) = run_skew_text(run.copy_skew) {
        let _ = writeln!(s, "A/B skew: {skew}");
    }
}

/// The lines of one channel: frames, fit, VL rows.
fn channel_lines(s: &mut String, ch: &ChannelSummary) {
    let _ = writeln!(s, "channel {} ({}): {} frames", ch.net, ch.iface, ch.frames);
    match &ch.fit {
        Some(f) => {
            let _ = writeln!(
                s,
                "  fit: entry {}, offset {}, drift {} ppm, spread {}",
                f.entry,
                ns(f.offset_ns),
                text::fmt_ppm(f.drift_ppm),
                ns(f.spread_ns)
            );
        }
        None => {
            let _ = writeln!(s, "  fit: none");
        }
    }
    for r in &ch.vls {
        let _ = write!(s, "  {}: {} frames", fmt_vl(r.vl), r.frames);
        if let (Some(slots), Some(bag), Some(lmax)) = (r.slots, r.bag_ns, r.lmax) {
            let _ = write!(
                s,
                ", {slots} slots, BAG {} ms, Lmax {lmax}",
                bag / 1_000_000
            );
        }
        s.push('\n');
    }
}

/// The summary printed by `info`.
pub(crate) fn summary(path: &Path, run: &Run) -> String {
    let sm = Summary::of(path, run);
    let mut s = String::new();
    head_lines(&mut s, &sm, run);
    for ch in &sm.channels {
        channel_lines(&mut s, ch);
    }
    if sm.warnings.total == 0 {
        s.push_str("warnings: none\n");
        return s;
    }
    let _ = writeln!(s, "warnings: {}", sm.warnings.total);
    // by kind and text: sn_rejected's PSN is not in its text, drops' count is
    let same = |a: WarningKind, b: WarningKind| a.same_kind(b) && a.label() == b.label();
    let mut kinds: Vec<WarningKind> = Vec::new();
    for w in &run.warnings {
        if !kinds.iter().any(|&k| same(k, w.kind)) {
            kinds.push(w.kind);
        }
    }
    for k in kinds {
        if k == WarningKind::Other {
            other_lines(&mut s, run);
            continue;
        }
        if k == WarningKind::HostFrame {
            let _ = writeln!(
                s,
                "  sent by the capture host: {} ({HOST_CAVEAT})",
                run.host_frames()
            );
            continue;
        }
        let mut of = run.warnings.iter().filter(|w| same(w.kind, k));
        let first = of.next().copied();
        let n = 1 + of.count();
        let _ = write!(s, "  {}: {n}", k.label());
        if let (WarningKind::TableUnusable(_), Some(f)) = (k, &run.table_file) {
            let _ = write!(s, " ({})", f.display());
        }
        if let Some(w) = first
            && let Some(net) = w.net
        {
            if matches!(
                k,
                WarningKind::Drops { .. } | WarningKind::DropsUnknown { .. }
            ) {
                // about the whole run on that network: no time
                let _ = write!(s, " ({})", net.name());
            } else {
                let _ = write!(s, " (first: {} at {})", net.name(), ms(w.t_ns));
            }
        }
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use scope_core::model::{Fit, IfaceStats, Meta, RawChannel, RunStats, VlRow, Warning};

    fn stats(ifaces: &[(&str, Option<Net>, Option<u64>)]) -> RunStats {
        RunStats {
            ifaces: ifaces
                .iter()
                .map(|&(name, net, drops)| IfaceStats {
                    iface: name.into(),
                    net,
                    frames: Some(0),
                    drops,
                })
                .collect(),
            stop_utc_ns: None,
        }
    }

    /// A run with one channel, A on `eth0`, fitted at entry 0 with the given figures.
    fn run_with_fit(offset_ns: i64, drift_ppm: f64, spread_ns: i64) -> Run {
        let mut run = Run::build(Meta::default(), None, Vec::<RawChannel>::new());
        run.channels.push(Channel {
            net: Net::A,
            iface: "eth0".into(),
            fit: Some(Fit {
                offset_ns,
                drift_ppm,
                spread_ns,
                entry: 0,
            }),
            frames: Vec::new(),
            vls: Vec::new(),
            data: Vec::new(),
            twins: None,
            ends: scope_core::model::Ends::default(),
        });
        run
    }

    #[test]
    fn negative_times_and_offsets_carry_u2212() {
        // Only a negative value carries a sign, written U+2212
        assert_eq!(ms(-1_570), "\u{2212}0.001570 ms");
        assert_eq!(ms(1_570), "0.001570 ms");
        assert_eq!(
            per_net(Some(-160), Some(-1)),
            "A \u{2212}160 ns, B \u{2212}1 ns"
        );
        assert_eq!(per_net(Some(0), None), "A 0 ns, B -");
        let mut run = run_with_fit(-160, -0.16, 1_570);
        run.meta.lb_a_ns = Some(-640);
        let s = summary(Path::new("x.scope.pcapng"), &run);
        assert!(s.contains("Lb (board): A \u{2212}640 ns, B -\n"), "{s}");
        assert!(
            s.contains(
                "  fit: entry 0, offset \u{2212}160 ns, drift \u{2212}0.16 ppm, spread 1570 ns\n"
            ),
            "{s}"
        );
        assert!(!s.contains("-0.16") && !s.contains("-160"), "{s}");
    }

    #[test]
    fn json_negative_values_are_plain_numbers() {
        let mut run = run_with_fit(-160, -0.16, 1_570);
        run.meta.lb_a_ns = Some(-640);
        let text = serde_json::to_string(&Summary::of(Path::new("x.scope.pcapng"), &run)).unwrap();
        assert!(!text.contains('\u{2212}'), "{text}");
        let j: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(j["lb_ns"]["A"], -640);
        assert_eq!(j["lb_ns"]["B"], serde_json::Value::Null);
        assert_eq!(j["lb_source"], serde_json::Value::Null);
        assert_eq!(j["channels"][0]["fit"]["offset_ns"], -160);
        assert_eq!(j["channels"][0]["fit"]["drift_ppm"], -0.16);
    }

    #[test]
    fn json_counts_warnings_by_key_and_leaves_table_fields_of_unknown_vls_null() {
        let mut run = Run::build(Meta::default(), None, Vec::<RawChannel>::new());
        run.warnings = vec![
            Warning::net(WarningKind::Drops { n: 5 }, None),
            Warning::run(WarningKind::NoTable),
            Warning::net(WarningKind::Drops { n: 2 }, Some(Net::A)),
        ];
        run.channels.push(Channel {
            net: Net::B,
            iface: "eth1".into(),
            fit: None,
            frames: Vec::new(),
            vls: vec![VlRow {
                vl_id: 17,
                bag_ns: 0,
                lmax: 0,
                slots: Vec::new(),
                frames: vec![0, 1],
            }],
            data: Vec::new(),
            twins: None,
            ends: scope_core::model::Ends::default(),
        });
        let j = serde_json::to_value(Summary::of(Path::new("x.pcap"), &run)).unwrap();
        assert_eq!(
            j["warnings"],
            serde_json::json!({"total": 3, "by_kind": {"drops": 2, "no_table": 1}})
        );
        assert_eq!(
            j["channels"][0],
            serde_json::json!({"net": "B", "iface": "eth1", "frames": 0, "fit": null,
                "vls": [{"vl": 17, "frames": 2, "slots": null, "bag_ns": null, "lmax": null}]})
        );
        assert_eq!(j["drops"], serde_json::Value::Null);
    }

    #[test]
    fn json_keeps_an_unknown_drop_count_per_interface() {
        let mut run = Run::build(Meta::default(), None, Vec::<RawChannel>::new());
        run.stats = Some(stats(&[
            ("cap0", Some(Net::A), Some(0)),
            ("usb0", None, None),
        ]));
        let j = serde_json::to_value(Summary::of(Path::new("x.scope.pcapng"), &run)).unwrap();
        assert_eq!(
            j["drops"],
            serde_json::json!([
                {"iface": "cap0", "net": "A", "drops": 0},
                {"iface": "usb0", "net": null, "drops": null}
            ])
        );
    }

    #[test]
    fn json_writes_a_drift_that_is_not_finite_as_null() {
        let run = run_with_fit(0, f64::NAN, 0);
        let text = serde_json::to_string(&Summary::of(Path::new("x.pcap"), &run)).unwrap();
        let j: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            j["channels"][0]["fit"]["drift_ppm"],
            serde_json::Value::Null
        );
    }

    #[test]
    fn drops_text_names_an_interface_without_a_network() {
        let s = stats(&[("cap0", Some(Net::A), Some(0)), ("usb0", None, Some(5))]);
        assert_eq!(s.drops_text(", "), "A 0, usb0 5");
        let s = stats(&[("cap0", Some(Net::A), Some(0)), ("usb0", None, None)]);
        assert_eq!(s.drops_text(", "), "unknown");
        assert_eq!(RunStats::default().drops_text(", "), "unknown");
    }

    #[test]
    fn drops_warning_without_a_network_in_the_summary() {
        let mut run = Run::build(Meta::default(), None, Vec::<RawChannel>::new());
        run.stats = Some(stats(&[("usb0", None, Some(5))]));
        run.warnings = vec![Warning::net(WarningKind::Drops { n: 5 }, None)];
        let s = summary(Path::new("x.scope.pcapng"), &run);
        assert!(s.contains("drops: usb0 5\n"), "{s}");
        assert!(s.contains("  dropped 5 frames: 1\n"), "{s}");
    }

    #[test]
    fn checks_not_done_have_a_line_without_a_time() {
        let mut run = Run::build(Meta::default(), None, Vec::<RawChannel>::new());
        run.warnings = vec![
            Warning::net(WarningKind::DropsUnknown { partly: true }, Some(Net::B)),
            Warning::run(WarningKind::CopySkewUnchecked),
        ];
        let s = summary(Path::new("x.scope.pcapng"), &run);
        let lines = "warnings: 2\n  lost frames unknown: no count for this port: 1 (B)\n  \
                     A/B skew not checked: no offset between the port clocks: 1\n";
        assert!(s.ends_with(lines), "{s}");
        let j = serde_json::to_value(Summary::of(Path::new("x"), &run)).unwrap();
        assert_eq!(
            j["warnings"]["by_kind"],
            serde_json::json!({"drops_unknown": 1, "copy_skew_unchecked": 1})
        );
    }

    #[test]
    fn warnings_of_one_key_with_other_payloads_are_one_line() {
        let mut run = Run::build(Meta::default(), None, Vec::<RawChannel>::new());
        run.warnings = [20, 31]
            .map(|psn| {
                Warning::at(
                    WarningKind::SnRejected { psn },
                    Net::A,
                    0,
                    0,
                    Some(psn.into()),
                )
            })
            .to_vec();
        let s = summary(Path::new("x.pcap"), &run);
        let label = WarningKind::SnRejected { psn: 0 }.label();
        assert_eq!(s.matches(label.as_str()).count(), 1, "{s}");
        assert!(s.contains(&format!("  {label}: 2 (first: A at ")), "{s}");
    }

    #[test]
    fn warnings_of_one_key_with_other_texts_keep_their_own_lines() {
        // drops of A and B with different counts: one line each, with its own count
        let mut run = Run::build(Meta::default(), None, Vec::<RawChannel>::new());
        run.warnings = vec![
            Warning::net(WarningKind::Drops { n: 5 }, Some(Net::A)),
            Warning::net(WarningKind::Drops { n: 2 }, Some(Net::B)),
        ];
        let s = summary(Path::new("x.pcap"), &run);
        for (n, net) in [(5, "A"), (2, "B")] {
            let label = WarningKind::Drops { n }.label();
            assert!(s.contains(&format!("  {label}: 1 ({net})\n")), "{s}");
        }
    }

    #[test]
    fn host_frames_line_in_the_summary() {
        // two ARP frames sourced from the port's MAC: one line, the count and the caveat
        let host = [0x00, 0x1b, 0x21, 0x3c, 0x4d, 0x20];
        let mut arp = vec![0xff; 6];
        arp.extend_from_slice(&host);
        arp.extend_from_slice(&[0x08, 0x06]);
        arp.resize(60, 0);
        let mut ch = RawChannel::new("eth0", Some(Net::A));
        ch.mac = Some(host);
        ch.push(0, &arp);
        ch.push(1_000_000, &arp);
        let run = Run::build(Meta::default(), None, vec![ch]);
        let s = summary(Path::new("x.pcap"), &run);
        assert!(
            s.contains("  sent by the capture host: 2 (stamps may use another clock)\n"),
            "{s}"
        );
    }

    #[test]
    fn periods_dropped_warning_in_the_summary() {
        let mut run = Run::build(Meta::default(), None, Vec::<RawChannel>::new());
        run.warnings = vec![Warning::run(WarningKind::PeriodsDropped {
            periods: 4_000_000,
            limit: 21_847,
        })];
        let s = summary(Path::new("x.pcap"), &run);
        assert!(
            s.contains(
                "  expected 4000000 periods not used (limit 21847): slots up to the last frame: 1\n"
            ),
            "{s}"
        );
    }

    #[test]
    fn empty_capture_warns_no_frames_with_the_expected_periods() {
        let meta = Meta {
            periods: Some(40),
            ..Meta::default()
        };
        let chans = vec![RawChannel::new("eth0", Some(Net::A))];
        let run = Run::build(meta, None, chans);
        let s = summary(Path::new("x.pcap"), &run);
        assert!(s.contains("periods: 40\n"), "{s}");
        assert!(
            s.contains("  no frames captured (40 periods expected): 1\n"),
            "{s}"
        );
    }

    #[test]
    fn slots_outside_the_traffic_are_not_counted() {
        use scope_core::model::Slot;
        let slot = |outside| Slot {
            t_ns: 0,
            period: 0,
            entry: 0,
            frame: None,
            outside,
        };
        let mut run = Run::build(Meta::default(), None, Vec::<RawChannel>::new());
        run.channels.push(Channel {
            net: Net::A,
            iface: "eth0".into(),
            fit: None,
            frames: Vec::new(),
            vls: vec![VlRow {
                vl_id: 0x11,
                bag_ns: 4_000_000,
                lmax: 64,
                slots: vec![slot(true), slot(false), slot(true)],
                frames: Vec::new(),
            }],
            data: Vec::new(),
            twins: None,
            ends: scope_core::model::Ends::default(),
        });
        let s = summary(Path::new("x.scope.pcapng"), &run);
        assert!(s.contains(", 1 slots, BAG 4 ms, Lmax 64\n"), "{s}");
    }

    #[test]
    fn unusable_table_warning_names_the_table_file() {
        let mut run = Run::build(Meta::default(), None, Vec::<RawChannel>::new());
        run.table_file = Some("d/tx_100.table.bin".into());
        run.warnings = vec![Warning::run(WarningKind::TableUnusable(
            scope_core::table::FormatError::Version(3).into(),
        ))];
        let s = summary(Path::new("d/tx_100.pcap"), &run);
        assert!(
            s.contains(
                "  table unusable: table format version 3, expected 5: 1 (d/tx_100.table.bin)\n"
            ),
            "{s}"
        );
    }
}
