<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# Capture file format (`*.scope.pcapng`)

Format version 1, 2026-12-11. The file is a standard pcapng file (one section) with three custom
blocks of our own around the frames. Any pcapng reader shows the frames; our blocks carry what the
viewer needs besides them: the run's metadata, the configuration table and the end-of-capture
statistics.

Source of the pcapng terms below (block types, option codes, field meanings): the IETF draft
"PCAP Now Generic (pcapng) Capture File Format", draft-ietf-opsawg-pcapng-06.

## Byte order

- Written little-endian (Section Header Block byte-order magic `0x1A2B3C4D`, pcapng section
  4.1, stored as `4D 3C 2B 1A`).
- Our reader accepts little-endian sections only, also in the pcapng of another program; a big-endian
  section is an error naming the reason.
- All integers below are little-endian, except the raw table bytes, which stay as the board read
  them (the table itself is big-endian, `trio-format.md`).

## Block order

| # | Block | When |
|---|---|---|
| 1 | Section Header Block (SHB), option `shb_userappl` = `softes664-scope <version>` | always |
| 2 | Custom block `meta` | always |
| 3 | Custom block `table` | when the run has a table (absent from a capture without one, `capture --speed`; optional in `pack`) |
| 4 | Interface Description Block (IDB), one per interface | always, before the first frame of that interface |
| 5 | Enhanced Packet Blocks (EPB), the frames | in capture order |
| 6 | Custom block `stats` | at the end; absent when the writer was interrupted |

- IDB: link type 1 (Ethernet), snap length 262144 (the libpcap maximum; the pcapng value 0, "no
  limit", makes Apple's libpcap 1.10.1 reject every frame), options `if_name` (the host interface
  name, e.g. `cap0`), `if_tsresol` = 9 (stamps in ns) and, when the port's MAC was read from
  sysfs, `if_MACaddr` (code 6, the 6 octets of the port's MAC). Frames whose source MAC is that
  MAC were sent by the capturing host. A file without the option (or with one that is not 6
  octets) has no MAC for the interface. A capture made with the capture recorder holds no frame that its
  own computer sent; the files of 0.1.0 may.
- EPB: interface id, 64-bit time stamp in ns (as `if_tsresol` = 9), captured length = original
  length (frames are not cut), the frame bytes from the destination MAC to the end of the payload
  (no preamble, no FCS, as the card delivers them).
- Every block is written and flushed whole, so a file whose writer was interrupted stays readable
  up to its last block.

## Custom block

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
  64 KiB (a version 5 table of 4096 VLs, 4096 ports and 16,384 schedule entries, the capacities
  of softes664 on its board, is 426,048 bytes).
- A reader skips unknown tags and blocks of unknown `kind`; a later writer may add both without
  changing the format version.
- A tag that is absent means "unknown" (e.g. no tag 5: timer rate unknown).
- A known tag whose value has the wrong length (or tag 9, 14 or 15 another value than 0/1) is an
  error naming the block and the tag; `meta` tag 1 other than 1 is an error naming the version.

### `meta` (kind 1)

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
| 12 | u32 | periods | expected period count of the run (console `periods`, or `capture --periods`) |
| 13 | u32 | Mb/s | link speed |
| 14 | u8 | - | origin: 0 captured (same as an absent tag), 1 packed by `pack` from a trio or from a capture of another program (the file has no capture statistics; the viewer shows no drops for it) |
| 15 | u8 | - | who stamped the frames: 0 the capture cards (same as an absent tag), 1 the computer. A reader refuses a file with 1: such times are too coarse to judge the schedule by (any program that reads pcapng shows its frames). A writer leaves the tag out, and the number stands for nothing else |

- Tags 7 to 11 hold what the board said; a reader shows them and judges nothing by them (a late
  frame is told by the table, `guide.md`, "Slots, lateness and misses"). `pack` writes them from the
  board's console log, when it has one. The capture agent does not write them.
- Lb and `late_max` are signed (the console gives them as signed 32-bit ticks;
  `ns = ticks · 1e6 / tpm`).
- Tag 12 (console `periods`, or `capture --periods`): the run is that many periods of TX entries
  from its first frame's entry on, so a run that starts at entry `s` ends with entries `0..s` of
  period `periods`. The count is kept when the run's slots stay within about a million (all channels
  together), or within 16 times the periods the frames of its fullest channel fill, and at most 24 h
  of periods: a board that stopped early (on one link or all) keeps the count, so its missing frames
  are listed. A larger count is not used (a `PeriodsDropped` warning names it): slots then cover the
  capture only.
