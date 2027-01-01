<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# Test data

`tx_100` and `sabre_tx100` are recordings of test traffic. A board sent it while it ran the transmit test of
softes664 (the software End System this viewer is made for) on made-up configuration tables; no
frame carries application data. The VL frames carry the addresses the configuration table gives
them. The other traffic of the recorded link carries documentation addresses in place of its own
(below). `sample/` and `recorder_adapter.pcapng` were made without a board, and `scenarios.toml` holds
no capture.

## tx_100 (board run, TX only, network A, 100 Mb/s, 40 periods)

A trio (`docs/trio-format.md`) as the board test left it, except for two edits: the board lock's
path on line 1 of `tx_100.console.log` reads `/srv/scope/board-run.lock`, and the configuration
table is the board's table in format version 6 (below).

| File | What |
|---|---|
| `tx_100.pcap` | classic pcap, ns stamps, Ethernet, 2240 frames of the board link |
| `tx_100.table.bin` | configuration table of format version 6: the table the board ran, as the test table generator of softes664 wrote it in format version 5, with byte 5 as 6 |
| `tx_100.table.txt` | readable dump of `tx_100.table.bin` (format version, total size and CRC on its first line) |
| `tx_100.console.log` | console log of `es_tx_run`, the test program on the board (summary lines `es_tx_run: <kind> key=0x...`) |

The board ran a table of format version 4. `tx_100.table.bin` differs from it in 11 bytes: the
format version (byte 5: 4 became 6), the CRC-32 (bytes 12 to 15), byte 14 of each of the three port
records (the transmit mode in version 4: 1, 2, 2; the receive network in version 6, 0 for a transmit
port) and three letters of port 0's name (`ESR_PER` became `ESR_SMP`). The VL records, the other port
fields, the schedule entries and the other header fields are the same bytes. The same table in format
version 5 differs from it in byte 5 alone.

## sabre_tx100.scope.pcapng (capture agent, network A, 100 Mb/s, 45 s)

A capture written by the capture agent (2026-12-11, board `sabre`, transmit run `tx_100`;
1.57 MB). Taken without a source filter, unlike tx_100, so it holds the other traffic of the
link. The capture is as written except for its other traffic (2026-12-16), where the bench's own
addresses were replaced with documentation ones of the same length:
- the capturing host's port MAC became `00:00:5e:00:53:01` (RFC 7042);
- the board's boot MAC became `02:00:c0:00:02:02`;
- the IPv4 addresses became `192.0.2.1` (host) and `192.0.2.2` (board) (RFC 5737);
- the three TFTP file names became `tx_100-config-table-1.bin`, `es_tx_run-program-image1.bin`
  and `tx_10-config-table-1.bin`;
- the IPv4 and UDP checksums were computed again;
- the table block (2026-12-18) holds the same table in format version 5: `tx_100.table.bin` with
  byte 5 as 5. The 11 bytes that differ from the version 4 table (above) changed, nothing else (the
  TFTP frames of the table load carry the version 4 table: captured traffic, left as it is). It stays
  at version 5, as the test that such a recording is read.

Lengths, time stamps and the VL frames are unchanged, and `info --json` gives the same result as
before the edits. The capture holds:

- 2240 VL frames (VL 17 640, VL 18 320, VL 19 1280), the same schedule as tx_100;
- 79 non-VL frames of the board's U-Boot table load: 6 ARP, 73 TFTP;
- 38 frames sent by the capturing host (its own port MAC as source), its ARP reply stamped about
  150 ms after the request it answers;
- no `periods` and no Lb in the file (the run has no console log).

Regression input for other traffic by protocol and host frames (`crates/scope-file/tests/sabre_tx100.rs`).

## recorder_adapter.pcapng (capture recorder, simulated host, mode adapter, 2.6 s)

