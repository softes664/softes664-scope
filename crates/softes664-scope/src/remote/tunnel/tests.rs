// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::os::unix::fs::PermissionsExt;

use super::super::address::Address;
use super::*;

fn target(text: &str) -> SshTarget {
    match Address::parse(text) {
        Ok(Address::Ssh(target)) => target,
        other => panic!("{other:?}"),
    }
}

/// `sh -c script` in place of ssh, whose arguments it gets as `$@`.
fn scripted(script: &'static str, temp: &Path) -> Ssh {
    Ssh {
        command: Box::new(move || {
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", script, "ssh"]);
            cmd
        }),
        temp: temp.into(),
        wait: Duration::from_secs(10),
    }
}

const ALIVE: Duration = Duration::from_secs(15);

/// The options for the ssh that gave the `ssh -G` output `text`.
fn options_for(text: &str) -> Vec<String> {
    let foreground = can_fork(text).then(|| FOREGROUND.to_owned());
    options(ALIVE).into_iter().chain(foreground).collect()
}

/// The failure of a tunnel with `ssh`, which leaves no private folder.
fn failure(ssh: &Ssh, cancel: &AtomicBool) -> Error {
    let err = Tunnel::open(ssh, &target("ssh://bench"), ALIVE, cancel)
        .err()
        .expect("refused");
    let left: Vec<_> = fs::read_dir(&ssh.temp).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
    err
}

#[test]
fn the_arguments_are_the_documented_ones() {
    let args = arguments(
        &options_for("host bench\nforkafterauthentication yes\n"),
        &target("ssh://me@bench:2222/tmp/a.sock"),
        "/t/s.sock",
    );
    assert_eq!(
        args.join(" "),
        "-N -o ExitOnForwardFailure=yes -o BatchMode=yes -o ConnectTimeout=10 \
         -o ServerAliveCountMax=3 -o ControlMaster=no \
         -o ControlPath=none -o Tunnel=no -o PermitLocalCommand=no -o ForwardAgent=no \
         -o ForwardX11=no -o ServerAliveInterval=15 -o ForkAfterAuthentication=no -p 2222 -L /t/s.sock:/tmp/a.sock me@bench"
    );
    let args = arguments(
        &options_for("host bench\n"),
        &target("ssh://bench"),
        "/t/s.sock",
    );
    assert!(
        args.ends_with(&[
            "ServerAliveInterval=15".into(),
            "-L".into(),
            "/t/s.sock:/run/softes664-scope/agent.sock".into(),
            "bench".into(),
        ]),
        "{args:?}"
    );
}