- Link speed precedence when the viewer computes wire time: table header, else console `run speed`,
  else tag 13; none of them gives no wire time and a `SpeedUnknown` warning. A capture without a
  table has its speed in tag 13 alone.

### `table` (kind 2)

| Tag | Type | Unit | Value |
|---|---|---|---|
| 1 | bytes | - | the raw configuration table (format version 5, big-endian, as the board read it) |

- A table that cannot be read (wrong magic or version, shorter than its counts, an entry at
  128 ms or later) does not stop the file from opening: its frames are shown as channels without
  slots, with a red run-wide `TableUnusable` warning naming the file and the reason. `pack` copies
  the table's bytes as they are, so the packed file opens the same way.

### `stats` (kind 3)

| Tag | Type | Unit | Value |
|---|---|---|---|
| 1 | u64 per interface | frames | frames written per interface, in interface id order |
| 2 | u64 per interface | frames | frames dropped per interface (capture drops), in interface id order. The capture agent writes the sum of `isb_ifdrop` and `isb_osdrop` of the recorder's file: frames that the card or the socket dropped, and those the card found damaged, of which one can count more than once |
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
  of the interface, except those of frames sent by the capturing host (`if_MACaddr`). With an error
  above 10 000 ns on any interface no offset is used, and the run gets a
  `ClockOffsetUnusable { error_ns }` warning with the largest error.
- A port may set its clock anew when its link comes up. Tag 4 is read after the first frames, so the
  links are up by then; a link lost and back later in the capture is not covered: the clock may jump,
  and neither tag says when.
- The offsets count as not recorded when one of the three tags is absent or a list does not have
  one value per interface. Such a file opens as before, each interface on its own clock: the time
  between the copies of a frame on networks A and B is then not measured, and the run gets a
  `CopySkewUnchecked` warning when frames were received on both and the table sends a VL on both.

## Truncated and interrupted files

- A file cut in the middle of a block (power loss, killed writer, partial copy) is read up to the
  last whole block; the run gets a `FileTruncated { frames }` warning with the number of frames read.
  A block whose length field is impossible (under 12, not a multiple of 4, past the end) or whose
  trailing length differs is treated the same way: the file is read up to the block before it.
- A frame stamped after 2^62 ns (year 2116) or before -2^61 ns (a corrupt timestamp) is left out
  of the run, which gets a `StampsDropped { n }` warning; its slot times would overflow `i64`.
- A file without the `stats` block (the writer was stopped before `finish`) is not an error; frame
  counts, drops per interface and the offsets of the port clocks are then unknown, and the run gets
  the warnings below that say so.
- `stats` tag 2 is written only when the drops of every interface are known; the viewer shows
  drops as "unknown" without it (or without the `stats` block), and a red warning per interface
  with drops above 0. A file made by `pack` (`meta` tag 14 = 1) has frame counts only and
  shows no drops at all. Either way the run gets one `DropsUnknown { partly: false }` warning. A tag
  2 with fewer values than interfaces gives a `DropsUnknown { partly: true }` warning for each
  interface without one.

## The files beside a capture

`softes664-scope capture` can fetch more files of the same capture, one for each network. None of them is
in the format of this page.

| File | Made by | What it is |
|---|---|---|
| `<name>-A.pcap`, `-B.pcap` | `--pcap` | classic pcap, stamps in ns, link type 1: the frames of this interface with the bytes and stamps they have in the `.scope.pcapng` |
| `<name>-A.pcapng`, `-B.pcapng` | `--recording` | the capture recorder's own file, unchanged ([capture-recorder.md](capture-recorder.md#what-is-in-the-file)); `.failed` after the name when it is not whole |

The recorder writes a snap length of 0, "no limit". Programs with Apple's libpcap 1.10.1 reject every frame
of such a file; the pcap of `--pcap` serves them.

## What other tools show

- Programs that read pcapng show the file as a normal capture: all frames, the interface names and the ns
  stamps. Our custom blocks are not decoded (PEN 0 has no dissector); a program may print a message for
  each of them.
- Saving the file again with such a program drops our custom blocks:
  the result has the frames but no `meta`, `table` or `stats`, so the viewer shows it as frames
  without a schedule until `pack --table` adds the table again; the rest is lost. Keep the original
  file.
