<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# Fault scenarios

A fault scenario is a schedule with faults we choose: every transmit entry of a configuration
table, sent on networks A and B for a number of periods, plus a list of faults (a frame dropped,
moved, added, or with a field changed). Each scenario states what the analyzer
([analyzer.md](analyzer.md)) has to find in it, so its verdict is checked against a known answer.

One scenario gives, from the same frames:

- a **traffic file** per network: every frame and its planned time, for the traffic sender
  ([traffic-sender.md](traffic-sender.md));
- a **schedule file** per network: the same for the sender of the check of a network card (format below);
- the **recordings** of both networks with the files beside them, as the capture agent leaves a
  capture ([file-format.md](file-format.md#the-files-of-a-capture)): the viewer opens them and the
  analyzer judges them like any other.

The catalogue is `tests/data/scenarios.toml`; the file itself is the list of scenarios, their
faults and the expected reasons of the analyzer. All its data is synthetic. Tests hold the
analyzer to it (see "The check" below). The traffic files can also be sent on real hardware, and
what the analyzer finds in the capture of it is held against the same expectation (see "Playing a
scenario on the bench").

## IDs and versions

- Every scenario has an ID (`FS-02`) and a version (from 1). Cite a scenario by both: FS-02 v1.
- A scenario's frames, and its traffic and schedule files, change only with a new version. Its table
  file is the base table with the scenario's table edits: a new format of the base table that
  changes no frame renews every scenario's table file and keeps the versions. An ID is never
  reused for other faults.
- `clause` names the clauses of ARINC 664 Part 7 the scenario exercises (`-` for none), by number
  only.
- `es_counter` is a label for the health counter a receiving End System should raise on the
  fault (`none` when the fault is accepted).

## The base schedule

- Each period of 128 ms sends every transmit entry of the table once, at the entry's time. The
  periods follow one another from T0, the start of the first period.
- An entry gives one frame on each network its VL is on (the table's networks of the VL). The
  copies on A and B are the same bytes except the network in the source MAC.
- The frames are built from the table:
  - destination MAC: the table's constant field and the VL ID;
  - source MAC: `02:00:00`, the table's user ID, then a byte whose interface ID names the network
    (`0x20` A, `0x40` B), as ARINC 664 Part 7 3.2.5.2 lays the address out;
  - the sub-VLs that the transmit ports of the VL name take turns frame by frame, the lowest first;
    the ports of a sub-VL take turns message by message, in the order of the table;
  - IPv4 source: `10`, the user ID (two bytes), then the partition of the port (5 bits,
    the spare bits 0), as Part 7 3.4.1.4.1 lays it out; IPv4 destination: that of the port,
    `224.224` and the VL ID, or `10`, the user ID and the partition a unicast port names;
    type of service and time to live from the table; the IPv4 identification counts the VL's
    messages from 0, the fragments of one message sharing it;
  - UDP ports and message length of the port, UDP checksum 0 (not used); a message
    larger than the VL's Lmax allows is sent in IPv4 fragments, one frame each, the UDP header in
    the first;
  - the sequence number (SN) last, just before the FCS, as one byte per VL and network: 0 for the
    first frame, then 1, 2 and so on, 255 wrapping to 1 (Part 7 3.2.6.1);
  - a frame shorter than 64 bytes with its FCS, the smallest a switch passes (Part 7 4.2.1), is
    padded with zero bytes before the SN up to that size.
- `nth` names a frame in a fault: the VL's frames on one network counted from 0 in the base
  schedule. A fault that adds frames does not change the `nth` of the others. A frame added, the second
  one of a `repeat` among them, or sent again after a `restart` has no `nth`, so no fault can name it.
- The frames of one network must keep apart on the wire: a frame's planned start plus its wire
  time (preamble and start delimiter 8 bytes, the frame, FCS 4 bytes, inter-frame gap 12 bytes, at
  the table's link speed) must not pass the start of the next frame, and no frame may start
  before T0. A scenario that breaks this is an error of the file.

Another file of this form is `tools/sender/card-check.toml`: schedules without a fault but bursts,
for the check of a network card that is to record (`tools/card-check.sh`).
They are no part of the catalogue.

The table `synth:tx_100_ab` is `tx_100`'s table (`tests/data`) with every VL on A and B. Per
period it sends 16 frames of VL 17, 8 of VL 18 and 32 of VL 19; a VL 19 message is two
fragments, so message `k` is frames `2k` and `2k + 1`.

## The scenario file

A TOML file: a `[defaults]` table (optional), then one `[[scenario]]` table per scenario.

```toml
[defaults]
table = "synth:tx_100_ab"   # or a path to a table file, from the scenario file's folder
periods = 4                 # periods sent

[[scenario]]
id = "FS-02"
version = 1
title = "Frame on A only: the copy on B is missing"
clause = "3.2.6.2.2"
es_counter = "none (redundancy management delivers the A copy)"
faults = [{ kind = "drop", net = "B", vl = 17, nth = 20 }]
result = { A = {}, B = { "SEQ-001" = 1, "TIME-013" = 1, "TIME-016" = 1 }, AB = { "DUAL-002" = 1 } }
```

| Key | Value |
|---|---|
| `id` | required: the ID, unique in the file, of ASCII letters, digits, `-` and `_` (it names the files `gen_scenario` writes) |
| `version` | required: the version, 1 or more |
| `title` | required: what the scenario does, one line |
| `clause` | required: Part 7 clause numbers, `-` for none |
| `es_counter` | required: the receiving End System's health counter label |
| `table`, `periods` | required, from the scenario or from `[defaults]` (the scenario's own value wins); `periods` 1 or more |
| `speed` | the link speed in Mb/s, 10, 100 or 1000 (the table's own when left out): it is put into the table before the schedule is made, so times on the wire, bursts and the check for overlap follow it, and the table file written holds it |
| `faults` | the faults, applied in this order (optional: none) |
| `result` | what the analyzer finds in the recordings: for each of its three runs, on A, on B and the comparison of both (`AB`), the codes of the reasons in its result file with their numbers (the codes are in [`reasons.tsv`](../crates/scope-analyze/dictionary/reasons.tsv)); `{}` for a run that ends in PASS; a number of 0 is the same as the code left out |
| `elsewhere` | why a reason may stand at a place that no fault touched; without it such a reason fails the check |
| `gap` | what of this fault no run of the analyzer finds |
| `pending_bench` | the fact from a run on real hardware the expectation waits for. `result` may then be left out |
| `bench` | why the bench cannot play the scenario: it is synthetic only (see "Pending and synthetic only scenarios"). `result` may then be left out; never with `pending_bench` |
| `swap_ports` | `true`: the cables of the two ports are swapped, so the recording of A holds the frames of B and that of B those of A |

- Reading the file refuses an unknown key (in a scenario, in `[defaults]` or at the top), an
  unknown fault kind or field, a missing required key, an empty ID or one with other characters,
  a duplicate ID, version 0, periods 0, a speed no table has, a `result` without one of its three
  runs, a code that the analyzer does not have, a table that cannot be read, an empty `elsewhere` or
  `bench`, and `bench` together with `pending_bench`. The error names the scenario (its ID, or
  `scenario[i]` when it has none) and, for a fault, its place in the list (`faults[2]`).
- A table file of your own has to be of format version 6 for the check with the analyzer. From one of
  version 5 the files are made all the same, but the analyzer refuses the table.
- Building the frames refuses a table without a link speed, a fault that names a VL the table
  does not have, a frame the network does not carry (dropped by an earlier fault, or past the
  last period), a field out of range (the cases are under "Fault kinds"), and frames that start
  before T0 or meet on the wire; `gen_scenario` and the check name the scenario and the fault.
- Numbers may be written in hex (`0x40`) and with `_` (`-4_900_000`), as TOML allows.

### Pending and synthetic only scenarios

A scenario whose expectation depends on what real hardware does with its frames carries
`pending_bench` until a run on the bench shows it. The run settles it in a new version:

- the bench does what the recordings made here model: `pending_bench` goes, the expectation stays.
  FS-26 v2: the sending card sent the frame with its wrong FCS, and the capture port dropped it
  (counting one receive CRC error), as the recordings made here leave it out;
- the bench cannot send the frame as planned: `bench = "REASON"` takes the place of
  `pending_bench`, and the scenario is synthetic only. FS-25: the I210 pads a frame shorter
  than 60 bytes with zero bytes, so the 50-byte frame leaves as 60 bytes. Its `result`
  is what the analyzer finds with the frame as planned (54 bytes with its FCS, under 64).

A synthetic only scenario is never played on the bench: `gen_scenario --traffic` skips it and says so, or
refuses it with its reason when you name it; the bench check lists it as synthetic only. The recordings
made of it are checked as any other's.

## Fault kinds

These are the kinds of the catalogue. The traffic generator `scope-traffic` has a scenario file of its own form, with ten
kinds: [traffic-generator.md](traffic-generator.md#the-scenario-file).

A fault is an inline table naming its `kind`. `net` is `"A"`, `"B"` or `"both"`; on `"both"` the
fault applies to the frame on each network. Times are ns.

| Kind | Fields | Effect |
|---|---|---|
| `drop` | `net`, `vl`, `nth`, `count` (1 when left out, at least 1) | removes frames `nth` to `nth + count − 1` |
| `shift` | `net`, `vl`, `nth`, `ns` | moves the frame's planned time by `ns` (negative: earlier) |
| `shift_from` | `net`, `vl`, `nth`, `ns` | moves the planned time of frame `nth` and of every later frame of the VL on that network by `ns` (negative: earlier) |
| `repeat` | `net`, `vl`, `nth`, `count` (1 when left out, at least 1), `ns` | sends each of the frames `nth` to `nth + count − 1` a second time, the same bytes, `ns` after its planned time |
| `silent` | `net`, `from_ns`, `to_ns` | removes every frame planned at or after `from_ns` and before `to_ns` |
| `restart` | `at_ns`, `gap_ns` (at least 0), `lost_net` and `lost` (both or neither) | the End System restarts: removes every frame planned at or after `at_ns` on both networks and sends the base schedule again from `at_ns + gap_ns`; on network `lost_net` (`"A"` or `"B"`) the first `lost` frames of each VL are then left out |
| `extra` | `net`, `vl`, `after_nth`, `ns` | adds one frame `ns` (above 0) after the start of frame `after_nth`, before the VL's next frame on that network |
| `burst` | `net`, `vl`, `after_nth`, `count` (at least 1) | adds `count` frames after frame `after_nth`, back to back: each starts when the one before has left the wire, inter-frame gap included |
| `dst_vl` | `net`, `vl`, `nth`, `to` | writes VL ID `to` into the destination MAC |
| `src_mac` | `net`, `vl`, `nth`, `byte`, `value` | sets byte `byte` (0 to 5) of the source MAC to `value` |
| `sn` | `net`, `vl`, `nth`, `value` | sets the frame's SN; the frames after it keep theirs |
| `sn_from` | `net`, `vl`, `nth`, `value` | from frame `nth` on, the SN starts at `value` and counts on (255 wraps to 1) |
| `sn_swap` | `net`, `vl`, `nth` | swaps the SNs of frames `nth` and `nth + 1` |
| `length` | `net`, `vl`, `nth`, `len` | pads or cuts the frame to `len` bytes without FCS, the SN kept last |
| `bytes` | `net`, `vl`, `nth`, `count` (1 when left out, at least 1), `at`, `hex`, `keep_checksum` (`false` when left out) | writes the bytes `hex` over those of the frames `nth` to `nth + count − 1` from offset `at` on, counted from the destination MAC |
| `message` | `net`, `vl`, `nth`, `count` (1 when left out, at least 1), `len` (1 to 8192) | the messages that begin in the frames `nth` to `nth + count − 1` have `len` bytes |
| `ip_checksum` | `net`, `vl`, `nth` | breaks the IPv4 header checksum |
| `ip_len` | `net`, `vl`, `nth`, `delta` | changes the IPv4 total length by `delta` (the result 0 to 65,535) |
| `ip_dst` | `net`, `vl`, `nth`, `value` | sets the IPv4 destination (`"224.224.0.99"`) |
| `udp_dst` | `net`, `vl`, `nth`, `value` | sets the UDP destination port |
| `ip_proto` | `net`, `vl`, `nth`, `value` | sets the IPv4 protocol number |
| `fcs_bad` | `net`, `vl`, `nth` | sends the frame with a wrong FCS |
| `wrong_net` | `vl`, `nth`, `to` | also sends the VL's frame `nth` of the other network on network `to` (`"A"` or `"B"`) at the same planned time, its source MAC naming `to` |
| `vl_networks` | `vl`, `networks` | sets the VL's networks in the table (`"A"`, `"B"` or `"AB"`) |

- `shift_from` keeps the order of the VL's frames: an `ns` that takes frame `nth` to or past the
  VL's frame before it is an error on `ns`. "Later" goes by the planned times the faults before it
  left. A planned time past the latest a signed 64-bit count of ns holds is an error on `ns` of
  `shift` and `shift_from`.
- `restart` sends all the periods of the scenario again, whatever was sent before it, with the SNs
  and IPv4 identifications from their beginning (0). `at_ns` counts from T0 and must be in the run:
  not below 0, and before the end of its last period (after an earlier `restart`, the last one sent
  again). A `gap_ns` that takes the schedule past the latest time a signed 64-bit count of ns holds
  is an error on `gap_ns`. It names no VL. The frames that `lost` leaves out keep their SNs, so the
  first frame of each VL on `lost_net` then has the SN it would have had, `lost` up to 255; `lost` is
  at least 1 and at most the frames that the VL with the fewest has there, and a `lost_net` that no VL
  is sent on is an error.
- `silent` counts its times from T0. `from_ns` is at least 0, and `to_ns` is above it and at most the
  end of the last period (after a `restart`, the last one sent again). It names no VL; a frame that
  began before `from_ns` goes out whole.
- `extra` and `burst` add the frames the VL would send next, from a new message: the first
  added frame carries the next SN and the next IPv4 identification, and the SNs and
  identifications of the VL's later frames on that network move on past the frames added and the
  messages they begin. `after_nth` must name a frame that ends a message (on a fragmented VL, a
  last fragment); another is an error, and so is an `extra` whose `ns` reaches the VL's next
  frame on that network, or a `burst` whose frames would start past the latest time a signed
  64-bit count of ns holds (an error on `count`). On a VL whose messages are fragmented, `extra` adds the
  first fragment of a message only, whose other fragments are never sent, and a `burst` whose
  `count` is not a whole number of messages ends with such a message. On the synth table, a `burst` of 16 frames of VL 19 is 8 whole messages.
  Both are for a VL with one transmit port: with several, the added frames begin the turns of the
  sub-VLs and ports anew.
- `ip_len`, `ip_dst`, `ip_proto` and `length` set the IPv4 header checksum again, so only the
  field is at fault; a checksum an earlier `ip_checksum` broke stays broken (the new checksum
  keeps the bit it flipped). The renumbering of `extra` and `burst` does the same.
- `length` keeps the IPv4 total length (and the UDP length of a message in one frame) in step with
  the datagram, so only the frame length is at fault: they grow by the bytes added and are cut
  only where the frame cuts into the datagram; the zero padding of a short message stays padding.
  `len` must leave the headers and the SN whole.
- `bytes` takes two hexadecimal digits a byte, with one space between two bytes or none (`"00 63"`,
  `"0063"`). All the bytes must lie before the FCS, which is that of the changed frame. The IPv4 header
  checksum is set again as above, unless `keep_checksum = true` leaves it as it is; only then may the
  bytes lie on it (offsets 24 and 25). The UDP checksum is 0 in every frame, and `bytes` alone can
  write another one.
- `message` changes the length of whole messages: all their frames are built anew from the table, those
  behind the range too, each with its SN, its IPv4 identification and its time. So a change an earlier
  fault made to other bytes of them is gone. Frame `nth` must begin a message. The new length must take
  as many frames as the port's own (on the synth table 1472 to 2936 bytes for VL 19, two frames), so
  that no other frame changes; it may be over the port's largest message.
- `udp_dst` needs a frame with a UDP header: the first fragment of a message. On a later fragment
  it is an error.
- `fcs_bad`: the schedule file carries the frame with its own wrong FCS (flag below); the
  recording leaves it out, as a port drops a frame with a bad FCS.
- `vl_networks` edits the table, and writes its CRC-32 again, before the base schedule is built,
  wherever it stands in the list.
  The table the frames come from is the edited one.
- A fault sees the frames as the faults before it left them.

## Making a scenario's files

`gen_scenario` lists the scenarios of a file, writes the files of one, or prepares scenarios for the
bench. It is an example program of the source tree (crate `scope-file`), run through cargo; the
release archive does not carry it.

```
cargo run -p scope-file --example gen_scenario -- --list tests/data/scenarios.toml
cargo run -p scope-file --example gen_scenario -- tests/data/scenarios.toml FS-02 out
```

`--list` prints ID, version and title, one scenario per line, tab-separated, and after them
`synthetic only: REASON` for a scenario with `bench`. The second form writes into `out` (made
when missing):

| File | What |
|---|---|
| `FS-02.A.sch`, `FS-02.B.sch` | the schedule file of each network (empty but for its header when the network carries no frame) |
| `FS-02.table.bin` | the configuration table the frames were built from (`vl_networks` applied), in the binary form of `trio-format.md` |
| `FS-02-A.pcapng`, `FS-02-B.pcapng` | the recording of each network |
| `FS-02.capture.json` | the agent's note on them |

It prints the frames per network (`FS-02 v1: A 224 frames, B 223 frames -> out`).

```
cargo run -p scope-file --example gen_scenario -- --traffic tests/data/scenarios.toml run FS-02 FS-14
```

makes a folder for each scenario named, here `run/FS-02` and `run/FS-14`, with all that playing it on the
bench needs:

| File | What |
|---|---|
| `version` | the version of the scenario |
| `table.bin` | the configuration table the frames were built from |
| `port-A.traffic.pcapng`, `port-B.traffic.pcapng` | what is sent to the port that records network A, and to that of B ([the form](traffic-generator.md#the-traffic-file)) |

The traffic files are named by the port, not by the network: with `swap_ports`, as in FS-14, that of port
A holds the frames of network B. Without IDs it takes every scenario of the file but the synthetic only
ones, for which it prints `skipped, synthetic only: FS-25: REASON`. For each folder it prints the
frames per network (`FS-02 v1: A 224 frames, B 223 frames`). An unknown ID, a synthetic only one that you
name and a folder that exists already are refused, and then no folder is made.

A wrong argument list ends with exit code 2, an error of the file or the scenario with exit code 1
and the reason. All files are made before any is written, so such an error leaves none. Only an error
while they are written, as on a full disk, can leave some: delete them before you try again. Besides the
errors above, it refuses a frame that a file cannot hold (over 65,535 bytes with its own FCS in a schedule,
over 2048 bytes in a recording, under 60 or over 1514 bytes in a traffic file).

A network on which the scenario sends no frame gets its schedule file, but no recording. An older recording of
it in `OUT_DIR` is an error then: it would open as part of the new capture. Take it away first.

## Opening the recordings

```
softes664-scope view out/FS-02-A.pcapng
softes664-scope info out/FS-02-A.pcapng
scope-analyze --table out/FS-02.table.bin --capture out/FS-02-B.pcapng --net B
```

(`cargo run -- view out/FS-02-A.pcapng` from the source tree.) Either recording opens both. The run on
B ends in FAIL: the entry of VL 17 at 162 ms has no frame.

What they hold:

- the file the capture recorder writes, made by its own code: whole, without a drop, with a reading
  of the card's clock before the first frame and after the last one;
- each frame at its planned time, T0 being 2026-12-26T10:15:00Z, without FCS;
- the ports `cap0` (A) and `cap1` (B);
- in the agent's note, the ID as the name of the End System and clocks of the two ports that agree
  within 120 ns.

## The check

```
cargo test -p scope-file --test scenarios
SCOPE_REAL_ANALYZER=/absolute/path/scope-analyze \
    cargo test -p scope-file --test scenarios the_analyzer_finds_the_faults -- --ignored
```

The first command needs no analyzer. Every scenario of the catalogue must have a `result`, or
`pending_bench` or `bench` in its place; one whose faults the analyzer does not find must have a `gap`,
unless its fault keeps every rule (FS-05 and FS-35); each fault must change the frames or the table; and the
recordings must open with the planned frames, byte for byte and at their times.

The second one runs the analyzer that `SCOPE_REAL_ANALYZER` names; `tools/verify.sh` runs it too. It
has two tests:

- `the_analyzer_finds_the_faults` makes the recordings of every scenario with a `result` and starts
  the three runs on them. The codes and their numbers must be those of `result`, and the verdict and the
  exit status must go with them. A failure names the scenario, the run and what differs;
- `the_analyzer_finds_the_faults_with_the_stamps_of_a_bench` does what the bench check below does, on
  recordings with the clock and the jitter of a real run.

Both also trace every reason to a fault, so one at the wrong place fails the scenario even when the
numbers are right:

- a reason at a frame needs a fault that touched this frame, its copy on the other network, another
  fragment of its message, or the frame of its VL just before it;
- a reason at an entry of the schedule needs a touched frame of its VL on that network, planned within
  1 ms of the entry;
- a reason at a VL needs a touched frame of the VL;
- a reason on the whole run needs none; one on a file is never right;
- a moved frame counts at its old time too; a frame whose SN only moved on behind added frames
  (`extra`, `burst`) counts as untouched.

`elsewhere` lifts this for the frames, entries and VLs of its scenario.

What the check does not reach: whether a reason names the right one of several touched places, and
the values in a reason.

## Playing a scenario on the bench

A bench run sends the frames of a scenario out of real network cards and records them. The bench check
then holds what the analyzer finds in these recordings against the scenario. There are three steps, a
command each: prepare, play, check.

### What you need

One Linux machine with

- the capture agent ([agent-service.md](agent-service.md)) at its usual address
  `unix:///run/softes664-scope/agent.sock`, and the traffic sender
  ([traffic-sender.md](traffic-sender.md)) beside it, installed for two ports;
- each of these two ports cabled to a port that records. The two that record are the channels A and B of
  one End System of the agent;
- you in the group `softes664-scope`, whose members may record and send.

Here `snd0` and `snd1` are the ports that send, and `es-1` is the End System: `snd0` is cabled to its
channel A, `snd1` to its channel B.

Preparing and checking need the source tree and its toolchain, on this machine or on any other; playing
needs neither.

### Prepare

```
cargo run -p scope-file --example gen_scenario -- --traffic tests/data/scenarios.toml run FS-02 FS-14
```

makes the folders `run/FS-02` and `run/FS-14` ("Making a scenario's files" above). Without IDs it takes
every scenario that the bench can play. Prepare only what you are going to play: the check fails a folder
that was not played.

For a machine without a toolchain, `tools/build-agent.sh gen_scenario` builds the program as a static one
and prints its path. Copy it there with the scenario file and `tools/scenario-bench.sh`.

### Play

```
tools/scenario-bench.sh run snd0 snd1 es-1            # every folder of run
tools/scenario-bench.sh run snd0 snd1 es-1 FS-02      # these alone
```

The arguments are the folder, the port that sends to channel A, the one that sends to channel B, and the
End System. `SCOPE_BIN` names another `softes664-scope` than that of the `PATH`.

The script reserves the End System once for the whole run, by itself. Then, for each scenario, it has the
sender set its ports, starts the capture, has the traffic sent, and stops the capture 1 s after the last
frame. The ports are put back after each scenario. It sends at 100 Mb/s, the speed of the catalogue; a
scenario of another speed fails.

It prints a line for each scenario and one at the end:

```
FS-02: ok
FS-14: FAILED: capture: status 1: ...
played 2, failed 1
```

`ok` says that `send` and `capture` ended without a fault, not that the recordings show what they should:
that is for the check to say. A scenario that failed does not stop the others.

| Exit status | Meaning |
|---|---|
| 0 | all were played, none failed |
| 1 | at least one failed |
| 2 | nothing was played: wrong arguments, no prepared folder, no `softes664-scope` |
| 125 | the End System could not be reserved |
| 130 | the run was ended by Ctrl-C or a signal |

After a Ctrl-C or a SIGTERM the capture under way is stopped and its files are fetched. No other scenario is
begun, and the ports of the sender are put back. Neither a line for the scenario under way nor the last line is
printed then.

Each folder then also holds:

| File | What |
|---|---|
| `port-A.sent.txt`, `port-B.sent.txt` | the sender's record of each port ([traffic-sender.md](traffic-sender.md#the-record)) |
| `ID.bench-A.pcapng`, `ID.bench-B.pcapng` | the recordings; `view` and `info` open both by either one |
| `ID.bench.capture.json`, `ID.bench.table.bin` | the agent's note and the table ([file-format.md](file-format.md#the-files-of-a-capture)) |
| `send.out`, `send.err`, `capture.out`, `capture.err` | what `send` and `capture` printed |

A folder is played once, also when it failed: a second time it is `FAILED: played already`, and its files
stay as they are. To play a scenario again, prepare it in a new folder.

### The bench check

```
SCOPE_BENCH_CAPTURES=/absolute/path/run SCOPE_REAL_ANALYZER=/absolute/path/scope-analyze \
    cargo test -p scope-file --test scenarios -- --ignored --nocapture bench
```

`SCOPE_BENCH_CAPTURES` names one folder of scenarios, or several separated by `:`. A scenario in a later
folder replaces the same one from an earlier folder, so list the folder of a repeated run last. A
repeated run that left no capture replaces it too, and fails the check. The paths must be absolute:
cargo runs the test in the folder of its crate, not in yours. The check reads files only and
contacts no host.

For each scenario, in this order:

1. the version played must be the catalogue's;
2. the traffic must have been right. The file of each port must hold the planned frames of its network:
   their times, their bytes, and the mark of a wrong FCS. The sender's record must be of this file and
   say that every frame was sent, with `fault=none`. If not, the message says `the traffic was not right`,
   and the recordings are not looked at: nothing is said of the reception then;
3. the frames of each recording must be one network's planned frames, byte for byte and in order,
   without those planned with a wrong FCS, and the table of the capture must be the scenario's;
4. the times of a recording's frames must lie on one straight line against their planned times, each
   within 5 us, at a rate within 100 ppm of the plan's, and the lines of A and B must stay within
   5 us of each other, plus the error of the offset between the port clocks. A capture without
   that offset fails, and so does one whose error is above 10 us: too much would pass then;
5. a port that got a frame with a wrong FCS must have counted a drop, and any other port none. The
   recorder counts a damaged frame as a dropped one, and the card may count it in more than one counter, so
   the number is not judged;
6. the analyzer must find what `result` says, in all three runs, each reason traced as in "The check".
   It refuses a recording with drops. So for a frame with a wrong FCS the run on its recording and the
   comparison must end with that refusal, naming this recording, and the other run as in `result`.

A difference fails the check and is printed. A folder fails it too
when its ID is not in the catalogue or its `version` file is missing, and so does a check that
compared no capture at all (a wrong folder). A scenario with
`pending_bench` is reported with its result and never fails: without a `result`, with the verdicts of the
three runs and every reason. One with `bench` is listed as
synthetic only, whatever the folders hold for it; those without a folder are listed, and do not
fail the check.

What it does not reach:

- timing finer than the limits of step 4, and a delay that A and B share: T0 itself is not checked;
- a frame with a wrong FCS by itself, for no recording has it. The file that was sent has it with its mark,
  the card counted as many frames as the file has, and the port that records counted a drop. The card sends
  in order, so the frame left between its two neighbours, whose times the recording shows. That it left
  at its own time rests on the sender's word that the card had it in time;
- a lost frame of other traffic on a port that got a frame with a wrong FCS: it is one drop more there;
- scenarios without a folder, and the synthetic only ones: the report lists them;
- traffic other than VL frames: the check leaves out the frames whose destination MAC does not start
  with `03:00:00:00`, the constant field of the catalogue's table;
- the values in a reason of the analyzer: only its code and its place are compared.

## Schedule file, format version 1

One file per network. All integers little-endian.

Header, 12 bytes:

| Bytes | Field |
|---|---|
| 8 | `SCOPESCH` (ASCII) |
| 2 | format version, `u16`: 1 |
| 2 | network, `u16`: 0 A, 1 B |

Then one record per frame, in planned order:

| Bytes | Field |
|---|---|
| 8 | planned start of the frame (its preamble), `u64`, ns from T0 |
| 2 | length of the bytes that follow, `u16` |
| 1 | flags, `u8`: bit 0 set when the bytes end with their own FCS (the sender adds none, and the length counts it); clear when the sender adds the FCS |
| length | the frame from the destination MAC on |

The file ends after its last record. T0 is the moment the sender starts the schedule; the file
holds only times from it.
