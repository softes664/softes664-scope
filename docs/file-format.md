<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# File formats

A capture made with `softes664-scope capture` or in the viewer is a set of files with one name
("The files of a capture"). The one file `*.scope.pcapng` ("The file `*.scope.pcapng`") holds all of a
run: `pack` makes it from a trio or from a capture of another program, `gen_long` from
synthetic frames, and the captures of 0.1.0 and 0.2.0 are such files. The viewer and `info` open both.

Source of the pcapng terms below (block types, option codes, field meanings): the IETF draft
"PCAP Now Generic (pcapng) Capture File Format", draft-ietf-opsawg-pcapng-06.

## The files of a capture

They lie in one folder. `NAME` is the name of the capture:

| File | What it is | Made by |
|---|---|---|
| `NAME-A.pcapng`, `NAME-B.pcapng` | the recording of each network, as the capture recorder wrote it ([capture-recorder.md](capture-recorder.md#what-is-in-the-file)). With `.failed` after the name when the recorder did not end well | the recorder |
| `NAME.capture.json` | the agent's note: what the agent knows of the capture and no recording holds | the agent |
| `NAME.table.bin` | the configuration table, byte for byte | `capture` or the viewer |
| `NAME.user.json` | what the user typed; only when there is something | `capture` or the viewer |
| `NAME.commands.log` | what the user's own commands wrote, as text, before the output of each a line `$ COMMAND`; only when the viewer ran some. It is for people: nothing takes a fact of the capture from it | the viewer |
| `NAME-A.result.txt`, `NAME-B.result.txt`, `NAME-AB.result.txt` | what the analyzer found in the recording of each network, and in the comparison of both. Their form stands in [analyzer.md](analyzer.md) | `scope-analyze`, started by the viewer; or by you, with `--result` and this name |
| `NAME-A.pcap`, `NAME-B.pcap` | the frames of the recording with their stamps, as a classic pcap (stamps in ns, link type 1). The viewer does not need it | `capture --pcap` |

The recorder writes a snap length of 0, "no limit". Programs with Apple's libpcap 1.10.1 reject every
frame of such a file; the pcap serves them.

A reader is given one recording, either one, and finds the others by their names:

- A recording is known by its content: the comment of its interface begins with `softes664-capture/1`. Any
  other pcapng is a file of its own, and nothing is looked for beside it.
- `NAME` is what stands before `-A.pcapng` or `-B.pcapng`. Of the other network a whole recording goes
  before one with `.failed`; a file there that is no recording is left out. When the note names a port whose
  recording is missing or left out, the capture opens without it, and its counts are unknown. A recording whose name ends
  otherwise opens without the other network, and is on the one that most of its frames name in their source MAC.
- Only the recording has to be there. Without the note the name of the End System, the times of start and
  stop, the offset between the port clocks and, when there is no table either, the speed are unknown.
  Without the table there is no schedule.
- The drops of a port are the sum of `isb_ifdrop` and `isb_osdrop`: frames that the card or the socket
  dropped, and those the card found damaged, of which one can count more than once. They are known only from
  a recording with its last block and without `.failed`, and so are the number of lost links and the damaged
  frames beside them. The drops are also unknown when the note has `failed` for the port, whatever its
  recording says. The marks of the lost links count in every recording.
- A recording in mode adapter has statistics blocks between its frames, whose comment begins with
  `softes664-clock/1`: readings of the clock of the card, for the analyzer. The viewer, `info` and the pcap pass
  over them. Only the statistics block with the counts ends a recording; one that ends with a reading lacks its
  last block.
- A recording that ends inside a block is read up to the last whole one, and one with a damaged block up to
  that block. The viewer and `info` say so.
- A table whose contents cannot be read is not used, and the viewer and `info` give the reason. A note or a user's file that
  cannot be read is an error that names the file: without that file the capture opens.

### The agent's note, `NAME.capture.json`

```json
{
  "format": 1,
  "agent": "0.3.0",
  "end_system": "es-1",
  "speed_mbps": 100,
  "ports": [
    {"network": "A", "port": "cap0", "started": "2026-12-20T10:15:00.310Z", "ended": "2026-12-20T10:15:12.040Z"},
    {"network": "B", "port": "cap1", "started": "2026-12-20T10:15:00.312Z", "ended": "2026-12-20T10:15:09.100Z", "failed": "the recorder stopped: CAUSE"}
  ],
  "clocks": {"first": [0, 2000000], "last": [0, 2000150], "error_ns": 120},
  "cards_set": "2026-12-20T10:15:00.120Z",
  "cards_back": "2026-12-20T10:15:12.900Z",
  "agent_toml_sha256": "9f86d081..."
}
```

| Field | Meaning |
|---|---|
| `format` | 1. Another number is an error |
| `agent` | the version of the agent |
| `end_system` | the End System that was captured (`board` in `info --json`) |
| `speed_mbps` | the speed the ports were set to, Mb/s |
| `ports` | the ports that were recorded, that of A first: `network`; `port`, the interface, `if_name` in its recording; `started` and `ended`, when its recorder was seen to record and seen to be gone; `failed`, why it did not end well. `ended` is absent when nobody saw the end, `failed` when there is nothing to say |
| `clocks` | how far the clocks of the ports are apart, ns: the clock of each port minus that of the first one, in the order of `ports`. `first` was read once every port had a frame, `last` after the last frame; `error_ns` is the largest error of one reading, either way. Absent for one port, and when the clocks were not read |
| `cards_set`, `cards_back` | when every card had its speed, and when every card was put back; `cards_back` is absent when one was not |
| `reached_max_mb` | the maximum size of the capture in MB (10^6 bytes), when the agent stopped it because its recordings together had reached it; absent for any other end |
| `agent_toml_sha256` | of the agent's configuration file, in hex |

- Times are UTC by the clock of the capture machine, in the form shown. The first `started` is the start of
  the capture, the last `ended` its stop.
- The stamps in the recordings stay as the ports gave them. The reader puts them on one time base by
  `clocks`, in the way described for `stats` tags 4 to 6 [below](#stats-kind-3), with `first` for tag 4,
  `last` for tag 5 and `error_ns` for tag 6. It needs the recordings of both ports. Each recording takes the
  value of the port with its network, whatever the order of `ports`, and the recording of A is the one the
  other is compared with: the value of its port is subtracted from both.

### What the user typed, `NAME.user.json`

```json
{"format": 1, "note": "cable swapped", "periods": 24}
```

`note` is the "Note" of the viewer's capture dialog, `periods` the expected period count of the run
(`capture --periods`; used as `meta` tag 12 [below](#meta-kind-1)); 0 counts as not given. Both may be
absent.

In both files a reader ignores a field that it does not know.

## The file `*.scope.pcapng`

Format version 1, 2026-12-11. The file is a standard pcapng file (one section) with three custom
blocks of our own around the frames. Any pcapng reader shows the frames; our blocks carry what the
viewer needs besides them: the run's metadata, the configuration table and the end-of-capture
statistics.

### Byte order

- Written little-endian (Section Header Block byte-order magic `0x1A2B3C4D`, pcapng section
  4.1, stored as `4D 3C 2B 1A`).
- Our reader accepts little-endian sections only, also in any other pcapng; a big-endian
  section is an error naming the reason.
- All integers below are little-endian, except the raw table bytes, which stay as the board read
  them (the table itself is big-endian, `trio-format.md`).

### Block order

| # | Block | When |
|---|---|---|
| 1 | Section Header Block (SHB), option `shb_userappl` = `softes664-scope <version>` | always |
| 2 | Custom block `meta` | always |
| 3 | Custom block `table` | when the run has a table |
| 4 | Interface Description Block (IDB), one per interface | always, before the first frame of that interface |
| 5 | Enhanced Packet Blocks (EPB), the frames | in capture order |
| 6 | Custom block `stats` | at the end; absent when the writer was interrupted |

- IDB: link type 1 (Ethernet), snap length 262144 (the libpcap maximum; the pcapng value 0, "no
  limit", makes Apple's libpcap 1.10.1 reject every frame), options `if_name` (the host interface
  name, e.g. `cap0`), `if_tsresol` = 9 (stamps in ns) and, when the port's MAC was read from
  sysfs, `if_MACaddr` (code 6, the 6 octets of the port's MAC). Frames whose source MAC is that
  MAC were sent by the capturing host. A file without the option (or with one that is not 6
  octets) has no MAC for the interface. Only the captures of 0.1.0 can hold such frames: the capture
  recorder leaves them out.
- EPB: interface id, 64-bit time stamp in ns (as `if_tsresol` = 9), captured length, original
  length (above the captured one only for a frame that `pack` took from a capture that had cut it), the
  frame bytes from the destination MAC to the end of the payload
  (no preamble, no FCS, as the card delivers them).
- Every block is written and flushed whole, so a file whose writer was interrupted stays readable
  up to its last block.

### Custom block

Block type `0x00000BAD` (pcapng section 4.8: a custom block that tools re-saving the file may
copy, section 5.2).

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | block type `0x00000BAD` |
| 4 | 4 | block total length |
| 8 | 4 | Private Enterprise Number (PEN), u32 = 0 |
| 12 | 2 | `kind` u16: 1 `meta`, 2 `table`, 3 `stats` |
| 14 | 2 | `reserved` u16 = 0 |
| 16 | ... | TLVs |
| end − 4 | 4 | block total length (repeated) |

- PEN 0 is a placeholder: the format has no IANA-registered Private Enterprise Number (pcapng
  section 5.1) yet, so a tool that decodes custom blocks by PEN does not recognise ours.
- TLV: `tag u16`, `flags u16 = 0`, `len u32` (length of the value in bytes, without padding),
  `value`, padding with zero bytes to a multiple of 4. The length is u32 because a table can exceed
  64 KiB (a table of 4096 VLs, 4096 ports and 16,384 schedule entries, the capacities
  of softes664 on its board, is 426,048 bytes).
- A reader skips unknown tags and blocks of unknown `kind`; a later writer may add both without
  changing the format version.
- A tag that is absent means "unknown" (e.g. no tag 5: timer rate unknown).
- A known tag whose value has the wrong length (or tag 9, 14 or 15 another value than 0/1) is an
  error naming the block and the tag; `meta` tag 1 other than 1 is an error naming the version.

#### `meta` (kind 1)

| Tag | Type | Unit | Value |
|---|---|---|---|
| 1 | u16 | - | format version, = 1 |
| 2 | i64 | ns, UTC since 1970-01-01 | start time of the capture |
| 3 | UTF-8 | - | name of the End System that was captured (`board` in `info --json`) |
| 4 | UTF-8 | - | free note |
| 5 | u32 | ticks per ms | timer rate of the board (`tpm`, console `run tpm`) |
| 6 | bytes | - | network per interface: one byte per interface id, `'A'` (0x41), `'B'` (0x42) or `'?'` (0x3F, unknown; any other byte reads as unknown); the reader uses it only for a channel none of whose frames names a network in its source MAC |
| 7 | i64 | ns | the board's own Lb (start tolerance) of network A |
| 8 | i64 | ns | the board's own Lb of network B |
| 9 | u8 | - | Lb source: 0 manual (typed in by hand; nothing writes it now, the sample `tests/data/sabre_tx100.scope.pcapng` has it), 1 console |
| 10 | i64 | ns | `late_max` (the board's own worst lateness) of network A |
| 11 | i64 | ns | `late_max` of network B |
| 12 | u32 | periods | expected period count of the run (console `periods`) |
| 13 | u32 | Mb/s | link speed |
| 14 | u8 | - | origin: 0 captured (same as an absent tag), 1 packed by `pack` from a trio or from a capture of another program (the file has no capture statistics; the viewer shows no drops for it) |
| 15 | u8 | - | who stamped the frames: 0 the capture cards (same as an absent tag), 1 the computer. A reader refuses a file with 1: such times are too coarse to judge the schedule by (any program that reads pcapng shows its frames). A writer leaves the tag out, and the number stands for nothing else |

- Tags 7 to 11 hold what the board said; a reader only shows them. `pack` writes them from the
  board's console log, when it has one.
- Lb and `late_max` are signed (the console gives them as signed 32-bit ticks;
  `ns = ticks · 1e6 / tpm`).
- Tag 12, and `periods` of `NAME.user.json`, are shown by `info` and used for nothing else.
- Link speed precedence when the viewer computes wire time: `speed_mbps` of the agent's note, to which the cards
  were set, tag 13 or console `run speed`, else the table header; without any of them there is no wire time.

#### `table` (kind 2)

| Tag | Type | Unit | Value |
|---|---|---|---|
| 1 | bytes | - | the raw configuration table (format version 5 or 6, big-endian, as the board read it) |

- A table that cannot be read (wrong magic or version, shorter than its counts) does not stop the file from
  opening: its frames are shown, and the viewer and `info` give the reason. `pack` copies
  the table's bytes as they are, so the packed file opens the same way.

#### `stats` (kind 3)

| Tag | Type | Unit | Value |
|---|---|---|---|
| 1 | u64 per interface | frames | frames written per interface, in interface id order |
| 2 | u64 per interface | frames | frames dropped per interface (capture drops), in interface id order; of a capture made with the recorder the same sum as in "The files of a capture" |
| 3 | i64 | ns, UTC since 1970-01-01 | stop time of the capture |
| 4 | i64 per interface | ns | port clock minus interface 0's clock, read during the capture once every interface has had a frame, in interface id order (the first is 0) |
| 5 | i64 per interface | ns | the same, read after the streams of all ports have ended |
| 6 | u64 | ns | error of one reading, either way: the largest of all readings of tags 4 and 5 |

- Tags 4 to 6, the offsets of the port clocks: a frame's stamp comes from the hardware clock of the
  port that captured it, and the clocks of two ports need not agree. The program that captures
  writes the three tags, all or none, and only for a capture of two or more ports that all had a
  frame and whose clocks it could read. The stamps in the file stay as the ports gave them. `pack`
  writes none.
- The reader takes the offset of interface `i` as `tag 4 + (tag 5 − tag 4) / 2`, with the error
  `tag 6 + |tag 5 − tag 4| / 2` rounded up (interface 0: both 0), and subtracts it from the stamps
  of the interface, except those of frames sent by the capturing host (`if_MACaddr`), whatever the
  error; the viewer and `info` show the largest one
  ([guide.md](guide.md#what-a-recording-says-of-itself)).
- A port may set its clock anew when its link comes up. Tag 4 is read after the first frames, so the
  links are up by then; a link lost and back later in the capture is not covered: the clock may jump,
  and neither tag says when.
- The offsets count as not recorded when one of the three tags is absent or a list does not have
  one value per interface, and when an offset would move a stamp out of the range of possible ones. Such a file
  opens as before, each interface on its own clock, and the viewer says so when frames were received on both networks.

### Truncated and interrupted files

- A file cut in the middle of a block (power loss, killed writer, partial copy) is read up to the
  last whole block; the viewer and `info` give the number of frames read.
  A block whose length field is impossible (under 12, not a multiple of 4, past the end) or whose
  trailing length differs is treated the same way: the file is read up to the block before it.
- A frame stamped after 2^62 ns (year 2116) or before -2^61 ns (a corrupt timestamp) is left out
  of the run, with a mark of a lost link before it, as times worked out from it would overflow `i64`; the viewer and `info`
  give the number of such frames.
- A file without the `stats` block (the writer was stopped before `finish`) is not an error; frame
  counts, drops per interface and the offsets of the port clocks are then unknown.
- `stats` tag 2 is written only when the drops of every interface are known; the viewer shows
  drops as "unknown" without it (or without the `stats` block), and names each network
  with drops above 0. A file made by `pack` (`meta` tag 14 = 1) has frame counts only and
  shows no drops at all. With fewer values than interfaces in tag 2, the drops of those without one are
  unknown.

### What other tools show

- Programs that read pcapng show the file as a normal capture: all frames, the interface names and the ns
  stamps. Our custom blocks are not decoded (PEN 0 has no dissector); a program may print a message for
  each of them.
- Saving the file again with such a program drops our custom blocks:
  the result has the frames but no `meta`, `table` or `stats`, so the viewer shows the frames
  alone until `pack --table` adds the table again; the rest is lost. Keep the original
  file.
