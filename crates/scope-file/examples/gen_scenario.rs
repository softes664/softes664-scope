// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Writes the files of fault scenarios: one scenario's schedule files and the capture of its frames as
//! the capture agent leaves one, or what a bench run of each needs.
//!
//! `cargo run -p scope-file --example gen_scenario -- SCENARIOS.toml ID OUT_DIR` writes
//! `ID.A.sch`, `ID.B.sch`, `ID-A.pcapng`, `ID-B.pcapng`, `ID.table.bin` and `ID.capture.json` into
//! `OUT_DIR` (made when missing), no recording for a network without a frame, and prints the frames per
//! network;
//! `cargo run -p scope-file --example gen_scenario -- --list SCENARIOS.toml` prints the ID,
//! version and title of every scenario, tab-separated, and `synthetic only: REASON` after them
//! for a scenario the bench cannot play (its `bench` key);
//! `cargo run -p scope-file --example gen_scenario -- --traffic SCENARIOS.toml DIR [ID...]` makes a
//! folder `DIR/ID` with `version`, `table.bin`, `port-A.traffic.pcapng` and `port-B.traffic.pcapng`
//! (what goes out of the port joined to the recording port A, and B) for each ID, and prints the
//! frames per network. Without an ID it takes every scenario the bench can play and prints
//! `skipped, synthetic only: ID: REASON` for the others. An ID the bench cannot play, an unknown one
//! and a folder that exists are refused, and then nothing is written.
//!
//! A wrong argument list exits with 2, an error of the file or a scenario, and a refusal, with 1.

use std::ffi::OsString;
use std::fmt::{Display, Write as _};
use std::path::Path;
use std::process::ExitCode;

use scope_core::frame::Net;
use scope_file::scenario;
use scope_file::traffic::sha256;

#[path = "../tests/common/recording.rs"]
mod recording;

use recording::Recorded;

