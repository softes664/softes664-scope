// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The address of an agent: its unix socket on this machine, or on another one through ssh.

use std::fmt;
use std::net::Ipv6Addr;
use std::path::{Path, PathBuf};

/// The agent's socket when neither its configuration file nor an address names one.
pub const DEFAULT_SOCKET: &str = "/run/softes664-scope/agent.sock";

/// Size of a unix socket address's path field: a path must be shorter, its last byte is the NUL.
pub const SOCKET_PATH_LIMIT: usize =
    size_of::<libc::sockaddr_un>() - std::mem::offset_of!(libc::sockaddr_un, sun_path);

/// Where an agent listens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Address {
    /// `unix://<path>`: a socket on this machine.
    Unix(PathBuf),
    /// `ssh://[user@]host[:port][<path>]`: a socket on a machine that ssh reaches.
    Ssh(SshTarget),
}

/// The machine and the socket of an `ssh://` address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshTarget {
    user: Option<String>,
    /// A name, an alias of the user's ssh configuration or an IP address (no brackets).
    host: String,
    port: Option<u16>,
    /// The agent's socket on that machine.
    pub socket: String,
}

impl Address {
    /// Parses `unix:///path/agent.sock` or `ssh://[user@]host[:port][/path/agent.sock]`.
    ///
    /// # Errors
    /// Why `text` is not an address.
    pub fn parse(text: &str) -> Result<Self, String> {
        if let Some(path) = text.strip_prefix("unix://") {
            check_socket_path(path)?;
            Ok(Self::Unix(path.into()))
        } else if let Some(rest) = text.strip_prefix("ssh://") {
            SshTarget::parse(rest).map(Self::Ssh)
        } else {
            Err(format!(
                "{text:?} is not an address: use unix:///path/agent.sock or \
                 ssh://[user@]host[:port][/path/agent.sock]"
            ))
        }
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unix(path) => write!(f, "unix://{}", path.display()),
            Self::Ssh(target) => target.fmt(f),
        }
    }
}

impl SshTarget {
    /// Parses what follows `ssh://`.
    fn parse(text: &str) -> Result<Self, String> {
        let (login, socket) = match text.find('/') {
            Some(at) => text.split_at(at),
            None => (text, DEFAULT_SOCKET),
        };
        if login.contains(|c: char| c.is_whitespace() || c.is_control()) {
            return Err(format!("the host {login:?} holds a space"));
        }
        let (user, host) = match login.rsplit_once('@') {
            Some((user, host)) => (Some(user), host),
            None => (None, login),
        };
        // ssh would take `-x@host` and `-x` for options.
        if user.is_some_and(|u| u.is_empty() || u.starts_with('-')) {
            return Err(format!(
                "the user in {login:?} is empty or starts with a `-`"
            ));
        }
        let (host, port) = split_port(host)?;
        if host.is_empty() {
            return Err("the address names no host".into());
        }
        if host.starts_with('-') {
            return Err(format!("the host {host:?} starts with a `-`"));
        }
        check_forwarded_path(socket)?;
        Ok(Self {
            user: user.map(Into::into),
            host: host.into(),
            port,
            socket: socket.into(),
        })
    }

    /// The ssh arguments that name the machine: `[-p PORT] [user@]host`.
    #[must_use]
    pub fn login_args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(port) = self.port {
            args.extend(["-p".into(), port.to_string()]);
        }
        args.push(match &self.user {
            Some(user) => format!("{user}@{}", self.host),
            None => self.host.clone(),
        });
        args
    }
}

/// The address, without the path when it is the default socket.
impl fmt::Display for SshTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ssh://")?;
        if let Some(user) = &self.user {
            write!(f, "{user}@")?;
        }
        if self.host.contains(':') {
            write!(f, "[{}]", self.host)?;
        } else {
            f.write_str(&self.host)?;
        }
        if let Some(port) = self.port {
            write!(f, ":{port}")?;
        }
        if self.socket != DEFAULT_SOCKET {
            f.write_str(&self.socket)?;
        }
        Ok(())
    }
}

/// Splits `host[:port]`, the host without the brackets of an IPv6 address.
fn split_port(text: &str) -> Result<(&str, Option<u16>), String> {
    let (host, port) = if let Some(rest) = text.strip_prefix('[') {
        let (host, after) = rest
            .split_once(']')
            .ok_or_else(|| format!("no `]` after the host in {text:?}"))?;
        let address = host
            .split_once('%')
            .map_or(host, |(address, _zone)| address);
        if address.parse::<Ipv6Addr>().is_err() {
            return Err(format!("[{host}] is not an IPv6 address"));
        }
        match after.strip_prefix(':') {
            Some(port) => (host, Some(port)),
            None if after.is_empty() => (host, None),
            None => return Err(format!("{after:?} after the host is not a port")),
        }
    } else {
        match text.split_once(':') {
            Some((_, port)) if port.contains(':') => {
                return Err(format!("an IPv6 host stands in brackets: [{text}]"));
            }
            Some((host, port)) => (host, Some(port)),
            None => (text, None),
        }
    };
    let Some(port) = port else {
        return Ok((host, None));
    };
    match port.parse() {
        Ok(n) if n > 0 && !port.starts_with('+') => Ok((host, Some(n))),
        _ => Err(format!("{port:?} is not a port (1 to 65535)")),
    }
}

