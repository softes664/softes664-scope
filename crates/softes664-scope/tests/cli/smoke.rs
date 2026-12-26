// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `tools/bench-smoke.sh` offline, on a copy of it without the bench's own configuration: ssh is a
//! script that answers `true` and is the fake ssh otherwise, `python3` (the magic packet) only
//! records its arguments, and plain `ssh` fails. No host is contacted and no packet is sent.

use std::os::unix::fs::PermissionsExt;

use super::*;

/// The copy of the script, the programs it meets and the log of their calls.
struct SmokeEnv {
    env: CaptureEnv,
    server: Job,
}

impl SmokeEnv {
    fn new() -> Self {
        Self::on(CaptureEnv::new(), "cap0=nopace")
    }

    /// With the agent of `env`, whose stand-in recorder has the modes `fake`.
    fn on(env: CaptureEnv, fake: &str) -> Self {
        let tools = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools");
        for folder in ["root/tools", "root/bench", "bin", "home/tables"] {
            fs::create_dir_all(env.path(folder)).unwrap();
        }
        for script in ["bench-smoke.sh", "bench-lib.sh", "bench-target.sh"] {
            fs::copy(tools.join(script), env.path("root/tools").join(script)).unwrap();
        }
        fs::write(env.path("calls"), "").unwrap();
        let program = |name: &str, body: &str| {
            let path = env.path("bin").join(name);
            let calls = env.path("calls");
            let text = format!(
                "#!/bin/sh\nprintf '%s\\n' \"{name} $*\" >>'{}'\n{body}\n",
                calls.display()
            );
            fs::write(&path, text).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        };
        program("ssh", "exit 255");
        program("python3", "");
        program(
            "bench-ssh",
            &format!(
                "case \"$*\" in *' true') exit \"${{SSH_TRUE:-0}}\" ;; esac\nexec '{}' \"$@\"",
                CaptureEnv::built("fake_ssh").display()
            ),
        );
        let server = env.serve(fake);
        Self { env, server }
    }

    /// Puts a copy of the `tx_100` table into the agent's table root with the given mtime.
    fn host_table(&self, name: &str, mtime: u64) -> PathBuf {
        let path = self.env.path("home/tables").join(name);
        fs::copy(data().join("tx_100.table.bin"), &path).unwrap();
        let t = std::time::UNIX_EPOCH + Duration::from_secs(mtime);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(t)
            .unwrap();
        path.canonicalize().unwrap()
    }

    /// The script with `args`, its configuration from variables.
    fn script(&self, args: &[&str]) -> std::process::Command {
        let mut bash = std::process::Command::new("bash");
        for (k, v) in self.env.command().get_envs() {
            if let Some(v) = v {
                bash.env(k, v);
            }
        }
        let path = std::env::var("PATH").unwrap();
        bash.arg(self.env.path("root/tools/bench-smoke.sh"))
            .args(args)
            .env("PATH", format!("{}:{path}", self.env.path("bin").display()))
            .env("SCOPE_BIN", env!("CARGO_BIN_EXE_softes664-scope"))
            .env("SCOPE_SSH", self.env.path("bin/bench-ssh"))
            .env("SCOPE_WAKE_WAIT", "1")
            .env("SCOPE_BENCH", "tester@bench.invalid")
            .env("SCOPE_BENCH_WOL", "00:00:5e:00:53:01 192.0.2.255:9")
            .env("SCOPE_CAPTURE_HOST", self.env.ssh());
        bash
    }

    fn run(&self, args: &[&str]) -> Ended {
        Job::spawn(self.script(args)).end()
    }

    /// The calls so far, one per line.
    fn calls(&self) -> String {
        fs::read_to_string(self.env.path("calls")).unwrap()
    }
}

#[test]
fn bench_smoke_captures_with_the_newest_table() {
    let smoke = SmokeEnv::new();
    smoke.host_table("old.table.bin", 1_000_000);
    let new = smoke.host_table("new.table.bin", 2_000_000);
    let r = smoke.run(&[]);
    assert_eq!(r.code, Some(0), "{}\n{}", r.stdout, r.stderr);
    let (out, err) = (&r.stdout, &r.stderr);
    assert!(err.contains(&format!("table {}", new.display())), "{err}");
    let dir = smoke.env.path("user/Documents/softes664-scope/captures");
    let files: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
    let file = files[0].display();
    assert!(err.contains(&format!("bench-smoke: OK: {file}")), "{err}");
    // `info` ran on the fetched file.
    assert!(
        out.contains(&format!("file: {file}\nend system: es-1\n")),
        "{out}"
    );
    // as many as `capture` has fetched, however far the recording came in its time
    let fetched = frame_counts(out)[0];
    assert!(fetched > 0, "{out}");
    let channel = format!("channel A (cap0): {fetched} frames\n");
    assert!(out.contains(&channel), "{out}");
    let left = smoke.env.host_files();
    assert!(left.is_empty(), "{left:?}");

    // The host is woken and answers ssh before the capture's tunnel is opened.
    let calls = smoke.calls();
    let at = |what: &str| {
        calls
            .lines()
            .position(|l| l.contains(what))
            .unwrap_or_else(|| panic!("no {what:?} in {calls}"))
    };
    let woken = at("00:00:5e:00:53:01 192.0.2.255:9");
    let up = at("tester@bench.invalid true");
    assert!(
        woken < up && up < at("-L ") && calls.lines().all(|l| !l.starts_with("ssh ")),
        "{calls}"
    );
    drop(smoke.server);
    smoke.env.assert_no_leftovers();
}