A file as `softes664-capture-agent` writes it (`docs/capture-recorder.md`), for the tests of the
programs that read one. No card made it: it is a recording of the simulated host of the recorder's
own tests, so its card, its system, its boot and its frames are made up. It holds 40 frames of 60
bytes that belong to no configuration table, one loss of the link after the first 20 with its mark,
the readings of the clock of the card, one of them with `link=down`, and the closing block.

The recorder's test `the_sample_is_what_the_recorder_writes` makes the recording again and compares
it byte for byte. When it differs, a new version of the recorder for example, the test leaves the
new file in a folder that it names.

## tx_100.reference.json

Results of the project's Python reference on the tx_100 trio: the table, the pcap, the timing fit,
fragment reassembly and the frame-to-slot match. The file holds them so that the Rust tests need no
Python. They read `run`, `vls` and `frames`, and of the match only the time of each frame.

The reference was taken on the board's table of format version 4. Its values hold for
`tx_100.table.bin`: none of them comes from the 11 bytes that differ, and the frame-to-slot
reference run on the version 5 table, with its version field read as 4, gives the same 2240 frames,
run values and frames per VL. The version 6 table differs from the version 5 one in byte 5 alone, the
byte that run replaced. The `timing` line and `check_fails` come from the version 4 table.

Contents:

- `run`: `tpm`, `periods`, `speed`, `drift_ppm` (full precision), `lb_ns`, `late_max_ns`
  (network A), frame count, schedule entry of the first frame.
- `vls`: frames per VL id.
- `timing`: the `timing` line of the reference's report (entry, frames, span_ticks, drift_ppm
  rounded to 0.01, spread_ns, limit_ns) and the line itself; `check_fails` its failures.
- `frames`: per frame in capture order: `stamp` (ns), `vl_id`, `sn`, `ip_id`, `frag_off` (bytes),
  `more`, `frag_k`/`frag_n`, `slot_t` (slot time, ns from the first slot, which is 0) and `late_ns`
  (relative lateness, min 0). The reference's own frame time is left out: it is rounded from a
  float near 1.8e18 and so quantised to 256 ns; the exact frame time on that axis is
  `slot_t + late_ns`.

Checked by hand against the reference's report on the version 4 table: entry 0, 2240 frames,
drift −0.16 ppm, spread 1570 ns (also max − min of `late_ns`), limit 215,000 ns, 640/320/1280
frames for VL 17/18/19, no failures.

## sample/ (generated, networks A and B, 100 Mb/s, 4 periods, one frame missing)

The recording that the project's README opens: scenario `FS-04` of `scenarios.toml` (below), in which
one frame of VL 17 is missing on both networks. No board sent it and no card recorded it: its frames,
its card and its times are made up. The files are those that the capture agent leaves:

| File | What |
|---|---|
| `FS-04-A.pcapng`, `FS-04-B.pcapng` | the recordings of networks A and B, 223 frames each |
| `FS-04.table.bin` | the configuration table, format version 6: that of `tx_100` with every VL on A and B |
| `FS-04.capture.json` | the note of the agent, with `FS-04` as the name of the End System |

`gen_scenario` made them, without a change afterwards; it also writes two schedule files, `*.sch`, which
are left out here:

```
cargo run -p scope-file --example gen_scenario -- tests/data/scenarios.toml FS-04 OUT_DIR
```

The note names the version of `softes664-scope` they were made with. The analyzer ends with `FAIL`
on A and on B, each time with the reason `TIME-016` for the missing frame, and with `PASS` on the
comparison. `tools/check-archive.sh --run` holds the programs of a release archive to that.

## scenarios.toml

The fault scenarios: each one is `tx_100`'s schedule (its table with every VL on networks A and
B, unless the scenario names another table) plus the faults it injects, with a stable ID, a
version and the reasons the analyzer is expected to give in its runs on A, on B and on both
(`result`). Read by `scope_file::scenario::load`; no capture is stored, the frames are generated from the file.
`crates/scope-file/tests/scenarios/` holds the analyzer to them (`docs/fault-scenarios.md`, "The check"); the scenarios can also be played on
real hardware (there, "Playing a scenario on the bench").