/// Checks that a socket can be bound or reached at `path`, as far as its length goes.
///
/// # Errors
/// The path is too long for this system; the message names the limit.
pub fn check_socket_length(path: &Path) -> Result<(), String> {
    let len = path.as_os_str().len();
    if len < SOCKET_PATH_LIMIT {
        return Ok(());
    }
    Err(format!(
        "the path has {len} bytes; this system allows {}",
        SOCKET_PATH_LIMIT - 1
    ))
}

/// Checks the socket path of an address.
fn check_socket_path(path: &str) -> Result<(), String> {
    let why = if !path.starts_with('/') {
        "is not absolute"
    } else if path.ends_with('/') {
        "names a folder, not a socket"
    } else if path.contains(':') {
        "holds a `:`, where ssh would split it"
    } else if path.contains(char::is_control) {
        "holds a control character"
    } else {
        return check_socket_length(Path::new(path)).map_err(|e| format!("socket path: {e}"));
    };
    Err(format!("the socket path {path:?} {why}"))
}

/// Checks a socket path, of either end, for ssh's `-L` argument: in it ssh expands `%` and `$`
/// and drops a `\`.
///
/// # Errors
/// The path is not a socket path, or ssh would change it.
pub fn check_forwarded_path(path: &str) -> Result<(), String> {
    check_socket_path(path)?;
    match path.chars().find(|c| ['%', '$', '\\'].contains(c)) {
        Some(c) => Err(format!(
            "the socket path {path:?} holds a `{c}`, which ssh would change"
        )),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ssh(user: Option<&str>, host: &str, port: Option<u16>, socket: &str) -> Address {
        Address::Ssh(SshTarget {
            user: user.map(Into::into),
            host: host.into(),
            port,
            socket: socket.into(),
        })
    }

    #[test]
    fn every_form_parses_and_prints_itself() {
        for (text, want) in [
            (
                "unix:///run/a b/agent.sock",
                Address::Unix("/run/a b/agent.sock".into()),
            ),
            ("ssh://bench", ssh(None, "bench", None, DEFAULT_SOCKET)),
            (
                "ssh://me@bench:2222/tmp/a.sock",
                ssh(Some("me"), "bench", Some(2222), "/tmp/a.sock"),
            ),
            ("ssh://bench/a.sock", ssh(None, "bench", None, "/a.sock")),
            (
                "ssh://me@corp@bench",
                ssh(Some("me@corp"), "bench", None, DEFAULT_SOCKET),
            ),
            (
                "ssh://[fd00::1]",
                ssh(None, "fd00::1", None, DEFAULT_SOCKET),
            ),
            (
                "ssh://me@[fe80::1%eth0]:22/a.sock",
                ssh(Some("me"), "fe80::1%eth0", Some(22), "/a.sock"),
            ),
        ] {
            assert_eq!(Address::parse(text).as_ref(), Ok(&want), "{text}");
            assert_eq!(want.to_string(), text);
        }
    }

    #[test]
    fn every_refusal_gives_its_reason() {
        for (text, why) in [
            ("", "not an address"),
            ("bench", "not an address"),
            ("/run/agent.sock", "not an address"),
            ("tcp://bench:1", "not an address"),
            ("unix://", "not absolute"),
            ("unix://run/agent.sock", "not absolute"),
            ("unix:///run/", "folder"),
            ("unix:///run/a:b.sock", "`:`"),
            ("unix:///run/a\0b", "control"),
            ("ssh://", "no host"),
            ("ssh:///a.sock", "no host"),
            ("ssh://me@", "no host"),
            ("ssh://-oProxyCommand=x", "starts with a `-`"),
            ("ssh://me@-x", "starts with a `-`"),
            ("ssh://-x@bench", "user"),
            ("ssh://@bench", "user"),
            ("ssh://be nch", "space"),
            ("ssh://bench:", "port"),
            ("ssh://bench:0", "port"),
            ("ssh://bench:+22", "port"),
            ("ssh://bench:65536", "port"),
            ("ssh://bench:tmp/a.sock", "port"),
            ("ssh://fd00::1", "brackets"),
            ("ssh://[fd00::1", "`]`"),
            ("ssh://[bench]", "IPv6"),
            ("ssh://[fd00::1]22", "port"),
            ("ssh://bench/", "folder"),
            ("ssh://bench/a:b", "`:`"),
            ("ssh://bench/%h.sock", "`%`"),
            ("ssh://bench/${HOME}/a.sock", "`$`"),
            ("ssh://bench/a\\b", "`\\`"),
        ] {
            let err = Address::parse(text).expect_err(text);
            assert!(err.contains(why), "no {why:?} in {err:?} for {text:?}");
        }
    }

    #[test]
    fn a_path_over_the_platform_limit_names_the_limit() {
        let limit = if cfg!(target_os = "linux") { 108 } else { 104 };
        for scheme in ["unix://", "ssh://bench"] {
            let address = |len: usize| format!("{scheme}/{}", "s".repeat(len - 1));
            let err = Address::parse(&address(limit)).unwrap_err();
            let allowed = format!("allows {}", limit - 1);
            assert!(err.ends_with(&allowed), "{err}");
            assert!(Address::parse(&address(limit - 1)).is_ok());
        }
    }

    #[test]
    fn the_login_is_given_to_ssh_without_brackets() {
        let args = |text: &str| match Address::parse(text) {
            Ok(Address::Ssh(target)) => target.login_args(),
            other => panic!("{other:?}"),
        };
        assert_eq!(args("ssh://bench"), ["bench"]);
        assert_eq!(args("ssh://me@[fd00::1]:22"), ["-p", "22", "me@fd00::1"]);
    }
}
