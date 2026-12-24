<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# Contributing to softes664-scope

Help is welcome. This page says how a change gets into softes664-scope and how its author is
credited, and it holds what a developer needs to work on a checkout. Using the program is the
subject of `README.md` and `docs/guide.md`.

## Pull requests are off, Issues are open

This repository on GitHub is a one-way copy of each release: the work happens in a separate work
repository, and every release reaches GitHub as one commit. A pull request would have nowhere to
land, so pull requests are switched off.

Issues are open for everything else:

- **a bug**: what you ran, what you expected, what happened, the version
  (`softes664-scope --version`) and the platform; a capture file that shows it helps, if you may
  share it;
- **a suggestion**: what you want to do and what stops you today;
- **an offer to help**: describe the change in an Issue. It is agreed there before any work starts,
  so that nobody spends time on a change that cannot be taken.

## How an agreed change gets in

1. You send the change as a patch, or as a branch in your own fork, linked from the Issue.
2. The maintainer applies it in the work repository with you as its author
   (`git commit --author`).
3. It goes through the same checks as every other change (below).
4. The release commit on GitHub names you as a co-author (`Co-authored-by:`), so GitHub shows you
   on the commit and among the repository's contributors. The address in that line is the no-reply
   address of your GitHub account, never another one. If you do not want to be named, say so in the
   issue.

## The licence of a contribution

softes664-scope is licensed under the Apache License, Version 2.0 (`LICENSE`). A contribution you
submit is licensed under the same terms, as section 5 of the licence says. There is no separate
agreement to sign.

## The repository

