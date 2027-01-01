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
  (`softes664-scope --version`) and the platform; a capture that shows it (its whole folder) helps, if you may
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
| `crates/scope-decode` | the decoders of the frames (their header fields, what each says and the predicates on them) and of the configuration table (format version 6, and version 5 for the viewer), the rules between the records of a table, CRC-32 and the formula of the allowed jitter; no dependency, no I/O; held to rules of its own ([The decoder library](#the-decoder-library)) |
| `crates/scope-core` | frame parsing, the frame field layout, the configuration table (both on the decoders of `scope-decode`), the console log with the decoder of its summary, the run model (the frames and the facts of a file, no judging), the reader of the analyzer's result files and the view math; no I/O, no GUI |
| `crates/scope-file` | a capture as it lies (its recordings, the agent's note, the user's file, the table), classic pcap (its decoder, reader and writer), the `*.scope.pcapng` reader and writer, the trio, a synthetic long run (`crates/scope-file/examples/gen_long.rs`), the traffic files and the scenario file of the traffic generator (`crates/scope-file/src/traffic.rs`, `crates/scope-file/src/scenario/change.rs`), fault scenarios (`crates/scope-file/src/scenario.rs`, `crates/scope-file/examples/gen_scenario.rs`, the check and the bench check in `crates/scope-file/tests/scenarios/`; `docs/fault-scenarios.md`) |
| `crates/scope-traffic` | the traffic generator: a program that writes the frames an End System sends by its configuration table, with the faults of a scenario, as one file for each network ([docs/traffic-generator.md](docs/traffic-generator.md)). It has only the arguments, the output and the words about a table; frames, faults and files are made in `crates/scope-file`. Its own version stands in every file it writes: a change of the bytes needs a new one, and so do the sums in `crates/scope-traffic/tests/program.rs` |
| `crates/softes664-scope` | the binary: CLI (`pack`, `info`, `capture`, `reserve`, `status`), the viewer (feature `gui`, on by default), the capture agent and its client |
| `crates/scope-analyze` | the capture analyzer: a library and a program that judges a recording of network A or B against the configuration table ([docs/analyzer.md](docs/analyzer.md)); a workspace of its own, built with `scope-decode` alone and held to rules of its own ([The capture analyzer crate](#the-capture-analyzer-crate)) |
| `crates/softes664-capture-agent` | the capture recorder: a library and a Linux program that records one network interface into one pcapng file for the capture analyzer ([docs/capture-recorder.md](docs/capture-recorder.md)); the capture agent runs it for every port and uses the modules of its library for the configuration file, the drivers and the request; it takes no code of the other crates and is held to rules of its own ([The capture recorder crate](#the-capture-recorder-crate)) |
| `crates/softes664-traffic-sender` | the traffic sender: a library and a Linux program that sends prepared traffic files out of network ports, each frame at its time by the clock of the card ([docs/traffic-sender.md](docs/traffic-sender.md)); a service of its own beside the capture agent. It reads the files with `scope-file` and the recorder's configuration file with the library of the recorder ([The traffic sender crate](#the-traffic-sender-crate)) |
| `assets` | the product icon: the SVG source and the 256 px render the viewer embeds; render commands in `assets/README.md` |
| `packaging` | what is installed beside the programs on a capture machine: the examples of the agent's systemd unit and `agent.toml`, and `capture-recorder.conf`, the recorder's configuration file with the measured line of each network card that was checked; the traffic sender's two systemd units and the script that installs it (`install-traffic-sender.sh`). The static release archive holds them all, `agent.toml` under the name `agent.example.toml` |
| `bench` | the example configuration of the scripts that work with a real capture machine (`bench.example.toml`) and of the check of network cards (`card-check.example.toml`) |
| `tools` | the check gate (`verify.sh`), the checks of the capture recorder crate (`recorder-check.sh`) and its tests on a Linux kernel (`test-recorder-netns.sh`), those of the traffic sender (`test-traffic-netns.sh`), the check steps of the capture analyzer crate (`analyzer-steps.sh`) and the check of its rules (`analyze-check.sh`), the static Linux build of the agent, the recorder, the traffic sender, the analyzer and the traffic generator (`build-agent.sh`), the agent's deploy script, the smoke test, the fault scenario run on the bench (`scenario-bench.sh`), the check of network cards for the recorder (`card-check.sh`, its sender in `tools/sender/`), the size limit, the licence header check (`header-check.sh`), the release archive (`archive.sh`) and the check of what it holds (`check-archive.sh`), the open copy and its leak scan (`open-copy.sh`, `leak-scan.sh`), and their tests |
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

A capture machine needs two static Linux programs, the capture agent and the capture recorder. They are
built on any machine with `zig` and `cargo-zigbuild`:

```
brew install zig                        # or as your system installs it
cargo install --locked cargo-zigbuild
tools/build-agent.sh                           # the agent: builds, prints the path of the program
tools/build-agent.sh softes664-capture-agent   # the recorder, the same way
tools/build-agent.sh softes664-traffic-sender  # the traffic sender, for a machine that also sends
```

The capture analyzer is a workspace of its own, which the root's commands do not reach. For the machine
at hand, and as a static Linux program:

```
cargo build --manifest-path crates/scope-analyze/Cargo.toml --target-dir target/analyzer \
    --release --locked                         # target/analyzer/release/scope-analyze
tools/build-agent.sh scope-analyze             # prints the path of the program
```

## Build, test and lint

The whole gate, the checks every change goes through, is one script; it stops at the first
failing step:

```
tools/verify.sh                         # format, clippy, the rules of the recorder crate, doc, cargo deny, the analyzer's steps, size limit, script tests, open copy, licence headers, cargo test
tools/verify.sh --no-cargo-test         # the same without the last step and the analyzer's tests
```

Tools the gate needs besides the toolchain: `cargo-deny` (its advisory database needs the network),
`zig` and `cargo-zigbuild` (the static builds of the agent, the recorder, the traffic sender, the analyzer
and the traffic generator),
`cargo-about` (the release archive, `tools/archive.sh`, and its native build check), each installed with
`cargo install --locked` (`cargo-about` with `--features cli`) or, for zig, `brew install zig`; a C
compiler (`cc`) and `perl` (the tests of the sender's tools and of the card check). Optional:
`python3` (without it the card check is not tested with a `sudo` that has a terminal of its own), `gitleaks` (without
it the open copy's leak scan is reported incomplete, not clean) and `actionlint` (without it the
workflow check skips it; `REQUIRE_ACTIONLINT=1` makes it required). A new `tools/test-*.sh` is listed in
`tools/verify.sh`, or the gate fails.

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
cargo test -p scope-file --test scenarios              # the fault scenarios and the recordings made of them, without the analyzer
SCOPE_REAL_ANALYZER=/ABS/scope-analyze cargo test -p scope-file --test scenarios the_analyzer_finds_the_faults -- --ignored  # the analyzer on them
SCOPE_REAL_ANALYZER=/ABS/scope-analyze cargo test -p scope-traffic --test analyzer the_analyzer_passes_the_traffic -- --ignored  # the analyzer on generated traffic
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --all-targets --no-default-features -- -D warnings
cargo fmt --check
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo deny check                                       # licences and advisories
tools/module-size.sh
tools/header-check.sh DIR                              # the licence header of every file of a tree
cargo clippy -p softes664-capture-agent --target x86_64-unknown-linux-musl --all-targets -- -D warnings  # the recorder's Linux code
cargo test -p softes664-capture-agent                  # the recorder's tests that need no Linux
tools/recorder-check.sh                                # the recorder crate's rules (after a build: reads the dependency tree offline)
tools/test-recorder-netns.sh                           # the recorder on a Linux kernel, in a network namespace; skipped elsewhere
cargo clippy -p softes664-traffic-sender --target x86_64-unknown-linux-musl --all-targets -- -D warnings  # the traffic sender's Linux code
cargo test -p softes664-traffic-sender                 # its tests on a simulated machine, and of its units
tools/test-traffic-netns.sh                            # it on a Linux kernel, in a network namespace; skipped elsewhere
tools/test-install-traffic-sender.sh                   # its install script, on a folder that stands for the machine
tools/analyzer-steps.sh                                # the analyzer crate: format, clippy, doc, cargo deny, tests, its rules
cargo test --manifest-path crates/scope-analyze/Cargo.toml --target-dir target/analyzer --locked  # its tests alone
tools/analyze-check.sh [--write]                       # its rules alone (after a build: reads the dependency tree offline); --write renews build-config.txt
tools/build-agent.sh [PACKAGE]                         # static Linux build of the agent, or of softes664-capture-agent, softes664-traffic-sender, scope-analyze, scope-traffic or gen_scenario; prints its path
tools/card-check.sh pack DIR                           # the programs of a card check, for the machine with the cards
tools/render-view.sh OUT.png FILE [view flags]         # the viewer drawn to a PNG, no window
tools/render-dialog.sh OUT.png STATE [WIDTHxHEIGHT]    # the capture dialog drawn to a PNG, no window
tools/render-result.sh OUT.png STATE [WIDTHxHEIGHT]    # the viewer with results of the analyzer drawn to a PNG, no window
SCOPE_REAL_ANALYZER=/ABS/scope-analyze cargo test -p softes664-scope --bins the_files_of_the_analyzer -- --ignored  # the viewer on files of the analyzer itself
tools/test-sender.sh                                   # the sender's tools, offline
tools/test-card-check.sh                               # the card check, whole, with stand-ins for the machine
tools/test-scenario-bench.sh                           # the fault scenario run, with stand-ins for the programs it starts
```

`tools/test-sender.sh` needs `cc`, `perl` and zig (it builds the Linux sender program; on x86_64
Linux it also runs the parts that need no port), `tools/test-card-check.sh` needs `perl`, and
`tools/test-scenario-bench.sh` works with stand-ins alone. None of them contacts a host.

`tools/test-card-check.sh` takes about 3 minutes on 10 cores. Its checks are grouped in jobs that run
side by side, each with a machine of its own made of files; `SCOPE_TEST_JOBS=2` runs two at once
(default: the number of cores). `tools/test-card-check.sh PATTERN` runs only the jobs with a check
whose name matches the awk pattern; `tools/test-card-check/names.txt` lists every job with its
checks, and a check that is not in it fails. A test that starts processes writes their numbers down
and ends them by these alone, never by name.

The bench check has the analyzer judge the captures of a real fault scenario run and compares what it finds with
what the scenario expects; `cargo test --workspace` ignores it, since it needs those captures:

```
SCOPE_BENCH_CAPTURES=/absolute/path/OUT_DIR SCOPE_REAL_ANALYZER=/absolute/path/scope-analyze cargo test -p scope-file --test scenarios -- --ignored --nocapture bench
```

`docs/fault-scenarios.md`, "Playing a scenario on the bench", tells how to make them.

Lints are set for the whole workspace in `Cargo.toml` (`[workspace.lints]`): Clippy's pedantic
group with a short allow list, each entry with its reason; `unsafe_code` denied, with an
`#[expect(unsafe_code, reason = "...")]` scoped to each function that needs `unsafe` and a
`// SAFETY:` comment at each site (`clippy::undocumented_unsafe_blocks` checks that). A lint that
fires on correct code at one site gets an `#[expect(lint, reason = "...")]` there, not a new
workspace-wide allow. The library crates `scope-decode`, `scope-core` and `scope-file` and the
library of `softes664-capture-agent` document every public item (`missing_docs`). Style:
`rustfmt.toml` and `.editorconfig`.

Tests never contact a real capture host. Tests that start the agent, a fake ssh or other children
have a deadline and leave no processes behind. Tests never open the viewer window: the CLI tests
set `SCOPE_NO_WINDOW`, and the GUI is tested headless. To see what a start of `view` shows,
`tools/render-view.sh` draws it to a PNG with the GPU (the test `render_view_png`, ignored in
`cargo test`); `SCOPE_RENDER_SCALE=2` gives a Retina-sized picture, and `SCOPE_RENDER_FIELD`
selects a field of the frame `--at` or `--find` selected, by its name in the field tree
(`"Destination port"`); without a selected frame, or with a name that is no field of it, the
drawing fails. `SCOPE_RENDER_SUMMARY=1` shows the summary, which is hidden at first,
`SCOPE_RENDER_DETAILS=1` the details panel of the selected frame dragged to the top,
`SCOPE_RENDER_LEGEND=1` the list of the legend with a pointer on its line,
`SCOPE_RENDER_SPAN=FROM-TO` this part of the run, in whole ms, and
`SCOPE_RENDER_POINTER=X,Y` the text that the viewer shows for a pointer there, in points from the top left
corner. `SCOPE_RENDER_SIZE=WIDTHxHEIGHT` sets the size of the window in points. `tools/render-dialog.sh` draws the capture dialog the same way (the test
`render_dialog_png`) in one of the states of
`crates/softes664-scope/src/gui/capture/tests/states.rs`, which its header lists.
`tools/render-result.sh` draws the viewer on a capture with results of the analyzer beside it (the test
`render_result_png`), in one of the states of `crates/softes664-scope/src/gui/judge/states.rs`; its header
lists them, and `SCOPE_RENDER_CLICK`, which clicks something first.

These results are made up. The tests whose names begin with `the_files_of_the_analyzer` have the analyzer itself
write them, called by the test and started by the viewer, and check what the viewer makes of them, also of a late
and a missing frame. They are ignored in `cargo test`: `SCOPE_REAL_ANALYZER` names the program. `tools/verify.sh`
runs them with the one that the analyzer's own tests have built.

The viewer starts `scope-analyze` from its own folder or the `PATH`. In a checkout the two are built into
different folders, so name the program: `SCOPE_ANALYZER=$PWD/target/analyzer/release/scope-analyze`. The tests start
no analyzer that is installed: they have a script in its place.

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

`crates/scope-decode` holds the decoders of the frames and of the configuration table, and the rules between
the records of a table. `scope-core`, `scope-file` and the capture analyzer read frames and tables through it,
so each format is decoded in one place. It judges tables of format version 6 alone. The viewer takes a function
of its own, which reads versions 5 and 6 and judges nothing. What the viewer and the analyzer say about a
capture rests on the crate, so it keeps rules the rest of the workspace does not:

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
- **Strict input.** A decoder never skips a defect in silence; `table::read`, for the viewer, is the
  one exception. The table decoder returns what it read and a list of diagnostics, each with its
  place (header offset or record); a frame is read as far as its bytes go, and a field that is not
  there is absent, never guessed.
- **Lines of at most 100 characters.** This holds for every Rust file of the crate, tests, comments
  and strings included, which `cargo fmt` does not wrap. Characters count, not bytes.

The `HLR-CFG-nnn` identifiers in its comments name the requirements of the configuration table
format that the decoder follows. The requirements themselves are not published here.

## The capture analyzer crate

`crates/scope-analyze` judges a recording of the capture recorder. It is an aid for development. It is not
a qualified tool, and its verdict is no evidence for a certification.

It is no member of the root workspace: it has its own `Cargo.lock` and release profile, and `scope-decode`
is its one dependency. [The rules of the crate](docs/analyzer.md#the-rules-of-the-crate) stand in its
document; they hold for the library too. `tools/analyzer-steps.sh` runs its checks, and the gate runs that
script.

## The capture recorder crate

`crates/softes664-capture-agent` makes captures for [the capture analyzer](docs/analyzer.md), which takes
their stamps and drop counts as true. So the crate keeps rules of its own, some of them those of
[the decoder library](#the-decoder-library). What the program does is in
[docs/capture-recorder.md](docs/capture-recorder.md).

- **Its own version**, in its `Cargo.toml`; a capture names it. It goes up in the first change of the
  crate's code after a release that holds it.
- **Nothing from outside that is not listed.** `allowed.txt` names each crate, each function of
  `libc` and each module of `std` that reaches the system (`fs`, `net`, `process`, `env`, `time`,
  `thread`), with the requirement that needs it, and each type of `libc`; `libc` is the only
  dependency of the program. The list and the source must agree in both directions: a new call gets a
  line, and a line without a use goes. The crate takes no code of the other crates.
- **`unsafe` in `src/sys/` alone** (and in the calls of the Linux tests), each in a small function
  of its own with `#[expect(unsafe_code)]` and a `// SAFETY:` comment. The layouts of the kernel's
  structures are in modules without `unsafe` (`ethtool.rs`, `netlink.rs`, `ptp.rs`, `slots.rs`),
  which run on every system.
- **Lints.** Those of the decoder library against an abnormal end, and those on `as` conversions that can
  change a value. Its `clippy.toml` repeats the workspace's two limits, sets a third (7 parameters)
  and forbids hash-ordered collections, the wall clock, the environment, the working folder, child
  processes and the network; the release build keeps the overflow checks.
- **The trace.** The doc comment of a function that builds a requirement has a line
  `Implements: TOR-CAPAG-nnn, ...`. A test has a line `Verifies: TOR-CAPAG-nnn (holds)` when the
  requirement is met in it and the program does what it says, or `(fails)` when what it asks for is
  not so and the program refuses, aborts or reports it. Every requirement needs all three, not counting
  tests marked `#[ignore]`; the few without a failing case are named with their reason in
  `tools/recorder-check.sh`. The script does not see that a test is compiled for one system alone: the
  failing case of TOR-CAPAG-001 (the refusal on another system) does not exist on Linux.
- **The `TOR impact:` line.** A commit that changes the crate, `rust-toolchain.toml` or `.cargo/`
  carries `TOR impact: none` or `TOR impact: TOR-CAPAG-nnn, ...`. The `TOR-CAPAG-nnn` identifiers,
  like the `TVP-CAPAG-nnn` of the test cases, name documents that are not part of this copy; the
  maintainer writes the line for a contributor's patch.
- **A released version is frozen**: a change needs a new version. Its tags are
  `capture-agent-v<version>`.

`tools/recorder-check.sh` checks the version, `allowed.txt`, the limits, the overflow checks and the
trace marks; its header says what it cannot see. The last two rules are checked over the history of the
work repository, which this copy, one commit per release, does not have.

The tests run in two places:

- **On every system** (`cargo test -p softes664-capture-agent`): the unit tests, with whole
  recordings on a simulated computer (`src/sim.rs`: card, link, socket, file and time), and
  `crates/softes664-capture-agent/tests/program.rs`, the program itself with wrong arguments and
  configuration files. The simulated card answers the same requests in bytes that the program sends to
  a real driver (`src/card.rs`).
  On a system other than Linux the program refuses every right request.
- **On Linux** (`tools/test-recorder-netns.sh`): `crates/softes664-capture-agent/tests/netns` on a
  pair of virtual interfaces in a network namespace of its own; it changes nothing of the computer.
  `cargo test` lists these tests as ignored. The last line of the script names each group as run or not run:

  | Group | What it tests | Rights |
  |---|---|---|
  | `socket` | the packet socket, its ring, the questions to kernel and driver, the signals | a user namespace, or root |
  | `files` | the files of `/sys`: loss count, carrier, settings | the same, where the namespace may mount a `/sys` |
  | `recording` | whole recordings in mode host, stand-ins answering for the card; the program refused on what is no card | the same |
  | `refusal`, `change` | packet steering that may not, and that may, be set to 0 | root of the computer, outside a user namespace |

  It needs `unshare`, `mount`, `ip` and `timeout`. Where it cannot run it says `skipped` and passes, and a
  group that lacks its rights is only named, so read that line. `REQUIRE_NETNS="socket files recording"`
  names the groups that have to run: it fails when one of them did not. `refusal` and `change` have
  never run so far; the simulated computer and a review of the source stand for them.

Neither reaches a real card: its stamps, its clock, its registers and counters, and a real loss of the
link. That is what [the check on real cards](#checking-a-card-for-the-capture-recorder) is for; run it
again after a change of the recorder.

## The traffic sender crate

`crates/softes664-traffic-sender` changes network ports of a machine, runs as root and may be killed at any moment.
What it is for and what a user sees is in [docs/traffic-sender.md](docs/traffic-sender.md).

- **Its own version**, in its `Cargo.toml`, and a number of the protocol it speaks with `softes664-scope send`: a new one
  for a release in which what the two say to each other has changed. The form of the first line, `hello`, never
  changes, so that two of different protocols can say so in words.
- **Every change can be put back.** A setting is noted in a file before it is made, and `put-back` goes through these
  notes. A new setting needs its way back and the test that stops after it: on the simulated machine
  (`crates/softes664-traffic-sender/src/sim.rs`) a sending ends after every single step, by a fault and by a kill,
  and the machine has to be as it was.
- **Nothing is changed before everything that can refuse the request was looked at.** The system time and the time service
  are never touched, and a frame has its time by `CLOCK_MONOTONIC_RAW`.
- **`unsafe` in `src/sys/` alone**, each call in a function of its own, as in the recorder.
- **The rights of its unit** stand in `crates/softes664-traffic-sender/tests/units.rs` once more: one more right is a
  decision, not a repair.

`tools/test-traffic-netns.sh` tests it on the kernel of the machine, on a pair of virtual interfaces in a network namespace
of its own:

| Group | What it tests | The kernel needs |
|---|---|---|
| `port` | a port switched off and on, its queues, what `ethtool` tells | `veth` |
| `socket` | two small files sent and received whole, in order; frames that come too late, a wrong FCS, no link | `veth`, packet sockets |
| `qdisc` | the queues of a sending: they hold back everything but its own frames, and they go again | `veth`, packet sockets, `sch_mqprio`, `sch_etf` |
| `send` | the two files on ports with these queues | the same |

**It can make the kernel load modules.** A namespace does not keep them apart: a loaded module serves the whole machine,
also when the test runs in a container. So the script looks first, reading only, and names a group whose modules are not
there as not run. `ALLOW_MODULE_LOAD=1` lets the kernel load them: set it on a machine of your own only, never on one that
others use. `REQUIRE_TRAFFIC_NETNS="port socket"` names the groups that have to run.

None of this reaches a real card: launch times, the ring, speed, pause frames, energy saving, the clock and the count of the card.

`tools/test-install-traffic-sender.sh` runs the install script on a folder in place of the machine. The script finds no
program there but stand-ins and guarded ones that refuse every path outside this folder. `SOFTES664_INSTALL_ROOT`
names the folder; it is for this test alone.

## Tests of the capture path

The agent tests need no capture machine: a stand-in for the recorder
(`crates/softes664-scope/examples/fake_recorder.rs`) writes the frames of `tests/data/tx_100.pcap`
with the recorder's own code, a fake ssh (`crates/softes664-scope/examples/fake_ssh.rs`) joins the
client's tunnel to a socket on the same machine, and the environment overrides below point the agent
and client away from the real home, `/sys` and ssh. The real ssh runs in three tests only, as `ssh -G` with the test's own
configuration, which does not connect; a machine without ssh skips them, and one of them needs an
ssh that knows `Match sessiontype`.

What a test starts is in a process group led by
`crates/softes664-scope/examples/end_with_tests.rs` (`Group` in
`crates/softes664-scope/src/agent/test_group.rs`). It watches the test process and kills the group
when that has ended, so also a test run that is killed leaves no agent, recorder or ssh behind. A
test that starts a server or a client starts it through `Group`.

Those tests need the two fakes and `end_with_tests`, which are examples of the crate, and the recorder
itself; focused test commands build none of them. Build them first, or use the wrapper:

```
tools/test-agent.sh                     # all tests of the crate, after building these four
tools/test-agent.sh --test agent        # the agent integration tests
tools/test-agent.sh remote::            # one module
tools/test-agent-build.sh               # static cross build, missing zig
tools/test-deploy-agent.sh              # deploy on a fake machine, in sh and fish
tools/test-bench-target.sh              # deploy target: SCOPE_BENCH, bench/bench.toml, neither
```

`cargo test --workspace` builds the four itself. `tools/test-agent-build.sh` needs zig and
cargo-zigbuild; no script here contacts a host.

| Variable | Used by | Default | Meaning |
|---|---|---|---|
| `SCOPE_FAKE` | stand-in for the recorder | (none) | behaviour per port, `<port>=<mode>[,<mode>];...` (modes in `fake_recorder.rs`) |
| `SCOPE_FAKE_SSH` | fake ssh | (none: a working tunnel) | `fail=MSG` = the login fails with `MSG`, `nobind` = no agent listens on the host, `old` and `fork` = an older ssh and a host entry that sends ssh into the background (`fake_ssh.rs`) |
| `SCOPE_FAKE_PHC` | agent | (none: the ports' own clocks) | port clock readings, `<port>=<first>,<second>[;...]` in ns, `-` = cannot be read; e.g. `pa=0,0;pb=2000000,2000400`; a further item `wait:PATH` makes the first reading last until the file PATH exists |
| `SCOPE_TEST_WRITE_TIMEOUT_MS` | agent | 60000 | ms after which a connection that takes no data is closed (`agent --config`); like the next seven it only shortens: 0, a value that is not a number and one above the default are ignored |
| `SCOPE_TEST_READY_MS` | agent | 20000 | ms for which the agent looks again at its start while it cannot record on a port |
| `SCOPE_TEST_LOCKS_MS` | agent | 20000 | ms for which the agent waits at its start for the recorders of a former agent |
| `SCOPE_TEST_START_MS` | agent | 10000 | ms after a start within which every recorder must record |
| `SCOPE_TEST_KILL_MS` | agent, its guards | 15000 | ms a recorder gets to end before it is killed |
| `SCOPE_TEST_SILENCE_MS` | agent | 60000 | ms of silence after which the agent ends a reservation |
| `SCOPE_TEST_ALIVE_MS` | `reserve` | 10000 | ms between two signs of life of the holder of a reservation |
| `SCOPE_TEST_AWAY_MS` | `capture` | 120000 | ms after a lost connection until the command of `--run-after` runs |
| `SCOPE_RESERVATION` | `capture`, `reserve` | (none; empty = none) | the id of the reservation to work in; `reserve` sets it for its command |
| `SCOPE_SSH` | `capture`, dialog, `deploy-agent.sh`, `bench-smoke.sh` | `ssh` | the ssh program |
| `SCOPE_SCP` | `deploy-agent.sh` | `scp` | the scp program |
| `SCOPE_AGENT_BIN` | `deploy-agent.sh` | `tools/build-agent.sh` output | the binary to deploy |
| `SCOPE_AGENT_CONFIG` | `deploy-agent.sh` | `bench/agent.toml` | the agent's configuration to deploy |
| `SCOPE_RECORDER_BIN` | `deploy-agent.sh` | `tools/build-agent.sh softes664-capture-agent` output | the recorder to deploy |
| `SCOPE_RECORDER_CONFIG` | `deploy-agent.sh` | `packaging/capture-recorder.conf` | the recorder's configuration file to deploy |
| `SCOPE_ANSWER_WAIT` | `deploy-agent.sh` | 50 | seconds to wait after the restart until the new agent answers |
| `SCOPE_BENCH` | deploy scripts, `bench-smoke.sh` | `target` of `bench/bench.toml` | the bench host, `user@host` |
| `SCOPE_BIN` | `bench-smoke.sh`, `scenario-bench.sh` | release build; for `scenario-bench.sh` the `softes664-scope` of the `PATH` | the softes664-scope binary |
| `SCOPE_NO_WINDOW` | `view` | (unset) | when set, `view` exits 3 where it would open the window; the CLI tests set it |
| `SCOPE_BENCH_WOL` | `bench-smoke.sh` | `bench_wol` of `bench/bench.toml` | the bench host's Wake-on-LAN, `MAC broadcast:port` |
| `SCOPE_CAPTURE_HOST` | `bench-smoke.sh` | `capture_host` of `bench/bench.toml` | the address of the agent to capture through, `ssh://user@host` |
| `SCOPE_WAKE_WAIT` | `bench-smoke.sh` | 180 | seconds to wait for the bench host's ssh |
| `SCOPE_SYS_ROOT` | `tools/sender/setup.sh` (its test) | `/sys` | root of `class/net/<port>/queues/` |
| `SCOPE_RUN_DIR` | `tools/sender/setup.sh` (as above) | `/run/scope-sender` | lock of the set-up (its start's pid and owner), pids, start times and logs of `phc2sys`, saved queue limits, the ports given qdiscs |
| `SCOPE_SETTLE_WAIT` | `tools/sender/setup.sh` (as above) | 30 | seconds to wait for the clocks to settle |
| `SCOPE_BENCH_CAPTURES` | the bench check | (none: the check fails) | folders of bench captures, absolute, `:`-separated; a later one replaces |

The agent takes its folders and programs from its configuration file, so a whole capture runs on one
machine with the stand-in for the recorder (here in a scratch directory `$d`, an absolute path). Any `sysfs` but
`/sys` stands for cards made of files: the agent then reads and sets the files `card` and `flags`
there (no `flags`: the card is on), never a real card
(`crates/softes664-scope/src/agent/speed.rs`).

```
cargo build -p softes664-scope --example fake_recorder --bins
mkdir -p $d/data $d/sys/dev $d/sys/class/net/cap0/device/ptp/ptp0
cat > $d/agent.toml <<EOF
socket = "$d/agent.sock"
data_dir = "$d/data"
recorder = "$PWD/target/debug/examples/fake_recorder"
recorder_config = "$d/recorder.conf"
sysfs = "$d/sys"
[[port]]
name = "cap0"
end_system = "es-1"
network = "A"
EOF
echo 'card=8086:1521 mode=adapter stamp_acc_ns=100 timebase_ppb=50000 evidence=test' > $d/recorder.conf
cd $d/sys/class/net/cap0/device          # a card that the recorder can record with
ln -s /sys/bus/pci subsystem; ln -s /sys/bus/pci/drivers/igb driver
echo 0x8086 > vendor; echo 0x1521 > device; : > $d/sys/dev/ptp0
cd -
echo up > $d/sys/class/net/cap0/operstate
echo 'autoneg=0 speed=100 duplex=1 port=0 mdix=3 advertised=6f supported=6f' > $d/sys/class/net/cap0/card
cargo run -- agent --config $d/agent.toml        # serves until Ctrl-C; the rest in another terminal
cargo run -- capture --host unix://$d/agent.sock --table tests/data/tx_100.table.bin --seconds 2 -o $d/out   # makes $d/out-A.pcapng
cargo run -- view                                # "Capture…" with the address unix://$d/agent.sock
```

### On a capture machine of your own

Two scripts work on a real capture machine, the bench host. Both read `bench/bench.toml` (copy
`bench/bench.example.toml`; the file is not tracked) or the variables above.

`tools/deploy-agent.sh [--force] [user@host]` installs a new build on a machine where the service is
already set up ([docs/agent-service.md](docs/agent-service.md)). The machine is the argument, else
`SCOPE_BENCH`, else `target` of `bench/bench.toml`; the configuration is `bench/agent.toml` (copy
`packaging/agent.toml`). With it go the capture recorder and its configuration file,
`packaging/capture-recorder.conf`: the three belong together. `SCOPE_AGENT_BIN`,
`SCOPE_RECORDER_BIN`, `SCOPE_AGENT_CONFIG` and `SCOPE_RECORDER_CONFIG` name other files than those.
It copies the four to a folder of this deploy alone, `~/work/scope/staging.<random>` of the login
user, so two deploys at once cannot mix their files, and lets the new program check the
configuration there (`agent --check`): with a key that the agent does not know or a card that cannot be recorded with, it shows
the fault and ends before anything is changed.
Then, inside `softes664-scope reserve --all --who deploy --why "new agent version"` of the program
that is installed, it moves them to `~/work/scope/staging` and runs these five commands from the
home folder, which `sudo` must allow without a password:

```
sudo -n install -m 644 work/scope/staging/capture-recorder.conf /etc/softes664-scope/capture-recorder.conf
sudo -n install -m 755 work/scope/staging/softes664-capture-agent /usr/local/bin/softes664-capture-agent
sudo -n install -m 644 work/scope/staging/agent.toml /etc/softes664-scope/agent.toml
sudo -n install -m 755 work/scope/staging/softes664-scope /usr/local/bin/softes664-scope
sudo -n systemctl restart softes664-scope-agent
```

When one of the installs fails, the service is not restarted and the script names the files that are
new already. The file that failed may be missing or cut. The agent that runs goes on, but it takes the
recorder and `capture-recorder.conf` as they are now at its next capture: give the same deploy again
before that, with `--force` when it is `softes664-scope` itself that was not installed. After the
restart the script waits, about 50 s at most, until the
new agent answers. If the service has ended or does not answer, it shows the end of its journal,
which the login user must be allowed to read (group `systemd-journal`), and fails. It prints the
SHA-256 of the four files before and after. The unit file is not among them: a change of
`packaging/softes664-scope-agent.service` is installed by hand.

The reservation is taken at the socket that the deployed `agent.toml` names (`socket`), or at the
default one. A configuration that moves the socket thus misses the running agent and the deploy is
refused; deploy such a change with `--force`. At the end it prints the version of the
`softes664-scope` that the login user's PATH finds, which is the one just installed. A capture or a
reservation of somebody else refuses the reservation (status 125): the deploy then stops before
anything is changed and removes its folder. An installed program that has no `reserve` ends
with status 2, and the script then points to `--force` as well. The restart
ends the agent and with it the deploy's own reservation, so a good deploy prints that the
reservation is lost; the script says before that this is expected. The login user must be in the
agent's group, as the reservation goes through the agent's socket. `--force` leaves the
reservation out: for the first install, for a moved socket, where the program that is installed
is not of the version of the agent that runs, and where it is missing or cut after a failed install. A new protocol version does not need it, as the
reservation is taken by the old program from the old agent. The restart then ends a running capture,
whose files are finished and kept; the script says so and shows what the agent is doing before it goes
on. Every ssh and scp call uses
`BatchMode=yes`: accept the host key by hand once (`ssh user@host`) before the first deploy.

`tools/bench-smoke.sh [--end-system NAME] [--table FILE]` tries the whole way: it wakes the machine
with a magic packet (needs `python3`), captures 5 s of the End System `NAME` with the configuration
table `FILE` of this computer, or without one at 100 Mb/s, fetches the capture and runs `info` on it. Without
`--end-system` it captures the only End System the agent has; with several, `capture` refuses and
names them. It prints each step and stops at the first failure (exit 1; 2 for a usage error). The
capture stays in a folder of its own in `~/Documents/softes664-scope/captures/`.

### Working with real network cards

The stand-in for the recorder and the cards made of files are enough for most changes. Try a change of the capture
path, of the time stamps or of the speed of a port on a real card as well: whether a stamp is right
shows only there. These Intel cards were tried:

| Card | PCI id | Captures | Sends frames at set times |
|---|---|---|---|
| I210 | `8086:1533` | yes, checked at 10 and 100 Mb/s | yes: the sender's tools were written for it |
| I340 | `8086:150e` | yes, checked at 10 and 100 Mb/s | no |
| I350 | `8086:1521` | yes, checked at 10 and 100 Mb/s | no |
| I225-V (one card tried) | | no: its driver is not `igb`, and its time stamps were unusable | not tried |
| 82574L | | no: its driver is not `igb`, and frames close together get no stamp or a wrong one | no |

The capture recorder knows the driver `igb` alone. The doc comment of
`crates/softes664-capture-agent/src/driver.rs` lists what has to be found out and checked before another
driver is added.

You need no End System for this. Connect two I210 ports by a cable each to two ports that
capture, one for network A and one for B: the I210 ports play a fault scenario, so you know which frame
was sent when, and what the analyzer has to find. [Playing a scenario on the bench](docs/fault-scenarios.md#playing-a-scenario-on-the-bench)
tells how, with all cards in one machine.

After such a capture look at `softes664-scope info FILE`: `drops` is 0 and no frame was left out for its
time stamp. Then run the bench check: the analyzer must find the faults of the scenario and nothing else. For a run
without a fault start the analyzer yourself too, `scope-analyze --table T --capture C --net A`: its line
`value spread_ns=` shows a few microseconds at most.
A larger spread, or late frames in a run without a fault, points to the card or its driver before it
points to the program.

#### Checking a card for the capture recorder

The capture recorder needs a line for every card model in its configuration file
([docs/capture-recorder.md](docs/capture-recorder.md)): how far a time stamp may be off, and the
rate of the card's clock. `tools/card-check.sh` measures both on one Linux machine that holds an
I210 as the sender and the cards to be checked, joined by cable. The cards must use the driver
`igb`, and the capture agent must run there, because the check reserves all its ports. Until a card
has its line, leave its port out of `agent.toml` and name another one there, for example that of the
I210: the agent does not start with a port whose card has no line, nor without any port. The machine
needs `ethtool`, linuxptp, a C compiler, perl and a time service, chrony or systemd-timesyncd; the
head of the script has the whole list, and the script says at its start what is missing.

1. Copy `bench/card-check.example.toml` to `bench/card-check.toml` and write your ports in it: up
   to three states of the cables, the ports that must never be touched, and the commands that cut
   the link of one cable and give it back.
2. `tools/card-check.sh pack DIR` puts all programs into the new folder `DIR`. Copy it to the
   machine with the cards.
3. There, inside `tmux` or `screen`, as an ordinary user who may use `sudo`:
   `./card-check.sh first`. It measures the rate of the clocks for 3 hours and then goes through
   state 1 of the cables, about 4.5 hours together, for example overnight. It asks for the password
   at its start, says within the first minutes whether a cable is in the wrong port, and needs
   nobody after that. The last lines say whether each part has passed and what to do next. If a
   part failed, give the same command again: it keeps what has passed. With `--again` it makes all
   anew; the old results come back when it ends before a new run has passed, and stay beside the
   new ones otherwise. After a change of the scripts
   or the ports file the state is made again, but the rate stays valid as long as the programs that
   read and judge the clocks, the kernel, the measured ports and their cards are the same; if not,
   the script says what differs.
4. Move the cable it names, then `./card-check.sh 2`, and `3` if you have it, in the same way.
5. `./card-check.sh conf FILE` writes the lines of all cards checked.

`./card-check.sh rate HOURS` and `./card-check.sh 1` make the two parts of `first` alone. Only hours
count in which the time service kept the system clock synchronised, and three are needed. If fewer
count than you asked for, the command says how many and ends with 1; that rate is kept and used, and
the same command measures again.

`./card-check.sh agent` tries the capture agent of the pack on the cards before it is installed, with
the recorder of the pack and its `packaging/capture-recorder.conf`. It takes about 15 minutes, needs
the cables of state 1 and changes no result of a state or of the rate. The agent captures the known
frames at 100 and at 10 Mb/s, and once more until the link of the second cable is cut. The
recordings are compared with what was sent, the pcaps and the counts of `info` with the recordings. Its
summary, `~/card-check/agent/summary.txt`, has the rights of the recorder and the length of each
start and stop.

In a state the frames of `tools/sender/card-check.toml` are sent at known times, recorded by the
recorder and compared byte by byte, and each receive stamp is compared with the transmit stamp of
the I210. The state named in `single_cases` also makes a run of 30 minutes and the cases in which a
recording has to end or to refuse. In two of these the link of the second cable is lost. Something
other than a port of this machine has to cut it, for example a relay in the cable: when a port is
switched off, the kernel can hold up the recorder while it looks at the lost link, and it marks a
loss only when it is through with that within 200 ms. The four commands for it (`before_cut`,
`cut_link`, `close_link`, `after_cut`) stand in the
ports file and run as root. Without such a device leave out `single_cases`, `free_port` and the four
commands: the state then makes only the runs that the line needs. A state with `single_cases` and
without the commands is refused at its start. A cut link is closed again at every end,
like all the rest below. The results are in `~/card-check`, with a `summary.txt` per
state. Another folder is named with `--data`; it has to be new, empty or one of an earlier check.

The check clears up after itself. At the end of every command the large files of each run that has
passed are removed, also in the results of before: recordings, pcaps, the sender's logs of the
30 minutes, and the schedules, which the pack makes again. The verdict, the figures, the other logs
and the SHA-256 of all files stay, and everything later works from them. A run that failed keeps its
files until you remove its folder, and `--keep` keeps those of all runs that a command makes. The
last line says how much the results take on the disk.

How often a link was lost while a recorder ran is read from the kernel, and the recording has to have
the same number, and the mark with it at its first frame. A bounce of the contacts when a link comes up
is no failure then, a loss that the recorder missed is one.

The accuracy in the line of a card is the largest error of all runs of its state that have passed,
those of earlier tries included, whose folders stay beside the new one (`state-1.1`). The runs at 100
and 10 Mb/s are then repeated with this line. An error up to 2000 ns above it counts as steady, since
the largest error differs that much from run to run, and the line gets it; above that both runs are
repeated once more, twice at most. The value stays a measured one, not a bound.

A port on which another program has a packet socket, as for a recording, is refused before anything is
changed; the script names the program. A service that listens on one port alone, such as an LLDP
daemon, is such a program too: switch it off for that port. A port that NetworkManager manages is
refused too, for the sockets it holds there: tell it to leave the port alone. So are a port with
virtual functions in use, which others may have, and a sending port with a queueing discipline that
somebody has set (`tc qdisc show dev PORT`: one whose handle is not `0:`), for the check would replace
it, and a port with a route of its own, IPv4 or IPv6, in any table (`ip -6 route show table all`); the
routes that the kernel makes for the port's own `fe80::` address do not count. The results and the
programs of the pack have to be in folders in which nobody but you may write, since root writes and
runs there; the same goes for the files and folders in them, among which may be no link. Your own group,
if it is called like you, may write. The script names what it finds: look at it, then
`chmod -R go-w` that folder.

During a state the time service is stopped and the system clock follows the clock of a sending
card, without a step, so it moves away from true time as fast as that card's crystal does. At the
end of every command, also after an error or Ctrl-C, the ports, the clocks, the rate of the system
clock and the time service are put back; the head of the script names the few settings that stay. After
Ctrl-C the command that runs is let end first, which may take some seconds; a second Ctrl-C changes
nothing. If the script says that it could not put everything back, or was killed,
`./card-check.sh restore` does the rest.

The reservation of the ports can be lost in a check, for example when somebody restarts the capture
agent. The script sees that after about 10 seconds, or within a minute when the agent does not answer
at all, ends and puts the ports back, as a rule within half a minute, and within some minutes when a
program does not end. Until then the agent gives the ports to anybody who asks. A capture begun in that
time ends with an error once its port is changed; begin it again. So do not restart the agent during a
check.

A sending port needs two transmit queues. One that has recorded before has a single one, since the
recorder leaves it so; the script gives it all its queues, GRO and `rxvlan` back before it sends. The
summary has the values before and after, and they stay. A port whose card cannot have two queues is
refused at the start. If the card does not give them, the command ends at its first run, for `first`
before the rate is measured.

The figure holds the errors of sender, cable and both cards together. An error that both cards
share cannot be seen.

#### What to know when something looks wrong

- A driver that offers time stamps does not prove that they are right. Only the
  [check](#checking-a-card-for-the-capture-recorder) shows it.
- Setting the speed of a port drops its link for a moment, and the card may set its clock anew when the
  link is back. The first frames of a capture are those after that.
- A clock that is slow to read makes the time between networks A and B unusable. The cause was the power
  saving of PCI Express ([The clocks of the ports](docs/agent-service.md#4-the-clocks-of-the-ports)).
- The I210 pads a frame shorter than 60 bytes, so such a frame does not leave as the scenario has it.

## Long synthetic run

For a check of the viewer on a long run, write a synthetic file (tx_100's schedule on networks A
and B; MINUTES default 10, about 525,000 frames):

```
cargo run --release -p scope-file --example gen_long -- long.scope.pcapng 10
softes664-scope view long.scope.pcapng
```
