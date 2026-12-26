// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Writes one fault scenario's files: the sender's schedule file per network, the table and the
//! synthetic capture.
//!
//! `cargo run -p scope-file --example gen_scenario -- SCENARIOS.toml ID OUT_DIR` writes
//! `ID.A.sch`, `ID.B.sch`, `ID.table.bin` and `ID.scope.pcapng` into `OUT_DIR` (made when
//! missing) and prints the frames per network;
//! `cargo run -p scope-file --example gen_scenario -- --list SCENARIOS.toml` prints the ID,
//! version and title of every scenario, tab-separated, and `synthetic only: REASON` after them
//! for a scenario the bench cannot play (its `bench` key);
//! `cargo run -p scope-file --example gen_scenario -- --bench-args SCENARIOS.toml ID` prints the
//! line a bench run needs, `version=V periods=P swap_ports=0|1 bad_fcs=-|A|B|AB`, the last the
//! networks it sends a frame with a wrong FCS on, and refuses a scenario the bench cannot play. A wrong argument list exits with 2, an error of the file or the
//! scenario, and that refusal, with 1.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

use scope_core::frame::Net;
use scope_file::scenario;

const USAGE: &str = "usage: gen_scenario SCENARIOS.toml ID OUT_DIR | gen_scenario --list \
                     SCENARIOS.toml | gen_scenario --bench-args SCENARIOS.toml ID";

/// Why a run gives no output.
#[derive(Debug, PartialEq, Eq)]
enum Failure {
    /// The arguments are not one of the three forms.
    Usage,
    /// The file, the scenario or the output folder failed, with the reason.
    Error(String),
}

