<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# Trio input format

Before the capture agent existed, a board run left three files per test case: a classic pcap of
the board link, the configuration table the board ran and the board's console log. `view` opens
such a trio through its `.pcap`, and `pack` turns it into one `*.scope.pcapng` file
(`file-format.md`). This document describes the three files and the frame fields the viewer reads.

| File | What |
|---|---|
| `<case>.pcap` | capture of the board link |
| `<case>.table.bin` | configuration table the board ran (binary, format version 5) |
| `<case>.console.log` | board console |

The files come from the transmit test of softes664, the software End System this viewer is made for.
The sample `tests/data/tx_100.*` is such a trio.

A board run's folder holds the same three files under other names, which carry
the table file's `.bin`:

| File | What |
|---|---|
| `<case>.bin.pcap` | capture of the board link |
| `tables/<case>.bin` | configuration table |
| `<case>.bin.log` | board console |

The folder also holds files the viewer does not read, among them the messages of
the capture program, which are never taken as the console log. For a pcap named
`<case>.bin.pcap`, the viewer looks for the table as `<case>.table.bin`, then
`tables/<case>.bin`, and for the console log as `<case>.console.log`, then `<case>.bin.log`; the
trio name wins when both exist. For a pcap whose name does not end in `.bin.pcap`, only the trio
names are tried. `pack` writes `<case>.scope.pcapng` in both layouts.

`pack` also takes a pcapng in place of the pcap and looks for the table and the
console log under the same names. It reads one little-endian section with Ethernet interfaces and the
frames in Enhanced Packet Blocks; each interface becomes a channel. A file with frames in a Simple
Packet Block or in the obsolete Packet Block is refused, by `view` and `info` too
(draft-ietf-opsawg-pcapng-06, sections 4.3 and 4.4 and appendix A). `pack` refuses a `*.scope.pcapng`,
which is packed already.

## Capture (pcap)

- Taken on a capture card with hardware time stamps; only the frames with the MAC address of the board
  as their source.
- Time stamps: **hardware receive stamps of the card**, every frame, in ns (classic pcap magic
  `0xA1B23C4D`, seconds and nanoseconds; draft-ietf-opsawg-pcap-09, section 4). At 100 Mb/s two
  minimum frames sent back to back are 6720 ns apart, their wire time (see below), and the card's
  stamps show exactly that distance.
- A pcap does not say how many frames the capture dropped, so a trio always has the warning "lost
  frames unknown" (`guide.md`, "Checks not done").
- The card clock is not synchronised to the board (`adapter_unsynced`, no PTP): the stamps give
  exact distances between frames, but not the board's own time. Slot times are fitted to the
  capture (offset and drift; tx_100: drift −0.16 ppm, residual spread 1570 ns).
- The stamp is taken as the start of the preamble: the frame on the wire runs from the stamp for
  preamble and SFD, captured bytes, FCS and inter-frame gap.
- Each port of the card has its own clock: stamps of network A and network B taken on two ports
  are not on one time base, so the A/B skew from raw stamps is approximate.
- **Assumption on the port-clock offset:** the two port clocks differ by less than half the SN
  cycle of every VL on both networks. A VL's SN cycle here is the shortest time 255 consecutive
  frames of that VL take on the table (from any of its entries to the entry 255 frames later),
  not 255 average frame intervals: 255 ms at one frame per ms spread evenly (half: 127.5 ms),
  1020 ms for tx_100's 4 ms VL (half: 510 ms), but only 927 ms (half: 463.5 ms) for a VL with
  32 frames bunched at 0–31 ms of each 128 ms period. On the card the trio was taken with (an
  Intel I340), both port clocks start from host time when the driver loads and run off one
  oscillator, so their offset is expected well below that. The viewer phases the channel of the
  other network by pairing each frame with the copy of the same VL and SN on the reference
  channel (A when it has a schedule, else B; raw stamps of the two ports never decide which
  channel is the reference or which capture started first) less than that distance away; this
  window only tells which SN cycle a copy belongs to; a copy farther away is from another SN
  cycle and is never paired.
  Frames with no copy that near (the other capture started later, or its link was down) pair
  nothing; no pair at all gives `PhaseAmbiguous`. If the offset were larger, pairs from the wrong
  SN cycle could be taken (or the right ones left out). The assumption is for files that do not
  hold the offset, as a trio never does; a capture file may hold it (`file-format.md`, "`stats`"),
  and its stamps are then put on one time base first.
- Link type 1, Ethernet (`LINKTYPE_ETHERNET`, draft-ietf-opsawg-pcaplinktype-18), snap length
  262144: frames are not cut.
- Each record holds the frame bytes from the destination MAC to the end of the payload. **No FCS**
  (the card strips it), no preamble, no inter-frame gap. These are added from the frame length to
  get the time on the wire: preamble 7 B and SFD 1 B, FCS 4 B, inter-frame gap 12 B (ARINC
  Specification 664 P7-1, section 3.2.4.2 and Figure 4-2).

## Frame fields used

Source of the VL fields: ARINC Specification 664 P7-1.

- MAC destination: the 32-bit constant field in bytes 0..3, the 16-bit Virtual Link identifier in
  bytes 4..5 (section 3.2.5.1, Figure 3-10).
- MAC source: the network in its last byte, the 3-bit Interface_ID above five zero bits: 0x20 =
  network A, 0x40 = network B (section 3.2.5.2, Figures 3-11 and 3-12). The frame checks also
  compare its constant fields: the first three bytes `02:00:00` and the five zero bits.