/// What the configuration of a host says cannot take the tunnel out of our hands, and what a login
/// needs stays. The real `ssh -G` reads a configuration of the test and does not connect.
#[test]
fn the_options_win_over_the_configuration() {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("ssh_config");
    // An older ssh does not know the settings of `IgnoreUnknown`.
    let text = "IgnoreUnknown ForkAfterAuthentication,SessionType\nHost bench\n\
        ForkAfterAuthentication yes\nSessionType subsystem\nTunnel yes\n\
        PermitLocalCommand yes\nLocalCommand touch x\nForwardAgent yes\nForwardX11 yes\n\
        ExitOnForwardFailure no\nBatchMode no\n\
        ControlMaster auto\nControlPath /t/%C\nControlPersist yes\n\
        User me\nPort 2222\nIdentityFile /t/key\nProxyJump jump\n";
    fs::write(&config, text).unwrap();
    let ssh_g = |args: Vec<String>| {
        let mut cmd = Command::new("ssh");
        cmd.arg("-F").arg(&config).arg("-G").args(args);
        let out = cmd.stdin(Stdio::null()).output()?;
        io::Result::Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let Ok(plain) = ssh_g(vec!["bench".into()]) else {
        eprintln!("skipped: this machine has no ssh");
        return;
    };
    let options = options_for(&plain);
    let got = ssh_g(arguments(&options, &target("ssh://bench"), "/t/s.sock")).unwrap();
    let mut want = vec![
        "tunnel false",
        "permitlocalcommand no",
        "forwardagent no",
        "forwardx11 no",
        "exitonforwardfailure yes",
        "batchmode yes",
        "controlmaster false",
        "user me",
        "port 2222",
        "identityfile /t/key",
        "proxyjump jump",
        "localforward /t/s.sock /run/softes664-scope/agent.sock",
    ];
    if options.iter().any(|o| o == FOREGROUND) {
        want.extend(["forkafterauthentication no", "sessiontype none"]);
    }
    let missing: Vec<_> = want
        .iter()
        .filter(|w| !got.lines().any(|line| line == **w))
        .collect();
    assert!(missing.is_empty(), "{missing:?} not in\n{got}");
    assert!(!got.contains("\ncontrolpath "), "{got}");
}

#[test]
fn a_configuration_with_a_forward_is_found() {
    let plain = "host bench\nclearallforwardings no\nexitonforwardfailure no\nforwardagent no\n\
                 forwardx11 no\n";
    assert_eq!(forward_in(plain), None);
    for line in [
        "localforward 8080 [127.0.0.1]:80",
        "remoteforward 9 [127.0.0.1]:9",
        "dynamicforward 1080",
        "clearallforwardings yes",
    ] {
        assert_eq!(forward_in(&format!("{plain}{line}\n")), Some(line));
    }
}

#[test]
fn the_private_folder_is_the_users_own_and_goes_away() {
    let temp = tempfile::tempdir().unwrap();
    let folder = PrivateFolder::make(temp.path()).unwrap();
    let mode = fs::metadata(&folder.0).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    let path = folder.0.clone();
    fs::write(path.join("s.sock"), b"").unwrap();
    let other = PrivateFolder::make(temp.path()).unwrap();
    assert_ne!(other.0, path);
    drop(folder);
    assert!(!path.exists() && other.0.exists());
}

#[test]
fn a_temp_folder_that_ssh_would_misread_is_refused() {
    let temp = tempfile::tempdir().unwrap();
    let odd = temp.path().join("a:b");
    fs::create_dir(&odd).unwrap();
    let err = failure(&scripted("exit 0", &odd), &AtomicBool::new(false));
    assert!(err.to_string().contains("temp folder"), "{err}");
}

#[test]
fn a_failing_look_at_the_configuration_shows_its_stderr() {
    let temp = tempfile::tempdir().unwrap();
    let ssh = scripted(
        "echo 'Bad configuration option: x' >&2; exit 255",
        temp.path(),
    );
    let err = failure(&ssh, &AtomicBool::new(false)).to_string();
    for part in ["ssh://bench", "ssh -G", "Bad configuration option: x"] {
        assert!(err.contains(part), "no {part:?} in {err}");
    }
}

/// An ssh that hangs at `-G`, and one that hangs at the login.
const HANGING: [&str; 2] = [
    "echo slow >&2; exec sleep 30",
    "[ \"$1\" = -G ] && exit 0; echo slow >&2; exec sleep 30",
];

#[test]
fn a_hanging_ssh_is_given_up() {
    let temp = tempfile::tempdir().unwrap();
    for script in HANGING {
        let ssh = Ssh {
            wait: Duration::from_secs(1),
            ..scripted(script, temp.path())
        };
        let t0 = Instant::now();
        let err = failure(&ssh, &AtomicBool::new(false));
        assert!(matches!(err, Error::Unreachable { .. }), "{err}");
        assert!(err.to_string().contains("slow"), "{err}");
        assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    }
}

#[test]
fn cancel_ends_the_wait_for_ssh() {
    let temp = tempfile::tempdir().unwrap();
    for script in HANGING {
        let cancel = AtomicBool::new(false);
        let t0 = Instant::now();
        thread::scope(|s| {
            s.spawn(|| {
                thread::sleep(Duration::from_millis(300));
                cancel.store(true, Ordering::SeqCst);
            });
            assert_eq!(
                failure(&scripted(script, temp.path()), &cancel),
                Error::Aborted
            );
        });
        assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    }
}

/// What an ssh that ended has left running in its process group (a `ProxyCommand`) ends with the
/// tunnel, also when it ignores SIGTERM.
#[test]
#[expect(
    unsafe_code,
    reason = "libc FFI (kill), each block with its SAFETY comment"
)]
fn what_ssh_left_running_ends_with_the_tunnel() {
    let temp = tempfile::tempdir().unwrap();
    let ssh = scripted(
        "[ \"$1\" = -G ] && exit 0; trap '' TERM HUP; sleep 30 2>/dev/null & \
         echo \"left $!\" >&2; exit 255",
        temp.path(),
    );
    let err = failure(&ssh, &AtomicBool::new(false)).to_string();
    let (_, pid) = err.split_once("left ").expect(&err);
    let pid: libc::pid_t = pid.trim().parse().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    // SAFETY: kill(2) with signal 0 only checks whether `pid` exists.
    while unsafe { libc::kill(pid, 0) } == 0 {
        if Instant::now() > deadline {
            // SAFETY: the sleep this test started.
            unsafe { libc::kill(pid, libc::SIGKILL) };
            panic!("the leftover child {pid} of ssh still runs");
        }
        thread::sleep(POLL);
    }
}

#[test]
fn the_ssh_program_is_ssh_or_the_one_named() {
    assert_eq!(ssh_program(None), OsString::from("ssh"));
    assert_eq!(ssh_program(Some("".into())), OsString::from("ssh"));
    assert_eq!(ssh_program(Some("/f".into())), OsString::from("/f"));
}