| Path | What it is |
|---|---|
| `crates/scope-decode` | the decoders of the frames (their header fields, what each says and the predicates on them) and of the configuration table (format version 5), CRC-32 and the formula of the allowed jitter; no dependency, no I/O; held to rules of its own ([The decoder library](#the-decoder-library)) |
| `crates/scope-core` | frame parsing, the frame field layout, the configuration table (both on the decoders of `scope-decode`), the console log with the decoder of its summary, clock fit, the run model and the view math; no I/O, no GUI |
| `crates/scope-file` | classic pcap (its decoder, file and stream), the `*.scope.pcapng` reader and writer, the trio, a synthetic long run (`crates/scope-file/examples/gen_long.rs`), fault scenarios (`crates/scope-file/src/scenario.rs`, `crates/scope-file/examples/gen_scenario.rs`, the check and the bench check in `crates/scope-file/tests/scenarios/`; `docs/fault-scenarios.md`) |
| `crates/softes664-scope` | the binary: CLI (`pack`, `info`, `capture`, `reserve`, `status`), the viewer (feature `gui`, on by default), the capture agent and its client |
| `assets` | the product icon: the SVG source and the 256 px render the viewer embeds; render commands in `assets/README.md` |
| `packaging` | the examples for installing the capture agent: its systemd unit and `agent.toml` |
| `bench` | the example configuration of the scripts that work with a real capture machine (`bench.example.toml`) |
| `tools` | the check gate (`verify.sh`), agent build and deploy scripts, the smoke test, the fault scenario run on the bench (`scenario-bench.sh`, the sender's tools in `tools/sender/`), the size limit, the licence header check (`header-check.sh`), the release archive (`archive.sh`), the open copy and its leak scan (`open-copy.sh`, `leak-scan.sh`), and their tests |
| `.github` | the release workflow (`.github/workflows/release.yml`) and the README picture |
| `tests/data` | sample runs and their reference (`tests/data/README.md`) |
| `docs` | user documentation, the file and protocol formats, and the release notes (`docs/release-notes`) |
| root files | the workspace (`Cargo.toml`, `Cargo.lock`), the pinned toolchain, lint and style config (`clippy.toml`, `rustfmt.toml`, `.editorconfig`), the licence gate (`deny.toml`), the list of what the repository holds (`public-paths.txt`) |

## Toolchain

The toolchain is pinned in `rust-toolchain.toml`, and that version is the minimum supported Rust
version (`rust-version` in `Cargo.toml`): older versions are not tested. rustup installs it, with
`clippy`, `rustfmt` and the `x86_64-unknown-linux-musl` target, on first use.

## Build from source

In a checkout, this builds the program with the viewer and installs it into cargo's folder of
programs (`~/.cargo/bin`):

```
cargo install --path crates/softes664-scope
```

A build without the viewer; `view` only says there that it is missing, every other subcommand works:

```
cargo build --release -p softes664-scope --no-default-features    # target/release/softes664-scope
```

The static Linux program for the capture agent is built on any machine with `zig` and
`cargo-zigbuild`:

```
brew install zig                        # or as your system installs it
cargo install --locked cargo-zigbuild
tools/build-agent.sh                    # builds, prints the path of the program
```

## Build, test and lint

The whole gate, the checks every change goes through, is one script; it stops at the first
failing step:

```
tools/verify.sh                         # format, clippy, doc, cargo deny, size limit, script tests, open copy, licence headers, cargo test
tools/verify.sh --no-cargo-test         # the same without the last step
```

Tools the gate needs besides the toolchain: `cargo-deny` (its advisory database needs the
network), `zig` and `cargo-zigbuild` (the static agent build), `cargo-about` (the release archive,
`tools/archive.sh`, and its native build check), each installed with `cargo install --locked`
(`cargo-about` with `--features cli`) or, for zig, `brew install zig`; a C compiler (`cc`) and
`perl` (the tests of the sender's tools and of the fault scenario run). Optional: `python3` (without
it the magic packets of the fault scenario run are not checked), `gitleaks`
(without it the open copy's leak scan is reported incomplete, not clean) and `actionlint` (without
it the workflow check skips it; `REQUIRE_ACTIONLINT=1` makes it required). A new
`tools/test-*.sh` is listed in `tools/verify.sh`, or the gate fails.

A new file of the repository starts with the licence header, three lines in its own comment syntax
(after a shebang): `SPDX-FileCopyrightText: 2026 Konstantin Tarandevich`,
`SPDX-License-Identifier: Apache-2.0`, `softes664-scope: capture and visualization tool of
softes664`. The gate checks it with `tools/header-check.sh`, which also lists the file types it
knows and the files that carry no header.

Single commands (the gate runs most of them):

```
cargo build --workspace
cargo build --workspace --no-default-features          # without the viewer
cargo test --workspace
cargo test --release -p scope-file --test long_run -- --ignored  # long-run check (10 min synthetic run)
cargo test -p scope-file --test scenarios              # fault scenarios against their expected warnings
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --all-targets --no-default-features -- -D warnings
cargo fmt --check
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo deny check                                       # licences and advisories
tools/module-size.sh
tools/header-check.sh DIR                              # the licence header of every file of a tree
tools/render-view.sh OUT.png FILE [view flags]         # the viewer drawn to a PNG, no window
tools/render-dialog.sh OUT.png STATE [WIDTHxHEIGHT]    # the capture dialog drawn to a PNG, no window
tools/test-sender.sh                                   # the sender's tools, offline
tools/test-scenario-bench.sh                           # the fault scenario run, with fake ssh/scp
```

`tools/test-sender.sh` needs `cc`, `perl` and zig (it builds the Linux sender program; on x86_64
Linux it also runs the parts that need no port), `tools/test-scenario-bench.sh` `perl`; neither
script contacts a host. The bench check compares captures of a real fault scenario run with the
synthetic ones; it is ignored in `cargo test --workspace`, since it needs those captures:

```
SCOPE_BENCH_CAPTURES=/absolute/path/OUT_DIR cargo test -p scope-file --test scenarios -- --ignored --nocapture bench
```

`docs/fault-scenarios.md`, "Playing a scenario on the bench", tells how to make them.

Lints are set for the whole workspace in `Cargo.toml` (`[workspace.lints]`): Clippy's pedantic
group with a short allow list, each entry with its reason; `unsafe_code` denied, with an
`#[expect(unsafe_code, reason = "...")]` scoped to each function that needs `unsafe` and a
`// SAFETY:` comment at each site (`clippy::undocumented_unsafe_blocks` checks that). A lint that
fires on correct code at one site gets an `#[expect(lint, reason = "...")]` there, not a new
workspace-wide allow. The library crates `scope-decode`, `scope-core` and `scope-file` document
every public item (`missing_docs`). Style: `rustfmt.toml` and `.editorconfig`.

Tests never contact a real capture host. Tests that start the agent, a fake ssh or other children
have a deadline and leave no processes behind. Tests never open the viewer window: the CLI tests
set `SCOPE_NO_WINDOW`, and the GUI is tested headless. To see what a start of `view` shows,
`tools/render-view.sh` draws it to a PNG with the GPU (the test `render_view_png`, ignored in
`cargo test`); `SCOPE_RENDER_SCALE=2` gives a Retina-sized picture, and `SCOPE_RENDER_FIELD`
selects a field of the frame `--at` or `--find` selected, by its name in the field tree
(`"Destination port"`); without a selected frame, or with a name that is no field of it, the
drawing fails. `SCOPE_RENDER_SUMMARY=1` shows the summary, which is hidden at first,
`SCOPE_RENDER_LEGEND=1` the list of the legend with a pointer on its line, and
`SCOPE_RENDER_SIZE=WIDTHxHEIGHT` sets the size of the window in points. `tools/render-dialog.sh` draws the capture dialog the same way (the test
`render_dialog_png`) in one of the states of
`crates/softes664-scope/src/gui/capture/tests/states.rs`, which its header lists.

## Size limits

The limits are fixed: Clippy's defaults for functions and one for files. They are never raised;
split the code instead.

- a function has at most 100 lines of code (blank and comment-only lines do not count;
  `too-many-lines-threshold` in `clippy.toml`) and a cognitive complexity of at most 25
  (`cognitive-complexity-threshold`);
- a Rust file under `crates/`, tests and examples included, has at most 800 lines of code: blank
  lines and lines holding only a comment do not count. `tools/module-size.sh` checks this; its
  header names what its count does not reach.

Module style for a split: the parent file stays (`crates/scope-core/src/model.rs`) and its child
modules go in a folder beside it (`crates/scope-core/src/model/work.rs`). Children are declared
`mod x;`; a public item comes back with `pub use x::Item`, so its path does not change, and an item
a sibling needs is `pub(super)`. The `mod` and `pub use` lines follow the `use` block at the top of
the parent; `#[cfg(test)] mod tests;` stays last. A test module of more than about 300 lines, or one
of a split parent, sits out of line (a smaller one may stay inline): `foo.rs` declares
`#[cfg(test)] mod tests;` and the tests live in `foo/tests.rs`, or in `foo/tests/` split by theme
when large. The folders of `crates/softes664-scope/src` that already use `mod.rs` (`agent`, `gui`,
`remote`) stay as they are.

## The decoder library

`crates/scope-decode` holds the decoders of the frames and of the configuration table. `scope-core`
and `scope-file` read both through it, so each format is decoded in one place. What the viewer says
about a capture rests on them, so the crate keeps rules the rest of the workspace does not:

- **Its own version.** `crates/scope-decode/Cargo.toml` gives `version` itself, not from the
  workspace. The version goes up in the first change of the crate's code after a release that holds
  it.
- **No dependency.** No `[dependencies]` and no `[build-dependencies]` entry; `[dev-dependencies]`
  serve its tests only.
- **Stricter lints.** `crates/scope-decode/src/lib.rs` forbids `unsafe` and denies `unwrap`,
  `expect`, `panic!`, `unreachable!`, `todo!`, `unimplemented!`, indexing and slicing, arithmetic
  that can overflow and `as` conversions that can truncate, wrap or lose a sign: damaged input never
  ends the program. The crate's own `clippy.toml` forbids hash-ordered collections, clocks, the
  environment, the working folder, child processes and the network, so that the same input gives the
  same result on every machine. It repeats the workspace's two limits (function length, complexity).
- **Strict input.** A decoder never skips a defect in silence. The table decoder returns what it
  read and a list of diagnostics, each with its place (header offset or record); a frame is read as
  far as its bytes go, and a field that is not there is absent, never guessed.
- **Lines of at most 100 characters.** This holds for every Rust file of the crate, tests, comments
  and strings included, which `cargo fmt` does not wrap. Characters count, not bytes.

The `HLR-CFG-nnn` identifiers in its comments name the requirements of the configuration table
format that the decoder follows. The requirements themselves are not published here.

## Tests of the capture path

The agent tests need no capture machine: a fake tcpdump
(`crates/softes664-scope/examples/fake_tcpdump.rs`) streams `tests/data/tx_100.pcap`, a fake ssh
(`crates/softes664-scope/examples/fake_ssh.rs`) joins the client's tunnel to a socket on the same
machine, and the environment overrides below point the agent and client away from the real home,
`/sys` and ssh. The real ssh runs in three tests only, as `ssh -G` with the test's own
configuration, which does not connect; a machine without ssh skips them, and one of them needs an
ssh that knows `Match sessiontype`.

What a test starts is in a process group led by
`crates/softes664-scope/examples/end_with_tests.rs` (`Group` in
`crates/softes664-scope/src/agent/test_group.rs`). It watches the test process and kills the group
when that has ended, so also a test run that is killed leaves no agent, tcpdump or ssh behind. A
test that starts a server or a client starts it through `Group`.

Those tests need the two fakes and `end_with_tests`, which are examples of the crate, and focused test
commands do not build examples. Build them first, or use the wrapper:

```
tools/test-agent.sh                     # all tests of the crate, after building the three examples
tools/test-agent.sh --test agent        # the agent integration tests
tools/test-agent.sh remote::            # one module
tools/test-agent-build.sh               # static cross build, missing zig, deploy on a fake machine
tools/test-bench-target.sh              # deploy target: SCOPE_BENCH, bench/bench.toml, neither
```

`cargo test --workspace` builds the three examples itself. `tools/test-agent-build.sh` needs zig and
cargo-zigbuild and contacts no host.

| Variable | Used by | Default | Meaning |
|---|---|---|---|
| `SCOPE_FAKE` | fake tcpdump | (none) | behaviour per port, `<port>=<mode>[,<mode>];...` (modes in `fake_tcpdump.rs`) |
| `SCOPE_FAKE_SSH` | fake ssh | (none: a working tunnel) | `fail=MSG` = the login fails with `MSG`, `nobind` = no agent listens on the host, `old` and `fork` = an older ssh and a host entry that sends ssh into the background (`fake_ssh.rs`) |
| `SCOPE_FAKE_PHC` | agent | (none: the ports' own clocks) | port clock readings, `<port>=<first>,<second>[;...]` in ns, `-` = cannot be read; e.g. `pa=0,0;pb=2000000,2000400`; a further item `wait:PATH` makes the first reading last until the file PATH exists |
| `SCOPE_TEST_WRITE_TIMEOUT_MS` | agent | 60000 | ms after which a connection that takes no data is closed (`agent --config`); like the next two it only shortens: 0, a value that is not a number and one above the default are ignored |
| `SCOPE_TEST_SILENCE_MS` | agent | 60000 | ms of silence after which the agent ends a reservation |
| `SCOPE_TEST_ALIVE_MS` | `reserve` | 10000 | ms between two signs of life of the holder of a reservation |
| `SCOPE_RESERVATION` | `capture`, `reserve` | (none; empty = none) | the id of the reservation to work in; `reserve` sets it for its command |
| `SCOPE_SSH` | `capture`, dialog, `deploy-agent.sh`, `bench-smoke.sh`, `scenario-bench.sh` | `ssh` | the ssh program |
| `SCOPE_SCP` | `deploy-agent.sh`, `scenario-bench.sh` | `scp` | the scp program |
| `SCOPE_AGENT_BIN` | `deploy-agent.sh` | `tools/build-agent.sh` output | the binary to deploy |
| `SCOPE_AGENT_CONFIG` | `deploy-agent.sh` | `bench/agent.toml` | the agent's configuration to deploy |
| `SCOPE_BENCH` | deploy scripts, `bench-smoke.sh`, `scenario-bench.sh` | `target` of `bench/bench.toml` | the bench host, `user@host` |
| `SCOPE_BIN` | `bench-smoke.sh`, `scenario-bench.sh` | release build | the softes664-scope binary |
| `SCOPE_NO_WINDOW` | `view` | (unset) | when set, `view` exits 3 where it would open the window; the CLI tests set it |
| `SCOPE_SENDER` | `scenario-bench.sh` | `sender` of `bench/bench.toml` | the timed sender, `user@host` |
| `SCOPE_SENDER_PORTS` | `scenario-bench.sh` | `sender_ports` of `bench/bench.toml` | the sender's ports, `A_IF,B_IF` |
| `SCOPE_SENDER_WOL` | `scenario-bench.sh` | `sender_wol` of `bench/bench.toml` | the sender's Wake-on-LAN, `MAC broadcast:port` |
| `SCOPE_BENCH_WOL` | `bench-smoke.sh`, `scenario-bench.sh` | `bench_wol` of `bench/bench.toml` | the bench host's Wake-on-LAN, `MAC broadcast:port` |
| `SCOPE_CAPTURE_END_SYSTEM` | `scenario-bench.sh` | `capture_end_system` of `bench/bench.toml` | the End System to capture, channels A and B, as the agent names it |
| `SCOPE_BENCH_BUSY` | `scenario-bench.sh` | `bench_busy` of `bench/bench.toml` | command run on the bench host; exit 1 = free, 0 = in use; the run refuses on every code but 1 |
| `SCOPE_CAPTURE_HOST` | `bench-smoke.sh`, `scenario-bench.sh` | `capture_host` of `bench/bench.toml` | the address of the agent to capture through, `ssh://user@host` |
| `SCOPE_WAKE_WAIT` | `bench-smoke.sh`, `scenario-bench.sh` | 180 | seconds to wait for a host's ssh, and for the sender's TAI offset |
| `SCOPE_START_WAIT` | `scenario-bench.sh` | 60 | seconds to wait for a capture to start |
| `SCOPE_LINK_WAIT` | `scenario-bench.sh` | 10 | seconds to wait for the link of the sender's ports after that; each capture is longer by it |
| `SCOPE_SYS_ROOT` | `tools/sender/setup.sh` (its test; `scenario-bench.sh` does not pass it on) | `/sys` | root of `class/net/<port>/queues/` |
| `SCOPE_RUN_DIR` | `tools/sender/setup.sh` (as above) | `/run/scope-sender` | lock of the set-up (its start's pid and owner), pids and logs of `phc2sys`, saved queue limits |
| `SCOPE_SETTLE_WAIT` | `tools/sender/setup.sh` (as above) | 30 | seconds to wait for the clocks to settle |
| `SCOPE_BENCH_CAPTURES` | the bench check | (none: the check fails) | folders of bench captures, absolute, `:`-separated; a later one replaces |

The agent takes its folders and programs from its configuration file, so a whole capture runs on one
machine with the fake tcpdump (here in a scratch directory `$d`, an absolute path). Any `sysfs` but
`/sys` stands for cards made of files: the agent then reads and sets the files `card` and `flags`
there (no `flags`: the card is on), never a real card
(`crates/softes664-scope/src/agent/speed.rs`).

```
cargo build -p softes664-scope --example fake_tcpdump --bins
mkdir -p $d/data $d/sys/class/net/cap0
cat > $d/agent.toml <<EOF
socket = "$d/agent.sock"
data_dir = "$d/data"
tcpdump = "$PWD/target/debug/examples/fake_tcpdump"
sysfs = "$d/sys"
[[port]]
name = "cap0"
end_system = "es-1"
network = "A"
EOF
echo up > $d/sys/class/net/cap0/operstate
echo 'autoneg=0 speed=100 duplex=1 port=0 mdix=3 advertised=6f supported=6f' > $d/sys/class/net/cap0/card
cargo run -- agent --config $d/agent.toml        # serves until Ctrl-C; the rest in another terminal
cargo run -- capture --host unix://$d/agent.sock --table tests/data/tx_100.table.bin --seconds 2 -o $d/out.scope.pcapng
cargo run -- view                                # "Capture…" with the address unix://$d/agent.sock
```

### On a capture machine of your own

Two scripts work on a real capture machine, the bench host. Both read `bench/bench.toml` (copy
`bench/bench.example.toml`; the file is not tracked) or the variables above.

`tools/deploy-agent.sh [--force] [user@host]` installs a new build on a machine where the service is
already set up ([docs/agent-service.md](docs/agent-service.md)). The machine is the argument, else
`SCOPE_BENCH`, else `target` of `bench/bench.toml`; the configuration is `bench/agent.toml` (copy
`packaging/agent.toml`). It copies both to a folder of this deploy alone,
`~/work/scope/staging.<random>` of the login user, so two deploys at once cannot mix their files.
Then, inside `softes664-scope reserve --all --who deploy --why "new agent version"` of the program
that is installed, it moves them to `~/work/scope/staging` and runs these three commands there,
which `sudo` must allow without a password:

```
sudo -n install -m 755 work/scope/staging/softes664-scope /usr/local/bin/softes664-scope
sudo -n install -m 644 work/scope/staging/agent.toml /etc/softes664-scope/agent.toml
sudo -n systemctl restart softes664-scope-agent
```

The reservation is taken at the socket that the deployed `agent.toml` names (`socket`), or at the
default one. A configuration that moves the socket thus misses the running agent and the deploy is
refused; deploy such a change with `--force`. At the end it prints the version of the
`softes664-scope` that the login user's PATH finds, which is the one just installed. A capture or a
reservation of somebody else refuses the reservation (status 125): the deploy then stops before
anything is changed and removes its folder. An installed program without `reserve` (before agent
protocol 3) ends with status 2, and the script then points to `--force` as well. The restart
ends the agent and with it the deploy's own reservation, so a good deploy prints that the
reservation is lost; the script says before that this is expected. The login user must be in the
agent's group, as the reservation goes through the agent's socket. `--force` leaves the
reservation out: for the first install, and over an agent that speaks another protocol version; the
restart then ends a running capture, whose file is finished and kept. Every ssh and scp call uses
`BatchMode=yes`: accept the host key by hand once (`ssh user@host`) before the first deploy.

`tools/bench-smoke.sh [--end-system NAME] [--host-table PATH]` tries the whole way: it wakes the machine
with a magic packet (needs `python3`), captures 5 s of the End System `NAME` with the newest table of
the machine or the one of `--host-table`, fetches the file and runs `info` on it. Without
`--end-system` it captures the only End System the agent has; with several, `capture` refuses and
names them. It prints each step and stops at the first failure (exit 1; 2 for a usage error). The
file stays in `~/Documents/softes664-scope/captures/`.

### Working with real network cards

The fake tcpdump and the cards made of files are enough for most changes. Try a change of the capture
path, of the time stamps or of the speed of a port on a real card as well: whether a stamp is right
shows only there. These Intel cards were tried:

| Card | Captures | Sends frames at set times |
|---|---|---|
| I210 | yes, checked at 100 Mb/s | yes: the sender's tools were written for it |
| I340 | yes, checked at 10 and 100 Mb/s | no |
| I350 | yes, checked at 100 Mb/s | no |
| I225-V (one card tried) | no: its time stamps were unusable | not tried |
| 82574L | no: frames close together get no stamp or a wrong one | no |

You need no End System for this. Connect a port of an I210 by cable to a port of a card that captures:
the I210 plays a fault scenario, so you know which frame was sent when, and which warnings the
viewer has to show. [Playing a scenario on the bench](docs/fault-scenarios.md#playing-a-scenario-on-the-bench)
tells how; its script takes two machines.

After such a capture look at `softes664-scope info FILE`: `drops` is 0, no frame was left out for its
time stamp, the warnings are those of the scenario, and the `spread` is a few microseconds at most.
A larger spread, or late frames in a run without a fault, points to the card or its driver before it
points to the viewer.

What to know when something looks wrong:

- A driver that offers time stamps does not prove that they are right. Check a card with a capture
  ([The cards](docs/agent-service.md#the-cards)).
- Setting the speed of a port drops its link for a moment, and the card may set its clock anew when the
  link is back. The first frames of a capture are those after that.
- A clock that is slow to read makes the time between networks A and B unusable. The cause was the power
  saving of PCI Express ([The clocks of the ports](docs/agent-service.md#6-the-clocks-of-the-ports)).
- The I210 pads a frame shorter than 60 bytes, so such a frame does not leave as the scenario has it.

## Long synthetic run

For a check of the viewer on a long run, write a synthetic file (tx_100's schedule on networks A
and B; MINUTES default 10, about 525,000 frames):

```
cargo run --release -p scope-file --example gen_long -- long.scope.pcapng 10
softes664-scope view long.scope.pcapng
```