- IPv4 header (20 B): identification and fragment flags/offset (large messages are fragmented);
  for the frame checks also the header length, the total length, the header checksum and the
  destination address.
- UDP header (8 B): source and destination ports, compared with the table's transmit ports of the
  VL.
- Sequence number: one octet just before the FCS (section 3.2.6.1), so the last byte of the
  captured record.

The frame checks are described in `guide.md`, "Frame checks".

## Configuration table

- Binary, big-endian, magic `0x45534354` (`ESCT`), format version 5. The decoder is
  `crates/scope-decode/src/table.rs`. A table of another format version, the older version 4 among
  them, is not read ("table format version 4, expected 5").
- Holds: link speed, VLs (id, Lmax, BAG, networks), ports (UDP ports, mode, destination, message
  size), schedule entries (time in us, VL, action TX/RX) of one period of 128 ms. An entry at
  128,000 us or later makes the table unusable ("table entry N at T us is outside the 128 ms
  period"), as do a wrong magic or version and a table shorter than its counts: the run still
  opens, its frames shown as channels without slots, with a red run-wide warning naming the table
  file and the reason.
- Header, 64 bytes (offsets from its start): magic (0), format version (4, u16), header size 64
  (6, u16), total size (8, u32: 64 + 16 × VLs + 56 × ports + 8 × entries), CRC-32 of IEEE 802.3
  over bytes 16 to total size − 1 (12, u32), the VL, port and entry counts (48 and 50, u16; 52,
  u32) and the offsets of the VL and port records (56 and 60, u32); the schedule entries follow the
  port records. A table whose header size, total size, CRC or record offsets disagree is still
  read, its records at the offsets written; the viewer does not show these departures.
- Fields the frame checks use (offsets from the start of the VL or port record; `guide.md`,
  "Frame checks"):
  - VL bytes 0–1 and 6, VL ID and direction (1 transmit): a VL listed more than once is checked
    against its first transmit record;
  - VL bytes 2–3, Lmax: the longest frame of the VL with its FCS, bytes;
  - port bytes 4–5 and 13, the index of the port's VL record and its direction: the transmit
    ports of a VL are those of its first transmit record;
  - port bytes 6–7 and 8–9, source and destination UDP port;
  - port bytes 10–11, `User_Defined_ID` of the End System a unicast destination names;
  - port byte 12, port mode: 1 sampling, 2 queuing, 3 SAP (service access point); a SAP port's
    partition gives each message its destination, so only its source UDP port is compared and any
    destination address is allowed;
  - port byte 17, kind of destination: 1 multicast, sent to `224.224.<VL ID high>.<VL ID low>`; 2
    unicast, sent to `10.<User_Defined_ID high>.<User_Defined_ID low>.<partition>` of bytes 10–11
    and 18; 0 for a transmit SAP port; any other value allows any destination address;
  - port byte 18, the partition a unicast destination names.
- Fields read but not used by the viewer (offsets from the start of the header or port record):
  - header bytes 44–45, `User_Defined_ID` of the End System: bytes 3–4 of the source MAC
    `02:00:00:<high>:<low>:<interface byte>` and bytes 1–2 of the IP source address;
  - port bytes 2–3, queue depth: how many messages the port queue holds, from 1 up to the maximum
    for a queuing or SAP port, 0 for a sampling port;
  - port byte 15, the partition of the End System the port belongs to, 0 to 31; for a transmit
    port the source partition of its VL; the last byte of the IP source address
    `10.<User_Defined_ID high>.<User_Defined_ID low>.<partition>`;
  - header bytes 16–19 and 20–23, configuration and BSP identification; bytes 24 to 26, the
    reaction to late schedule entries, the count of late entries that triggers it and the
    accident reset limit; bytes 46 and 47, IPv4 TTL and TOS of the VL frames;
  - VL bytes 9 to 11, sub-VL count, source partition and reassembly slots; port byte 16, the
    sub-VL of a transmit port; port bytes 24 to 55, the port name (ASCII, then zero bytes).
- **Every frame has its own TX entry**, fragments included: tx_100's VL 19 has 32 TX entries
  per period (4 ms apart), so the two fragments of one 2000-byte message take two slots one BAG
  apart.

## Board console

- Timer rate, start tolerance Lb and the board's own worst lateness (`late_max`), which the
  capture cannot give. The viewer shows Lb and `late_max` as the board's values; it judges late
  frames by the jitter it computes from the table (`guide.md`, "Slots, lateness and misses").
- Lines `es_tx_run: <kind> key=0x<hex> ...`. The summary is the lines from the first `run` line
  to the first `done` line; summary lines before or after it are not read. `run` gives the timer rate `tpm` (ticks per ms;
  tx_100: `tpm=0x00000bb8`, 3000, one tick 1/3 us), `speed` and `periods`.
- Lb and `late_max` are **per network** (`net net=0` A, `net net=1` B) and **signed** 32-bit values
  in timer ticks: `ns = ticks · 1e6 / tpm`. tx_100: network A `late_max=0x1d lb=0x249` (9,666 ns;
  195,000 ns), network B `late_max=0x0 lb=0x72` (0; 38,000 ns).
- An Lb or `late_max` beyond ±128 ms (one table period; a corrupt console line or `meta` block)
  is taken as unknown, with one `LimitsImplausible` run warning.