impl Failure {
    /// The process exit code.
    fn code(&self) -> u8 {
        match self {
            Self::Usage => 2,
            Self::Error(_) => 1,
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match run(&args) {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(f) => {
            match &f {
                Failure::Usage => eprintln!("{USAGE}"),
                Failure::Error(e) => eprintln!("{e}"),
            }
            ExitCode::from(f.code())
        }
    }
}

/// Runs the command line `args` (without the program name) and returns what it prints.
fn run(args: &[OsString]) -> Result<String, Failure> {
    match args {
        [flag, file] if flag == "--list" => list(Path::new(file)),
        [flag, file, id] if flag == "--bench-args" => {
            bench_args(Path::new(file), &id.to_string_lossy())
        }
        [file, id, out] if !file.to_string_lossy().starts_with("--") => {
            generate(Path::new(file), &id.to_string_lossy(), Path::new(out))
        }
        _ => Err(Failure::Usage),
    }
}

/// ID, version and title of every scenario of `file`, one per line, and for one the bench cannot
/// play `synthetic only: REASON`.
fn list(file: &Path) -> Result<String, Failure> {
    let es = scenario::load(file).map_err(|e| Failure::Error(e.to_string()))?;
    let mut s = String::new();
    for e in &es {
        let _ = write!(s, "{}\tv{}\t{}", e.id, e.version, e.title);
        if let Some(why) = &e.bench {
            let _ = write!(s, "\tsynthetic only: {why}");
        }
        s.push('\n');
    }
    Ok(s)
}

/// Scenario `id` of `file`.
fn entry(file: &Path, id: &str) -> Result<scenario::Entry, Failure> {
    let es = scenario::load(file).map_err(|e| Failure::Error(e.to_string()))?;
    es.into_iter()
        .find(|e| e.id == id)
        .ok_or_else(|| Failure::Error(format!("{}: no scenario {id}", file.display())))
}

/// The bench run's line of scenario `id` of `file`: version, periods, port swap and the networks
/// with a frame planned with a wrong FCS (`-` for none), which their capture port drops; an error
/// for a scenario the bench cannot play.
fn bench_args(file: &Path, id: &str) -> Result<String, Failure> {
    let e = entry(file, id)?;
    if let Some(why) = &e.bench {
        return Err(Failure::Error(format!(
            "{id} v{}: synthetic only, the bench cannot play it: {why}",
            e.version
        )));
    }
    let f = e
        .scenario
        .frames()
        .map_err(|err| Failure::Error(format!("{id}: {err}")))?;
    let damaged = |net| f.planned.iter().any(|p| p.net == net && p.bad_fcs);
    let bad_fcs = match (damaged(Net::A), damaged(Net::B)) {
        (false, false) => "-",
        (true, false) => "A",
        (false, true) => "B",
        (true, true) => "AB",
    };
    Ok(format!(
        "version={} periods={} swap_ports={} bad_fcs={bad_fcs}\n",
        e.version,
        e.scenario.periods,
        u8::from(e.swap_ports)
    ))
}

/// Writes the files of scenario `id` of `file` into `out`; returns its frame counts.
fn generate(file: &Path, id: &str, out: &Path) -> Result<String, Failure> {
    let fail = Failure::Error;
    let e = entry(file, id)?;
    let f = e
        .scenario
        .frames()
        .map_err(|err| fail(format!("{id}: {err}")))?;
    let [a, b] = scenario::write_files(out, &e, &f).map_err(|err| fail(format!("{id}: {err}")))?;
    Ok(format!(
        "{id} v{}: A {a} frames, B {b} frames -> {}\n",
        e.version,
        out.display()
    ))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn catalogue() -> String {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/data/scenarios.toml")
            .display()
            .to_string()
    }

    fn args(a: &[&str]) -> Vec<OsString> {
        a.iter().map(OsString::from).collect()
    }

    #[test]
    fn a_wrong_argument_list_is_usage_with_code_2() {
        for a in [
            &[][..],
            &["--list"],
            &["a", "b"],
            &["a", "b", "c", "d"],
            &["--list", "a", "b"],
            &["--bench-args"],
            &["--bench-args", "a"],
            &["--bench-args", "a", "b", "c", "d"],
        ] {
            let f = run(&args(a)).unwrap_err();
            assert_eq!((&f, f.code()), (&Failure::Usage, 2), "{a:?}");
        }
    }

    #[test]
    fn list_prints_every_scenario() {
        let text = run(&args(&["--list", &catalogue()])).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 45);
        assert!(lines[1].starts_with("FS-02\tv1\t"), "{}", lines[1]);
        assert_eq!(lines[1].split('\t').count(), 3, "{}", lines[1]);
        let fs25: Vec<&str> = lines[24].split('\t').collect();
        assert_eq!(fs25[..2], ["FS-25", "v3"], "{}", lines[24]);
        assert_eq!(fs25.len(), 4, "{}", lines[24]);
        assert!(fs25[3].starts_with("synthetic only: "), "{}", lines[24]);
    }

    #[test]
    fn bench_args_refuses_a_synthetic_only_scenario() {
        let f = run(&args(&["--bench-args", &catalogue(), "FS-25"])).unwrap_err();
        assert_eq!(f.code(), 1);
        let Failure::Error(m) = f else {
            panic!("{f:?}")
        };
        assert!(m.starts_with("FS-25 v3: synthetic only"), "{m}");
    }

    #[test]
    fn bench_args_prints_version_periods_and_swap() {
        for (id, line) in [
            ("FS-02", "version=1 periods=4 swap_ports=0 bad_fcs=-\n"),
            ("FS-14", "version=1 periods=4 swap_ports=1 bad_fcs=-\n"),
            ("FS-20", "version=2 periods=17 swap_ports=0 bad_fcs=-\n"),
            ("FS-26", "version=2 periods=4 swap_ports=0 bad_fcs=A\n"),
        ] {
            assert_eq!(
                run(&args(&["--bench-args", &catalogue(), id])).unwrap(),
                line,
                "{id}"
            );
        }
    }

    #[test]
    fn bench_args_names_the_networks_with_a_wrong_fcs_from_the_planned_frames() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.toml");
        let bad = |net| format!(r#"{{ kind = "fcs_bad", net = "{net}", vl = 17, nth = 20 }}"#);
        let drop = r#"{ kind = "drop", net = "A", vl = 17, nth = 20 }"#.to_owned();
        for (faults, want) in [
            (vec![bad("B")], "B"),
            (vec![bad("B"), bad("A")], "AB"),
            // The damaged frame is not sent.
            (vec![bad("A"), drop], "-"),
        ] {
            let text = format!(
                "[[scenario]]\nid = \"X-1\"\nversion = 1\ntitle = \"t\"\nclause = \"c\"\n\
                 es_counter = \"e\"\ntable = \"synth:tx_100_ab\"\nperiods = 4\nfaults = [{}]\nscope = {{}}\n",
                faults.join(", ")
            );
            std::fs::write(&file, text).unwrap();
            let line = run(&args(&["--bench-args", &file.display().to_string(), "X-1"])).unwrap();
            assert_eq!(
                line,
                format!("version=1 periods=4 swap_ports=0 bad_fcs={want}\n")
            );
        }
    }

    #[test]
    fn generate_writes_four_files() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let text = run(&args(&[&catalogue(), "FS-02", &out.display().to_string()])).unwrap();
        assert!(
            text.starts_with("FS-02 v1: A 224 frames, B 223 frames -> "),
            "{text}"
        );
        for name in [
            "FS-02.A.sch",
            "FS-02.B.sch",
            "FS-02.table.bin",
            "FS-02.scope.pcapng",
        ] {
            assert!(out.join(name).is_file(), "{name}");
        }
    }

    #[test]
    fn errors_of_the_file_or_scenario_have_code_1() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().display().to_string();
        for a in [
            args(&["--list", "no-such.toml"]),
            args(&["no-such.toml", "FS-02", &out]),
            args(&[&catalogue(), "FS-99", &out]),
            args(&["--bench-args", &catalogue(), "FS-99"]),
            args(&["--bench-args", "no-such.toml", "FS-02"]),
        ] {
            let f = run(&a).unwrap_err();
            assert!(matches!(f, Failure::Error(_)), "{a:?}");
            assert_eq!(f.code(), 1);
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