#[test]
fn bench_smoke_with_a_given_host_table() {
    let smoke = SmokeEnv::new();
    let given = smoke.host_table("given.table.bin", 1_000_000);
    let t = given.to_str().unwrap();
    smoke.host_table("newer.table.bin", 2_000_000);
    let r = smoke.run(&["--host-table", t]);
    assert_eq!(r.code, Some(0), "{}\n{}", r.stdout, r.stderr);
    assert!(r.stderr.contains("bench-smoke: OK: "), "{}", r.stderr);
    assert!(!r.stderr.contains("newer.table.bin"), "{}", r.stderr);
    let r = smoke.run(&["--end-system", "nosuch", "--host-table", t]);
    assert_eq!(r.code, Some(1), "{}\n{}", r.stdout, r.stderr);
    assert!(
        r.stderr.contains("no End System nosuch; it has es-1"),
        "{}",
        r.stderr
    );
}

/// Without `--end-system` the script names none, so `capture` takes the only one or asks for it.
#[test]
fn bench_smoke_leaves_the_end_system_to_capture() {
    let env = CaptureEnv::with_two_end_systems();
    let smoke = SmokeEnv::on(env, "cap0=nopace;pa=nopace;pb=nopace");
    smoke.host_table("t.table.bin", 1_000_000);
    let r = smoke.run(&[]);
    assert_eq!(r.code, Some(1), "{}\n{}", r.stdout, r.stderr);
    for said in ["choose one with --end-system", FAILED_CAPTURE] {
        assert!(r.stderr.contains(said), "no {said:?} in {}", r.stderr);
    }
    let r = smoke.run(&["--end-system", "es-2"]);
    assert_eq!(r.code, Some(0), "{}\n{}", r.stdout, r.stderr);
    assert!(r.stdout.contains("\nend system: es-2\n"), "{}", r.stdout);
}

/// What the smoke script prints when the capture fails.
const FAILED_CAPTURE: &str = "bench-smoke: FAILED: capture";

#[test]
fn bench_smoke_stops_when_the_capture_fails() {
    let smoke = SmokeEnv::new();
    // No tables on the "host": the capture fails, `info` never runs.
    let r = smoke.run(&[]);
    assert_eq!(r.code, Some(1), "{}\n{}", r.stdout, r.stderr);
    assert!(r.stderr.contains("lists no tables"), "{}", r.stderr);
    assert!(r.stderr.contains(FAILED_CAPTURE), "{}", r.stderr);
    assert!(!r.stderr.contains("bench-smoke: info"), "{}", r.stderr);
    // A table outside the table roots is refused by the agent.
    let r = smoke.run(&["--host-table", "/etc/hosts"]);
    assert_eq!(r.code, Some(1), "{}\n{}", r.stdout, r.stderr);
    assert!(r.stderr.contains(FAILED_CAPTURE), "{}", r.stderr);
    let left = smoke.env.host_files();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn bench_smoke_takes_its_hosts_from_the_configuration() {
    let smoke = SmokeEnv::new();
    let unconfigured = || {
        let mut cmd = smoke.script(&[]);
        for var in ["SCOPE_BENCH", "SCOPE_BENCH_WOL", "SCOPE_CAPTURE_HOST"] {
            cmd.env_remove(var);
        }
        cmd
    };
    let config = smoke.env.path("root/bench/bench.toml");
    let hosts =
        "target = \"file@bench.invalid\"\nbench_wol = \"00:00:5e:00:53:09 192.0.2.255:9\"\n";
    fs::write(&config, hosts).unwrap();
    let r = Job::spawn(unconfigured()).end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    for name in ["SCOPE_CAPTURE_HOST", "capture_host", "bench/bench.toml"] {
        assert!(r.stderr.contains(name), "no {name:?} in {}", r.stderr);
    }
    assert_eq!(smoke.calls(), "");

    smoke.host_table("t.table.bin", 1_000_000);
    let capture_host = format!("{hosts}capture_host = \"{}\"\n", smoke.env.ssh());
    fs::write(&config, capture_host).unwrap();
    let r = Job::spawn(unconfigured()).end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    let calls = smoke.calls();
    for value in ["00:00:5e:00:53:09 ", "file@bench.invalid true"] {
        assert!(calls.contains(value), "no {value:?} in {calls}");
    }
}

#[test]
fn bench_smoke_gives_up_on_a_host_that_stays_down() {
    let smoke = SmokeEnv::new();
    let mut cmd = smoke.script(&[]);
    cmd.env("SSH_TRUE", "255");
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(r.stderr.contains("does not answer ssh"), "{}", r.stderr);
    assert!(!smoke.calls().contains("-L "), "{}", smoke.calls());
}

#[test]
fn bench_smoke_refuses_unknown_arguments() {
    let smoke = SmokeEnv::new();
    for args in [
        &["--bogus", "cap0"][..],
        &["--host-table"],
        &["--end-system"],
        &["--port", "cap0"],
    ] {
        let r = smoke.run(args);
        assert_eq!(r.code, Some(2), "{args:?}: {}", r.stderr);
        assert!(r.stderr.contains("usage"), "{args:?}: {}", r.stderr);
    }
    assert_eq!(smoke.calls(), "");
}