const USAGE: &str = "usage: gen_scenario SCENARIOS.toml ID OUT_DIR | gen_scenario --list \
                     SCENARIOS.toml | gen_scenario --traffic SCENARIOS.toml DIR [ID...]";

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
        [flag, file, dir, ids @ ..] if flag == "--traffic" => {
            traffic(Path::new(file), Path::new(dir), ids)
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

/// Makes a folder `ID` in `dir` for each scenario `ids` of `file`, or without `ids` for each one that
/// the bench can play: its version, its table and what goes out of the ports A and B. Returns the frame
/// counts per network, and the scenarios left out with their reason.
fn traffic(file: &Path, dir: &Path, ids: &[OsString]) -> Result<String, Failure> {
    let fail = |err: &dyn Display| Failure::Error(err.to_string());
    let bytes = std::fs::read(file).map_err(|err| fail(&format!("{}: {err}", file.display())))?;
    let sum = sha256(&bytes);
    let mut es = scenario::load(file).map_err(|err| fail(&err))?;
    if let Some(id) = ids.iter().find(|&id| es.iter().all(|e| *id != *e.id)) {
        let (file, id) = (file.display(), id.to_string_lossy());
        return Err(fail(&format!("{file}: no scenario {id}")));
    }
    es.retain(|e| ids.is_empty() || ids.iter().any(|id| *id == *e.id));

    // all is made before the first folder, so whatever is refused leaves none
    let mut text = String::new();
    let mut folders = Vec::new();
    for e in &es {
        let (id, version) = (&e.id, e.version);
        match &e.bench {
            Some(why) if ids.is_empty() => {
                let _ = writeln!(text, "skipped, synthetic only: {id}: {why}");
                continue;
            }
            Some(why) => {
                let why =
                    format!("{id} v{version}: synthetic only, the bench cannot play it: {why}");
                return Err(fail(&why));
            }
            None => {}
        }
        let folder = dir.join(id);
        if folder.symlink_metadata().is_ok() {
            return Err(fail(&format!("{}: exists already", folder.display())));
        }
        let of_scenario = |err: &dyn Display| fail(&format!("{id}: {err}"));
        let f = e.scenario.frames().map_err(|err| of_scenario(&err))?;
        let ports = scenario::port_traffic(e, &f, sum).map_err(|err| of_scenario(&err))?;
        let [a, b] = [Net::A, Net::B].map(|net| f.planned.iter().filter(|p| p.net == net).count());
        let _ = writeln!(text, "{id} v{version}: A {a} frames, B {b} frames");
        folders.push((folder, version, f.table, ports));
    }
    for (folder, version, table, [a, b]) in folders {
        let at = |path: &Path, err| fail(&format!("{}: {err}", path.display()));
        std::fs::create_dir_all(&folder).map_err(|err| at(&folder, err))?;
        for (name, bytes) in [
            ("version", format!("{version}\n").into_bytes()),
            ("table.bin", table),
            ("port-A.traffic.pcapng", a),
            ("port-B.traffic.pcapng", b),
        ] {
            let path = folder.join(name);
            std::fs::write(&path, bytes).map_err(|err| at(&path, err))?;
        }
    }
    Ok(text)
}

/// Writes the files of scenario `id` of `file` into `out`; returns its frame counts.
fn generate(file: &Path, id: &str, out: &Path) -> Result<String, Failure> {
    let fail = |err: &dyn Display| Failure::Error(format!("{id}: {err}"));
    let e = entry(file, id)?;
    let f = e.scenario.frames().map_err(|err| fail(&err))?;
    let recorded = Recorded {
        swap_ports: e.swap_ports,
        ..Recorded::new(f.planned.iter().collect(), &f.table, f.speed_mbps)
    };
    // whatever is refused is refused before anything is written, so such an error leaves no file
    let recorded = recorded.files(id).map_err(|err| fail(&err))?;
    recorded.check(out).map_err(|err| fail(&err))?;
    let [a, b] = scenario::write_files(out, &e, &f).map_err(|err| fail(&err))?;
    recorded.write(out).map_err(|err| fail(&err))?;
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

    /// A file with the one scenario `X-1`.
    fn scenario_file(periods: u32, faults: &str) -> String {
        format!(
            "[[scenario]]\nid = \"X-1\"\nversion = 1\ntitle = \"t\"\nclause = \"c\"\n\
             es_counter = \"e\"\ntable = \"synth:tx_100_ab\"\nperiods = {periods}\nfaults = [{faults}]\n"
        )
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
            &["--traffic"],
            &["--traffic", "a"],
        ] {
            let f = run(&args(a)).unwrap_err();
            assert_eq!((&f, f.code()), (&Failure::Usage, 2), "{a:?}");
        }
    }

    #[test]
    fn list_prints_every_scenario() {
        let text = run(&args(&["--list", &catalogue()])).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 50);
        assert!(lines[1].starts_with("FS-02\tv1\t"), "{}", lines[1]);
        assert_eq!(lines[1].split('\t').count(), 3, "{}", lines[1]);
        let fs25: Vec<&str> = lines[24].split('\t').collect();
        assert_eq!(fs25[..2], ["FS-25", "v3"], "{}", lines[24]);
        assert_eq!(fs25.len(), 4, "{}", lines[24]);
        assert!(fs25[3].starts_with("synthetic only: "), "{}", lines[24]);
    }

    /// The names in the folder `dir`, sorted.
    fn names(dir: &Path) -> Vec<OsString> {
        let files = std::fs::read_dir(dir).unwrap();
        let mut names: Vec<_> = files.map(|f| f.unwrap().file_name()).collect();
        names.sort();
        names
    }

    #[test]
    fn traffic_makes_a_folder_for_every_scenario_the_bench_can_play() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let a = args(&["--traffic", &catalogue(), &out.display().to_string()]);
        let text = run(&a).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 50);
        assert_eq!(lines[1], "FS-02 v1: A 224 frames, B 223 frames");
        let skipped = "skipped, synthetic only: FS-25: the I210 pads";
        assert!(lines[24].starts_with(skipped), "{}", lines[24]);

        let folders = names(&out);
        assert_eq!(folders.len(), 49);
        assert!(!folders.contains(&"FS-25".into()));
        let folder = out.join("FS-13");
        let [port_a, port_b] = ["port-A.traffic.pcapng", "port-B.traffic.pcapng"];
        assert_eq!(names(&folder), [port_a, port_b, "table.bin", "version"]);
        let read = |name: &str| std::fs::read(folder.join(name)).unwrap();
        assert_eq!(read("version"), b"2\n");
        let e = entry(Path::new(&catalogue()), "FS-13").unwrap();
        let f = e.scenario.frames().unwrap();
        assert_eq!(read("table.bin"), f.table);
        let sum = sha256(&std::fs::read(catalogue()).unwrap());
        let ports = scenario::port_traffic(&e, &f, sum).unwrap();
        assert!([read(port_a), read(port_b)] == ports, "other traffic");
    }

    /// The scenarios named before the one that is refused get no folder either.
    #[test]
    fn traffic_refuses_before_it_writes() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().display().to_string();
        let file = catalogue();
        let traffic = |ids: &[&str]| run(&args(&[&["--traffic", &file, &out], ids].concat()));
        std::fs::create_dir(dir.path().join("FS-03")).unwrap();
        for (ids, why) in [
            (&["FS-02", "FS-25"][..], "FS-25 v3: synthetic only"),
            (&["FS-02", "FS-99"], "no scenario FS-99"),
            (&["FS-02", "FS-03"], "FS-03: exists already"),
            (&[], "FS-03: exists already"),
        ] {
            let f = traffic(ids).unwrap_err();
            assert_eq!(f.code(), 1);
            let Failure::Error(m) = f else {
                panic!("{f:?}")
            };
            assert!(m.contains(why), "{m}");
            assert_eq!(names(dir.path()), ["FS-03"], "{ids:?}");
        }
        traffic(&["FS-02"]).unwrap();
        assert_eq!(names(dir.path()), ["FS-02", "FS-03"]);
    }

    #[test]
    fn generate_writes_the_schedules_and_the_capture() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let text = run(&args(&[&catalogue(), "FS-02", &out.display().to_string()])).unwrap();
        assert!(
            text.starts_with("FS-02 v1: A 224 frames, B 223 frames -> "),
            "{text}"
        );
        let files = std::fs::read_dir(&out).unwrap();
        let mut names: Vec<_> = files.map(|f| f.unwrap().file_name()).collect();
        names.sort();
        assert_eq!(
            names,
            [
                "FS-02-A.pcapng",
                "FS-02-B.pcapng",
                "FS-02.A.sch",
                "FS-02.B.sch",
                "FS-02.capture.json",
                "FS-02.table.bin",
            ]
        );
        let run = scope_file::open(&out.join("FS-02-B.pcapng")).unwrap();
        let frames: Vec<usize> = run.channels.iter().map(|c| c.frames.len()).collect();
        assert_eq!(frames, [224, 223]);
    }

    #[test]
    fn a_network_without_a_frame_gets_its_schedule_and_no_recording() {
        let dir = tempfile::tempdir().unwrap();
        let (file, out) = (dir.path().join("s.toml"), dir.path().join("out"));
        let only_a = |vl| format!(r#"{{ kind = "vl_networks", vl = {vl}, networks = "A" }}"#);
        let faults = [17, 18, 19].map(only_a).join(", ");
        std::fs::write(&file, scenario_file(1, &faults)).unwrap();
        let [file, dir] = [&file, &out].map(|p| p.display().to_string());
        let text = run(&args(&[&file, "X-1", &dir])).unwrap();
        assert!(
            text.starts_with("X-1 v1: A 56 frames, B 0 frames -> "),
            "{text}"
        );
        let has = |name: &str| out.join(name).exists();
        for name in ["X-1-A.pcapng", "X-1.table.bin", "X-1.capture.json"] {
            assert!(has(name), "{name}");
        }
        assert!(!has("X-1-B.pcapng"));
        // the header alone
        assert_eq!(std::fs::read(out.join("X-1.B.sch")).unwrap().len(), 12);
    }

    /// It would open as part of the new capture. No file of the folder is changed.
    #[test]
    fn an_older_recording_of_a_network_without_a_frame_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (file, out) = (dir.path().join("s.toml"), dir.path().join("out"));
        let write = |networks: &str| {
            let only =
                |vl| format!(r#"{{ kind = "vl_networks", vl = {vl}, networks = "{networks}" }}"#);
            let faults = [17, 18, 19].map(only).join(", ");
            std::fs::write(&file, scenario_file(1, &faults)).unwrap();
            let [file, out] = [&file, &out].map(|p| p.display().to_string());
            run(&args(&[&file, "X-1", &out]))
        };
        let files = || {
            let names = std::fs::read_dir(&out).unwrap().map(|f| f.unwrap().path());
            let mut files: Vec<_> = names.map(|p| (std::fs::read(&p).unwrap(), p)).collect();
            files.sort();
            files
        };
        write("AB").unwrap();
        let before = files();
        for (networks, old) in [("A", "X-1-B.pcapng"), ("B", "X-1-A.pcapng")] {
            let Failure::Error(m) = write(networks).unwrap_err() else {
                panic!("no error of the files")
            };
            assert!(m.contains(old) && m.contains("an older recording"), "{m}");
            assert!(files() == before, "{networks}: a file was changed");
        }
        // both have their new recording
        write("AB").unwrap();
        // one that its recorder left as failed would be opened too
        std::fs::remove_file(out.join("X-1-A.pcapng")).unwrap();
        let failed = out.join("X-1-B.pcapng.failed");
        std::fs::rename(out.join("X-1-B.pcapng"), &failed).unwrap();
        write("A").unwrap_err();
        std::fs::remove_file(failed).unwrap();
        write("A").unwrap();
    }

    #[test]
    fn a_frame_that_a_file_cannot_hold_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let (file, out) = (dir.path().join("s.toml"), dir.path().join("out"));
        // the last frame of the one period
        let last = r#"net = "A", vl = 19, nth = 31"#;
        let length = |len| format!(r#"{{ kind = "length", {last}, len = {len} }}"#);
        for (faults, why) in [
            (
                format!(r#"{{ kind = "shift", {last}, ns = 9_000_000_000_000_000_000 }}"#),
                "frame at 90000",
            ),
            (length(3000), "frame of 3000 bytes"),
            (
                format!(r#"{}, {{ kind = "fcs_bad", {last} }}"#, length(65_535)),
                "frame of 65539 bytes",
            ),
        ] {
            std::fs::write(&file, scenario_file(1, &faults)).unwrap();
            let a = [
                &file.display().to_string(),
                "X-1",
                &out.display().to_string(),
            ];
            let f = run(&args(&a)).unwrap_err();
            let Failure::Error(m) = f else {
                panic!("{f:?}")
            };
            assert!(m.starts_with(&format!("X-1: {why}")), "{m}");
            assert!(!out.exists(), "{why}");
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
            args(&["--traffic", "no-such.toml", &out]),
        ] {
            let f = run(&a).unwrap_err();
            assert!(matches!(f, Failure::Error(_)), "{a:?}");
            assert_eq!(f.code(), 1);
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
