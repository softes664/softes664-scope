// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Stand-in for ssh in the client tests (`SCOPE_SSH`): it contacts no host.
//!
//! Takes the options that scope gives ssh (`-G`, `-N`, `-o`, `-p`, `-L`) and refuses others.
//! With `-G` it prints a configuration without forwards. With `-N -L A:B` it listens on the unix
//! socket `A` and joins every connection to the unix socket `B` on this machine, whatever the
//! host; like ssh it leaves `A` behind when it is killed. It ends when its parent has ended.
//!
//! `SCOPE_FAKE_SSH` changes the tunnel:
//!
//! - `fail=MSG`: prints `MSG` and exits 255, as after a failed login;
//! - `nobind`: accepts on `A`, but fails to open `B`, as when no agent listens there;
//! - `old`: does not know the option `ForkAfterAuthentication`, as before OpenSSH 8.7;
//! - `fork`: the host's configuration has `ForkAfterAuthentication yes`. Unless the option is
//!   overridden, the tunnel ends at once with exit code 0, as the process that was started does
//!   when ssh goes on in the background (the fake leaves none there).

use std::io;
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::parent_id;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

/// The option that the modes `old` and `fork` are about, as ssh prints it.
const FORK: &str = "forkafterauthentication";

/// How often the fake looks whether its parent still runs.
const PARENT_CHECK: Duration = Duration::from_millis(200);

#[derive(Debug, Default)]
struct Args {
    print_config: bool,
    no_command: bool,
    port: Option<String>,
    forward: Option<String>,
    /// The value of the option [`FORK`].
    fork: Option<String>,
    host: Option<String>,
}

fn parse(mut argv: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut args = Args::default();
    while let Some(arg) = argv.next() {
        let mut value = || argv.next().ok_or(format!("option {arg} needs a value"));
        match arg.as_str() {
            "-G" => args.print_config = true,
            "-N" => args.no_command = true,
            "-o" => {
                let option = value()?;
                let (key, value) = option.split_once('=').ok_or("no `=` in -o")?;
                if key.eq_ignore_ascii_case(FORK) {
                    args.fork.get_or_insert(value.into());
                }
            }
            "-p" => args.port = Some(value()?),
            "-L" => args.forward = Some(value()?),
            _ if arg.starts_with('-') => return Err(format!("unknown option {arg}")),
            _ if args.host.is_some() => return Err(format!("a remote command: {arg}")),
            _ => args.host = Some(arg),
        }
    }
    Ok(args)
}

fn run() -> Result<(), String> {
    let args = parse(std::env::args().skip(1))?;
    let host = args.host.ok_or("no host")?;
    let mode = std::env::var("SCOPE_FAKE_SSH").unwrap_or_default();
    if mode == "old" && args.fork.is_some() {
        return Err(format!(
            "command-line: line 0: Bad configuration option: {FORK}"
        ));
    }
    let configured = if mode == "fork" { "yes" } else { "no" };
    let fork = args.fork.as_deref().unwrap_or(configured);
    if args.print_config {
        let port = args.port.as_deref().unwrap_or("22");
        println!("host {host}\nport {port}\nclearallforwardings no\nexitonforwardfailure no");
        if mode != "old" {
            println!("{FORK} {fork}");
        }
        return Ok(());
    }
    if fork == "yes" {
        return Ok(());
    }
    if let Some(msg) = mode.strip_prefix("fail=") {
        return Err(msg.into());
    }
    let forward = args.forward.filter(|_| args.no_command).ok_or("no -N -L")?;
    let (local, remote) = forward.split_once(':').ok_or("no `:` in -L")?;
    let listener = UnixListener::bind(local).map_err(|e| format!("{local}: {e}"))?;
    let parent = parent_id();
    thread::spawn(move || {
        while parent_id() == parent {
            thread::sleep(PARENT_CHECK);
        }
        std::process::exit(255);
    });
    for stream in listener.incoming() {
        let stream = stream.map_err(|e| format!("accept: {e}"))?;
        let opened = if mode == "nobind" {
            Err("No such file or directory".into())
        } else {
            UnixStream::connect(remote).map_err(|e| e.to_string())
        };
        // Like ssh, the message first, then the end of the connection.
        match opened {
            Ok(agent) => join(stream, agent).map_err(|e| format!("join: {e}"))?,
            Err(e) => {
                eprintln!("channel 2: open failed: connect failed: {e}");
                drop(stream);
            }
        }
    }
    Ok(())
}

/// Copies both ways between `a` and `b` on two threads, each passing on the end of its side.
fn join(a: UnixStream, b: UnixStream) -> io::Result<()> {
    for (mut from, mut to) in [(a.try_clone()?, b.try_clone()?), (b, a)] {
        thread::spawn(move || {
            let _ = io::copy(&mut from, &mut to);
            let _ = to.shutdown(Shutdown::Write);
        });
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(255)
        }
    }
}
