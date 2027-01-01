<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# The traffic generator

`scope-traffic` makes the traffic of an End System (ES) from its configuration table: every frame it sends on networks
A and B, each with its time, in one file for each network. Another ES is to receive this traffic, and the test shows
what it does with it. A scenario file puts faults into the traffic, and a list names every frame they changed. The same
version of the program gives the same bytes for the same table, scenario and number of periods, on any machine and at
any time.

**It is an aid for development. It is not a qualified tool.**

It only makes the files. It knows no network card and sends nothing.

**How to get it.** The static archive for Linux x86-64, `linux-x86_64-musl`, holds it beside the
[program that sends its files](traffic-sender.md); [agent-service.md](agent-service.md#1-the-programs) tells how to get and
unpack the archive. It needs no installation: in the unpacked folder start it as `./scope-traffic`. For another system build it from a
checkout ([what you need](../CONTRIBUTING.md#build-from-source)):

```
cargo build --release -p scope-traffic     # target/release/scope-traffic
tools/build-agent.sh scope-traffic         # the static program for Linux x86-64; prints its path
```

## Command line

```
scope-traffic --table FILE [--scenario FILE] --periods N --out DIR/NAME
```

- `--table`: the configuration table of the ES that sends, format version 6.
- `--scenario`: the changes ([The scenario file](#the-scenario-file)). Without it the traffic is that of an ES without
  a fault.
- `--periods`: how many schedule periods of 128 ms, from 1. For the [analyzer](analyzer.md) take at least 3: it judges a
  recording only when that has more frames than the table sends in two periods on the network, so 2 are one frame too
  few. A scenario that leaves out frames may need more.
- `--out`: the folder, which has to exist, and the first part of the names of the files. `NAME` alone puts them into the
  working folder.

A path with a control character, a line feed for example, is a wrong argument: each path ends a line of the output.

It writes these files:

| File | What it is |
|---|---|
| `NAME-A.traffic.pcapng`, `NAME-B.traffic.pcapng` | [the traffic file](#the-traffic-file) of each network on which the table has a transmit VL |
| `NAME.changes.txt` | [the list of changes](#the-list-of-changes), empty without a scenario |

On standard output it names each file read and made, in this order: the SHA-256 (`H` below), then the path as given. A line of a
network is there only when the table sends on it:

```
tool scope-traffic 0.1.0
table H PATH
scenario H PATH          (or: scenario none)
traffic-A H PATH
traffic-B H PATH
changes H PATH
```

| Exit status | Meaning |
|---|---|
| 0 | the files are made |
| 1 | refused, with one line `scope-traffic: CAUSE` on standard error |
| 2 | wrong arguments |

A refusal leaves no file of the run: everything is made in memory before the first file is written, and when a later one
cannot be written, those already written are removed; the line names one that could not be. Only a program that is killed while it
writes can leave files without a word. A file
that exists is never replaced. The program refuses when one of its files is there already, also that of a network the
table does not use.

### An example

In a checkout. The first command writes, among other files, a table: that of the sample `tx_100` with every VL on both
networks.

```
cargo run -p scope-file --example gen_scenario -- tests/data/scenarios.toml FS-02 target/traffic
cargo run -p scope-traffic -- --table target/traffic/FS-02.table.bin --periods 40 --out target/traffic/right
```

`target/traffic/right-A.traffic.pcapng` and `target/traffic/right-B.traffic.pcapng` now hold 2240 frames each. With the
example of [the scenario file](#the-scenario-file) saved as `target/traffic/late.toml`:

```
cargo run -p scope-traffic -- --table target/traffic/FS-02.table.bin --scenario target/traffic/late.toml --periods 3 --out target/traffic/late
```

`target/traffic/late.changes.txt` then holds the three lines shown in [the list of changes](#the-list-of-changes).

## The table

The table has to keep the rules that the analyzer holds a table to: the form of format version 6 and the rules between its
records ([analyzer.md](analyzer.md#the-table)). It also has to have a transmit VL, and no two of its frames may overlap
on the wire. Otherwise the program refuses it and names the first fault, that of a record with its index, from 0:

```
scope-traffic: table: format version 5, expected 6
scope-traffic: table: VL record 1: lmax 63 is not allowed
```

What the analyzer leaves to the End System's own check of its table is not checked here either.

## The traffic without a scenario

- Each TX entry of each period starts one frame of its VL, on each network of the VL at the same time.
- A VL has the sub-VLs that its transmit ports name. They take turns frame by frame, the lowest first. The ports of a
  sub-VL take turns message by message, in the order of the table.
- Every message has the `max_msg` bytes of its port. Up to `lmax` − 47 bytes it goes in one frame, a longer one in
  fragments of F bytes, the UDP header of 8 bytes counted: F is the largest multiple of 8 not above `lmax` − 39, and the
  last fragment has the rest.
- The IP source address is `10`, the `user_id` in two bytes and the partition; the destination is that of the port. The
  IP identification counts the messages begun on the VL, from 0. The UDP checksum is 0, "not used".
- The sequence number counts the frames of a VL on a network: 0, then 1 to 255, and 1 again.

### The data of a message

A message has a number N on its port, from 1 for the first one of the traffic, and a length L. Its bytes are this record of 12 bytes, all numbers big-endian, again and again; the last one is cut at the end of the message:

| Bytes of the record | Value |
|---|---|
| 0 to 3 | N |
| 4, 5 | offset of this record in the message: 0, 12, 24, ... |
| 6, 7 | L |
| 8, 9 | the VL number (`vl_id`) |
| 10, 11 | the destination UDP port |

So byte i of a message is byte i mod 12 of the record with the offset i − (i mod 12). Only a message of 1 to 3 bytes is different: it holds the L low bytes of N, the lowest one last.

Example: N = 3, L = 16, VL 17, destination UDP port 5000: `00 00 00 03 00 00 00 10 00 11 13 88 00 00 00 03`. With L = 2: `00 03`.

A receiver knows every value but N. Every fragment but the last holds a whole record, so one that is lost, doubled or in a wrong place shows: the first one has at least 16 bytes of data (Lmax 64: 24 less the UDP header) and
begins with the record of offset 0, each later one has at least 24, which hold a whole record wherever they begin. N goes on over a restart: a message cut by it has used its
number up, and the next one of the port has the next number.

## The traffic file

`NAME-A.traffic.pcapng` and `NAME-B.traffic.pcapng`, one for each network on which the table has a transmit VL, also when a scenario leaves out all its frames. The names are not those of
recordings (`NAME-A.pcapng`), so the two cannot be taken for each other.

pcapng (draft-ietf-opsawg-pcapng-06, September 2026), little-endian, exactly these blocks in this order and no other:

1. **Section Header Block**: version 1.0, section length −1 (not given). Options: `opt_comment`, `shb_userappl` (`scope-traffic VERSION`), `opt_endofopt`.
   The files that `gen_scenario` makes of a [fault scenario](fault-scenarios.md#making-a-scenarios-files) have `scope-traffic gen_scenario` there. The comment is one line of ASCII with one
   space between the fields:

   ```
   softes664-traffic/1 network=A speed=100 periods=40 frames=2240 table_sha256=H scenario_sha256=H
   ```

   | Field | Value |
   |---|---|
   | `network` | `A` or `B` |
   | `speed` | the link speed of the table, Mb/s: 10, 100 or 1000 |
   | `periods` | the schedule periods asked for, from 1 |
   | `frames` | the packet blocks of the file, from 0 |
   | `table_sha256` | SHA-256 of the table file, 64 lower case hex digits |
   | `scenario_sha256` | SHA-256 of the scenario file in the same form, or `none` |

   Decimal numbers without a leading zero.
2. **Interface Description Block**: link type 1 (Ethernet), snap length 0 (no limit). Options: `if_name` (`A` or `B`), `if_tsresol` 9 (ns), `opt_endofopt`.
3. One **Enhanced Packet Block** per frame, interface 0:
   - captured length equal to the original length: the bytes from the destination address to the last byte before the FCS, 60 to 1514;
   - the time stamp is the start of the frame in ns from the begin common to both files, which is the begin of the first schedule period. The first frame may be at 0, and none is later than 2^62 ns (146 years), the latest
     time the viewer shows;
   - no option, but for a frame that is to be sent with a wrong FCS: `epb_flags` with bit 24, "CRC error" (section 4.3.1, Table 5; bit 0 is the least
     significant), alone: 0x01000000; then `opt_endofopt`.

The file ends after the last packet block. What holds in every such file, and what the reader refuses otherwise:

- the times rise strictly, and at `speed` no frame begins before the one before it has ended, with preamble (8), FCS (4) and gap (12 bytes);
- no time is above 4611686018427387904 (2^62) ns;
- `frames` is the number of packet blocks, so a cut file is noticed;
- both files of one run have the same `speed`, `periods`, `table_sha256`, `scenario_sha256` and `shb_userappl`, and differ in `network`. The reader sees one file; comparing the two is for the program that sends them.

A wrong FCS is no value in the file but a rule: the right one with every bit inverted, sent least significant byte first, as in the [schedule file](fault-scenarios.md#schedule-file-format-version-1) `.sch`.

### A traffic file is no recording

It cannot pass for one:

- the analyzer ends with an input error (`ERROR`, exit status 2) at its first block, whose comment a recording does not have there; `shb_userappl`, the missing set-up line and the missing closing block would
  each be a cause too. No frame of it is judged;
- the viewer opens `NAME-A.traffic.pcapng` as the capture of another program: its frames without a schedule, as no table belongs to it.
  It counts the times from the first frame and shows no date. As for every such capture the network is the one most frames name in their source address: a file without a frame has the network "unknown", and one whose source addresses a scenario changed may show the other. It
  knows a recording by the set-up line, not by the name. A recording `NAME-A.pcapng` in the same folder is not opened with it, and opening the recording does not take the traffic file along.

A frame takes its length filled up to a multiple of 4 and 32 bytes, 12 more with a wrong FCS. No date, no host name and nothing random is in the file.

## The scenario file

TOML, one scenario in one file, so the SHA-256 of the file names the scenario:

```
format = 1                                      # version of this form; another one is refused
title = "Copy on B 3 ms late, two frames lost"  # one line, may be left out
# for the table of tx_100 with every VL on both networks, 3 periods of 128 ms or more

[[change]]
kind = "shift"
net = "B"          # "A", "B" or "both"
vl = 17            # vl_id of the table, not the index of its record; 0x0011 is the same
nth = 20           # place among the frames of the VL on that network, from 0
ns = 3_000_000

[[change]]
kind = "drop"
net = "A"
vl = 17
nth = 40
count = 2          # the frames from nth on; 1 when left out; "rest": to the last frame of the VL
```

### What names a frame

`nth` and every time in the file mean the traffic without the scenario. A frame keeps its `nth` whatever is changed or left out. The first frame of a VL is `nth` 0 and has the sequence number 0;
`nth` 1 to 255 have the number `nth`, 256 has 1 again. Times are whole ns from the common begin.

### The kinds of change

| `kind` | Fields beside `net`, `vl`, `nth`, `count` | What it does |
|---|---|---|
| `drop` | | the frame is left out; the frames after it keep their numbers |
| `shift` | `ns`, above 0 | the frame starts later by `ns` |
| `repeat` | `ns`, above 0 | the frame is sent a second time, the same bytes, `ns` after its first start |
| `sn` | `value`, 0 to 255 | the first frame has this sequence number, the others of the range count on from it (after 255 comes 1). The frames behind the range keep theirs, so its end is a second jump |
| `bytes` | `at`, `hex`, `keep_checksum` (`false` when left out) | the bytes from offset `at` on, counted from the destination address, are replaced: `hex = "00 63"`, two hexadecimal digits a byte, in upper or lower case, at least one byte, a space between bytes or none. They have to lie in the frame, and none in its FCS, which is made anew |
| `length` | `len_with_fcs`, 64 to 1518 | the frame is cut, or filled with zero bytes, to this length; the sequence number stays the last byte before the FCS. The IP length, and the UDP length of a message in one frame, grow by the bytes added and shrink only where the cut goes into the message |
| `fcs_bad` | | the frame goes out with a wrong FCS |
| `message` | `len`, 1 to 8192; `net` names every network of the VL: `"both"`, or the one network of a VL that is sent on one alone | the message that begins with the frame `nth` has this length, and so has every other message of the VL that begins within `count` frames. A frame `nth` that begins no message is refused |

Two kinds name no VL and no frame:

| `kind` | Fields | What it does |
|---|---|---|
| `silent` | `net` (a VL has to be sent on every network that `net` names), `from_ns` (from 0), `to_ns` (above `from_ns`, at most the end of the last period) | every frame that starts at or after `from_ns` and before `to_ns` is left out; one that began before goes out whole |
| `restart` | `at_ns` (from 0, before the end of the last period), `gap_ns` (from 0), `lost_net` (`"A"` or `"B"`) and `lost` (from 1, at most the frames that the VL with the fewest has there; a VL has to be sent on that network), both or neither | no frame starts at or after `at_ns`; one that began before goes out whole. A schedule period begins at `at_ns + gap_ns`, so the first frame comes at the time of its entry after that, with sequence number 0 on every VL, and all the periods asked for follow. On `lost_net` the first `lost` frames of each VL sent there are left out after the restart. A scenario with a restart has no other change |

### Length of a message

It has to need as many frames as with the length it had, else it is refused with both numbers. What counts is the whole message, also when the traffic ends before its last frame. So every other frame keeps its bytes and its time, no entry is without a frame, and the
sequence numbers of the VL stay as they are. A message of `len` bytes needs 1 frame up to `lmax` − 47 bytes, else (`len` + 8) / F frames, rounded up, F being the largest multiple of 8 not above `lmax` − 39. For other sizes the port of
the sender's table gets another `max_msg`.

### Checksums

The checksum of the IP header (the 20 bytes from offset 14) is made anew after `bytes`, unless `keep_checksum = true`: then the bytes 24 and 25 stay as they were or as the change writes them. Without it a
replacement of bytes 24 or 25 is refused. The UDP checksum is 0, "not used", in every frame the program makes, so a change of the data needs none; only `bytes` can write another one.

### Several changes

A frame is named by one change alone. Two things are allowed beside that, and with them the order of the changes in the file never matters to a frame:

- `shift` together with one of `sn`, `length`, `fcs_bad` or `message`, or with one or several `bytes`, as one moves the frame and the other changes what is in it;
- several `bytes` whose places do not overlap and whose `keep_checksum` is the same.

Every other pair on one frame of one network is refused, `drop` with anything among them. A `message` names every frame of the messages it changes, also those behind its `count`. A `silent` names every frame it leaves out. It is also refused when a `shift` or `repeat` puts a frame into its time.

### What is refused

Refused, with one line that names the change by its place in the file, from 1: another `format`, a key or kind not in these tables, a file without a change, a VL that is not a transmit VL of the table, a network
the VL is not sent on, a frame that is not there, a value outside its range, a change that touches no frame, a pair not allowed, a time above 2^62 ns, and two frames that would overlap on the wire, both named.
A file that is no TOML is refused with the number of its line.

## The list of changes

It is the file `NAME.changes.txt`, always written, empty without a scenario. ASCII, each line ended by a line feed, one line for each frame changed on each network, six fields with one space between them. For the example of [the scenario file](#the-scenario-file):

```
1 shift net=B vl=17 sn=20 t_ns=165000000
2 drop net=A vl=17 sn=40 t_ns=322000000
2 drop net=A vl=17 sn=41 t_ns=330000000
```

| Field | Value |
|---|---|
| 1 | place of the change in the scenario file, from 1 |
| 2 | its `kind` |
| `net` | `A` or `B` |
| `vl` | `vl_id` of the VL the frame belongs to in the table, decimal, whatever its bytes say after the change |
| `sn` | the last byte of the frame before the FCS as it is in the file, decimal; for a frame left out the number it would have had |
| `t_ns` | its time in the file; for a frame left out the time it would have had; for `repeat` that of the second one |

The lines are in the order of the changes, then of the network, then of the time. A frame with two changes has a line for each, both with what is in the file in the end. The order of the changes in the scenario file changes this list, and no frame of a traffic file. `message` has a line for every frame of the message. `restart` has a line for each frame left out,
those of `lost` among them, and none for the frames sent after it.

## Limits

- The whole traffic is held in memory. One period of the longest frames at 100 Mb/s takes about 1.6 MB in the file of each
  network.
- A run ended by a signal can leave the files it has written, and the next run refuses to write over them.
- A message keeps its number of frames. For other sizes the port gets another `max_msg` in the table.
- A scenario with a `restart` has no other change.
- The IP identification is counted for each VL. An End System may count it in another way, for example over all VLs.
