<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# The capture analyzer

`scope-analyze` judges a transmit test of an End System (ES) from its configuration table and the
captures of its links on networks A and B. One run judges the capture of one network, another kind of run
compares the two: whether each frame of a VL on both networks is on both, the same and at nearly the same
time. Each run prints plain lines for a machine to read and ends with `PASS`, `FAIL` or one `ERROR` line.
**A recording of both networks is right only when all three runs end with `PASS`**: A, B and the comparison.

**It is an aid for development. It is not a qualified tool, and its verdict is no evidence for a
certification.**

A run on one capture judges its inputs (sections "The table", "The capture" and "Limits"), the frames of
the End System (TOR-TXCAP-030 to 040, 043 and 101), their places in the schedule (050), their times (091,
094 and 095) and their sequence numbers across a loss of the link (077), and it prints the values of the
run. What the comparison judges stands in section "The comparison of A and B".

`TOR-TXCAP-nnn` is the number of a requirement for this tool. Each check has the number of its
requirement, and this page mostly gives the three digits alone. The documents with the requirements
are not published here; what each check does is told below.

**The verdict holds only for full traffic**: a capture taken while the test program of the End System
fills every transmit port before every TX entry of its VL, so that every TX entry has a frame. With
other traffic an End System may rightly leave an entry without data unused. The analyzer takes that
for a missing frame: 050 fails at each frame that then lies on an entry of another VL, also far from
the unused one (there may be none: section "Pauses and placement"), 094 and 095 fail where the times
no longer fit, and 077 fails when the unused entry lies in a pause. On a VL with several sub-VLs 101
fails when a sub-VL has nothing to send. The capture does not show whether the traffic was full;
whoever runs the test has to see to it.

**How to get it.** The program is in every archive of
[Releases](https://github.com/softes664/softes664-scope/releases/latest), beside `softes664-scope`: leave
the two in one folder, and the viewer starts it by itself when you open a recording with its table
([guide.md](guide.md#the-analyzers-result)). The one in the archive `linux-x86_64-musl` is static (TOR-TXCAP-001): it needs no library of the machine it
runs on.

Or build it from a checkout, for the machine at hand:

```
cargo build --manifest-path crates/scope-analyze/Cargo.toml --target-dir target/analyzer \
    --release --locked        # target/analyzer/release/scope-analyze
```

The static program for Linux x86-64 is built on any machine with `zig` and `cargo-zigbuild`
([how to install them](../CONTRIBUTING.md#build-from-source)):

```
tools/build-agent.sh scope-analyze     # builds, prints the path of the program
```

## Command line

```
scope-analyze --table <file> --capture <file> --net <A|B> [--result <file>]
scope-analyze --table <file> --capture-a <file> --capture-b <file> [--result <file>]
```

- `--table`: the configuration table. `--capture`: the capture. `--net`: the network judged, `A`
  or `B`. This run judges one capture of one network.
- `--capture-a`, `--capture-b`: the captures of networks A and B. One of these options makes the run the
  comparison, which takes neither `--capture` nor `--net`.
- `--result`: also write what the run found to this new file, for a program to read (section "The
  result file"). It changes nothing of the output.
- Each option of the run is given exactly once, `--result` at most once, in any order. The word after an option is its value,
  whatever it holds. Any other word, `--net=A` or a path alone among them, is an unknown option.
- A relative path is taken from the working folder.
- There is no option for the version: it is the first line of every output.

A word that a line of the output could not show as given is an input error: one that is not UTF-8,
or holds a backslash or a control character (U+0000 to U+001F, U+007F to U+009F). So is a path that
begins with `unreadable` and a blank, since its line would read as that of a file that cannot be
read; with `./` before it the same file is taken. Where such a word is printed, each byte of a
refused character, each byte that is not UTF-8 and that blank is written as `\x` and two lower-case
hex digits: a line feed as `\x0a`, a backslash as `\x5c`, U+0085 as `\xc2\x85`, the blank as
`\x20`. Every other character is printed as given.

## Output

All output goes to standard output; nothing to standard error. A run on the sample table and a
capture of the same traffic in the form of section "The capture", in which 200 frames are missing at
one loss of the link and the sequence number of one frame is changed:

```
$ scope-analyze --table tx_100.table.bin --capture tx_100.pcapng --net A
tool 0.6.0
option net=A
input table tx_100.table.bin
input capture tx_100.pcapng
FAIL TOR-TXCAP-040 frame 1500 1796919298.952272512 sequence number 231 is not 230, the successor of 229 of the frame of VL 17 before it, frame 1496
FAIL TOR-TXCAP-040 frame 1503 1796919298.960272672 sequence number 231 is not 232, the successor of 231 of the frame of VL 17 before it, frame 1500
value skipped=0
value setup card=8086:150e mode=adapter stamp_acc_ns=2000 timebase_ppb=5000 evidence=VP-TX/CAP-1/example agent=0.3.1 config_sha256=cc2adcc1c90e4c19dacd06731cff26df7fc32a9bf66d556f6e4ef6125eb7988e
value opening entry=0 time_us=0
value losses=1 first=0 last=0 damaged=0
value pause before=800 after=801 losses=1 pause_ns=457999280 entries=200
value vl vl_id=0x0011 frames=583 entries=640 spread_ns=1086
value vl vl_id=0x0012 frames=291 entries=320 spread_ns=1091
value vl vl_id=0x0013 frames=1166 entries=1280 spread_ns=1565
value rate_ppb=-158.42
value j_ns=196960 limit_ns=200961
value spread_ns=1565
FAIL
```

The same traffic without these two changes gives no failure line and ends with `PASS`.

1. `tool <version>`.
2. One `option net=<value>` line for each `--net` with a value, in the order of the command line,
   also when the value is neither `A` nor `B`.
3. One `input <role> <path>` line for each file given, the role being the name of its option, in the
   order `table`, `capture`, `capture-a`, `capture-b`; `input <role> unreadable <path>` when the file
   cannot be read or is no regular file (a folder, a device, a pipe). The path is the rest of the line.
4. Then either one `ERROR <cause>` line, or the failure lines, the value lines and the verdict,
   `PASS` or `FAIL`.

The first lines are complete before any refusal: every file given is read. An option without a
value has no line, and `--result` never has one. The two sections below are those of a run on one capture; the lines of the comparison
stand in section "The comparison of A and B".

### Failure lines

A failure line is `FAIL TOR-TXCAP-nnn <place> <text>`, `TOR-TXCAP-nnn` naming the check. The place
is `run` or `frame <record from 1> <stamp>`, the stamp in seconds with 6 decimals for a capture
stamped in microseconds and 9 for nanoseconds. In the texts 050, 077, 091 and 094 write a VL id in
hex (`VL 0x0013`), the frame checks in decimal (`VL 19`).

A check has one line per place: several failures at one place make one line, their texts joined by
`; `. A check that lost its input to another's failure, in whole or in part, prints `FAIL
TOR-TXCAP-nnn run not judged: TOR-TXCAP-mmm failed`, a line of its own, naming the lowest such check
that has a failure line; it still prints its failures at the places it could judge. When no such
check has a failure line, the check fails at the run and names the one it lost its input to. Failure
lines are sorted by check, then by place (run, then frame). `PASS` comes only when every check ran,
none failed and no step could hide a missing frame (section "A step that could hide a missing frame").

When a failure of 091 keeps the analyzer from taking a placement (section "What a capture needs to be
judged"), it judges only 030 to 034, 039, 040 and 091. The other checks have no line then, not even one
of `not judged`, and the run ends with `FAIL`. A capture without a frame of the End System has no
placement either, but there every check is judged, and 050 fails at the run.

### Value lines

The values of the run, in this order, printed whether checks failed or not, and never after an input
error. Section "Pauses and placement" says what a pause, an entry, a spread and the rate are.

| Line | Value |
|---|---|
| `value skipped=<n>` | the records of the capture that are no frames of the End System |
| `value setup <fields>` | the seven fields of the set-up line of the capture, as given |
| `value opening entry=<i> time_us=<t>` | the entry of the first frame of the End System: its index among the schedule entries of the table, from 0, and its time in the period, us |
| `value losses=<K> first=<n> last=<n> damaged=<D>` | the losses of the link in the whole capture, those before the first and those after the last frame of the End System, and the damaged frames counted while the link was lost. Without a frame of the End System all losses are `first` |
| `value pause before=<r> after=<r> losses=<n> pause_ns=<d> entries=<g>` | one line per pause, in file order: the records of the frames on both sides of it, the losses in it, the later stamp less the earlier one (it can be below 0) and the TX entries that went by in it, those of the two frames not counted |
| `value vl vl_id=<id> frames=<n> entries=<m> spread_ns=<s>` | one line per transmit VL of the network, in the order of the table: the frames of the End System with its destination address, whatever their EtherType; its TX entries from the first to the last frame of the capture, those of the pauses included; the spread of the frames on its entries |
| `value rate_ppb=<r>` | the rate, two decimals, `-` before one below 0 |
| `value j_ns=<J> limit_ns=<Ls>` | the limits of the run, ns (section "Limits") |
| `value spread_ns=<s>` | the spread of all frames of the End System |

Spreads are rounded up to whole ns, the rate to the nearest hundredth. Without a frame of the End
System there is no pause line, the opening is `none` (`value opening none`), and so are the entries,
the spreads and the rate. When a failure of 091 keeps the analyzer from taking a placement, the same
values are `none`; the pause lines are there, with `entries=none`.

## The table

The table is refused unless it is a configuration table of format version 6 in this form:

- the header: the magic, format version 6, header size 64, `total_size` equal to the length of the
  file and of the layout, the CRC-32, the records in their places without gaps;
- `late_reaction` 1 or 2, `late_m` and `accident_limit` at least 1, `speed` 10, 100 or 1000, bits 24
  and 25 of `mac_const` set, `ip_ttl` at least 1, `vl_count` 1 to 65534, `sched_count` 1 to 65535;
- every reserved byte 0;
- the fields of each record within their values:

| Record | Values |
|---|---|
| VL | `lmax` 64 to 1518; `dir` 1 (transmit) or 2 (receive); `bag_ms` a power of 2, 1 to 128; `networks` 1 to 3; transmit: `sub_vl_count` 1 to 4, `src_partition` 0 to 31, `rx_slots`, `integrity`, `redundancy` and `skew_max_ms` 0; receive: `sub_vl_count` and `src_partition` 0, `rx_slots` 1 to 4, `integrity` and `redundancy` 1 (on) or 2 (off), `skew_max_ms` at least 1 with `redundancy` 1, else 0 |
| port | `mode` 1 (sampling), 2 (queuing) or 3 (SAP); `dir` 1 or 2; `vl_index` that of a VL record; `partition` 0 to 31; `max_msg` at least 1, queuing and SAP at most 8192; `queue_depth` 0 for sampling, else at least 1; `src_udp` at least 1 for transmit, 0 for receive; `sub_vl` 0 for receive; `rx_network` 0 for transmit, 0 to 2 for receive; the name 1 to 31 bytes of 0x21 to 0x7E, then bytes 0 |
| port, its destination | a transmit SAP port: `dst_udp`, `dst_kind`, `dst_user_id` and `dst_partition` 0; every other port: `dst_udp` at least 1 and `dst_kind` 1 (multicast, `dst_user_id` and `dst_partition` 0) or 2 (unicast, `dst_partition` 0 to 31, for a receive port its own partition) |
| schedule entry | `time` below 128000 us; `actions` 1 to 3; `vl_index` that of a VL record with the TX action, else 0xFFFF |

A table of format version 5 is refused too (`ERROR table format_version 5, expected 6`), though the viewer
still reads it.

`integrity`, `redundancy`, `skew_max_ms` and `rx_network` are settings of reception. Their values are checked
here and used for nothing else: they change no verdict on the frames.

A table in this form is refused when it breaks a rule between its records:

- two VL records with one `vl_id`;
- a port on a VL of the other direction;
- a transmit port that is a SAP port, whose partition is not `src_partition` of its VL, whose
  `sub_vl` is not below `sub_vl_count` of its VL, or, for sampling, whose `max_msg` is above
  `lmax` - 47 of its VL;
- two transmit ports of one VL with the same UDP ports and destination;
- a transmit VL without a transmit port;
- an entry whose time is not above that of the entry before it;
- a TX entry of a VL that is no transmit VL;
- a transmit VL without exactly 128 / `bag_ms` TX entries, or with one less than its BAG after the
  one before it, the last entry of a period and the first of the next included.

Left to the End System's own check of its table: equal port names, the destination End System and
the message size of receive ports, `rx_network` of a receive port against the settings of its VL,
`skew_max_ms` against the BAG, and every rule that needs a value of the board.

## The capture

The capture is a pcapng file (draft-ietf-opsawg-pcapng-06) of the capture recorder,
`softes664-capture-agent`, in the form below. Anything else is an input error, also a `*.scope.pcapng`
([file-format.md](file-format.md)) and the classic pcap of `capture --pcap`.

**How to get one.** `softes664-scope capture` brings the recording of each network, unchanged, and puts the
table of the same run beside it. The viewer's dialog does the same.

```
softes664-scope capture --host ssh://alice@capture-host --table es-1.bin --seconds 10 -o run
scope-analyze --table run.table.bin --capture run-A.pcapng --net A
scope-analyze --table run.table.bin --capture run-B.pcapng --net B
scope-analyze --table run.table.bin --capture-a run-A.pcapng --capture-b run-B.pcapng
```

Each network has a file and a run of its own. J, the limits, the lines of the VLs and the opening are
those of the network and may differ between the two. A capture given with the other network fails 030 at
every frame of the End System, unless an input error ends the run before. These two runs say nothing of
the two copies of a frame on A and B, neither of their content nor of the time between them: that is the
third run. It repeats no check of the other two, so its `PASS` alone is no verdict on the End System.

- Take only a file without `.failed` after its name, from a `capture` that ended with status 0. A
  recording that ended early has no statistics block and is an input error.
- Drops are an input error too: `isb_ifdrop` and `isb_osdrop` have to be 0. A single frame with a wrong
  FCS counts there.
- What has to hold while the recorder runs (the whole machine reserved, a quiet port, the link up until
  `capture` has ended) is in [capture-recorder.md](capture-recorder.md#a-recording-for-the-capture-analyzer).

**What a verdict is worth.** The analyzer is an aid for development, and its verdict is no evidence for a
certification. It counts with `stamp_acc_ns` and `timebase_ppb` of the capture, whatever `evidence=` says,
and does not check them. The values in `packaging/capture-recorder.conf` are the largest ones we measured
(`evidence=engineering/...`), not bounds: when a stamp is less exact than its value says, the verdict can
be wrong.

The tests of the analyzer build captures of this form themselves
(`crates/scope-analyze/tests/common/pcapng.rs`). It has judged a recording of an
End System, fetched as above: 7591 frames on an I340 at 100 Mb/s, 2026-12-25, verdict `PASS`. That shows that it
reads the form, no more. On 2026-12-27 it took recordings of known frames from two ports of an I350. For one capture,
5600 frames per network at 100 Mb/s, all three runs ended with `PASS`. The comparison alone also passed for three
more, one of them at 10 Mb/s and one with a link lost on B; these are not sent as their table says, so the runs
on one network fail, as they should.

The blocks, in either byte order: one Section Header Block, one Interface Description Block, any
number of Enhanced Packet Blocks, one Interface Statistics Block that ends the file. Before, between and
behind the packets there may be any number of clock blocks: every Interface Statistics Block but the last.

| Block | Fields | Options needed | Options allowed |
|---|---|---|---|
| Section Header | version 1.0; section length -1 or the rest of the file | `shb_userappl` | `shb_hardware`, `shb_os` |
| Interface Description | link type 1 (Ethernet); reserved 0; snap length 0 or at least the largest `lmax` of the table + 18 | `opt_comment`, `if_hardware` | `if_name`, `if_tsresol` 6 or 9 (6 when absent), `if_fcslen` 0, `if_tsoffset` 0 |
| Enhanced Packet | interface 0; captured length equal to the original length and not above a snap length other than 0 | | `opt_comment`, `epb_dropcount` 0, `epb_flags` with bits 1, 5 to 8 and 11 to 31 clear |
| Clock block | interface 0; a stamp below 2^63 ns and above that of the clock block before it | `opt_comment` | none |
| Interface Statistics, the last | interface 0 | `opt_comment`, `isb_ifdrop` 0, `isb_osdrop` 0 | `isb_starttime`, `isb_endtime`, `isb_ifrecv`, `isb_filteraccept`, `isb_usrdeliv` |

- The two total lengths of a block are equal, a multiple of 4 and inside the file, and its fields,
  data and options fit in it. The list of options ends at the end of the block, after
  `opt_endofopt` or without it. No option stands twice or with another length than its type has.
  The values of padding bytes are not judged.
- `shb_userappl` is `softes664-capture-agent`, a blank and a version of 1 to 32 letters, digits,
  `.`, `+` and `-`.
- The comment of the interface is the set-up line, its fields in this order, parted by one blank:

  ```
  softes664-capture/1 card=C mode=adapter stamp_acc_ns=A timebase_ppb=T evidence=E agent=V config_sha256=H
  ```

  C is two groups of 4 lower-case hex digits joined by a colon and equal to `if_hardware`; A, the
  accuracy of the stamps, at most 1000000 ns; T, the accuracy of the rate of their clock, at most
  100000 ppb; E 1 to 64 letters, digits, `.`, `_`, `:`, `/` and `-`; V the version of
  `shb_userappl`; H 64 lower-case hex digits.
- The comment of a packet is `softes664-link/1 losses=N`: the N losses of the link, at least 1,
  between the packet before it and this one. The comment of the statistics is `softes664-link/1
  losses=K damaged=D`: all losses, at least the sum of the N, and the damaged frames counted while
  the link was lost.
- The numbers of these lines are decimal, without a leading zero, at most 4294967295.
- A stamp is below 2^63 ns and at most twice `stamp_acc_ns` below the largest stamp before it.
- A clock block is a reading of the card's clock against that of the host, the computer that records. Its
  comment, the fields parted by one blank, says that the host's clock was between P and Q when the card's
  clock showed the stamp of the block:

  ```
  softes664-clock/1 before_ns=P after_ns=Q link=L boot=U
  ```

  P and Q are decimal, without a leading zero, below 2^63, Q at least P and at most P + 10000; L is `up` or
  `down`; U, the boot of the host, five groups of 8, 4, 4, 4 and 12 lower-case hex digits joined by hyphens,
  the same in all clock blocks of the file.
- A file with clock blocks has `if_tsresol` 9. No packet behind a clock block has a stamp more than
  `stamp_acc_ns` below that of the block.
- Any two clock blocks fit the rates of the two clocks. With D the time between their stamps, and e(D) =
  D x (`timebase_ppb` + 50000) / (10^9 - `timebase_ppb`), rounded up, the time between them on the host's
  clock can lie from D - e(D) to D + e(D): Q of the later one less P of the earlier one is at least D - e(D),
  P of the later one less Q of the earlier one at most D + e(D).

Clock blocks are judged in every run and change no line of a run on one capture. A file without them can be
judged by itself, but not compared. `softes664-capture-agent` writes them from its version 0.2.0 on (its
document calls them readings of the card's clock); an analyzer before 0.3.0 refuses a file with them.

## Limits

These are the limits of a run on one capture. The comparison has none of them.

J is the transmit lateness of the network that the table allows: 40000 ns and the time that one
frame of each transmit VL of the network, of its `lmax` and 20 bytes more, takes at the speed of the
table, rounded down, at most 500000 ns. Ls, the limit of the spread of the frames of a VL, is
J + J x `timebase_ppb` / 10^9, the product rounded up, + 2 x `stamp_acc_ns`.

The run is refused when the table has no transmit VL on the network, or when Ls is not below the
least distance of two TX entries of one transmit VL of the network, over the end of the period too:
a missing frame could then not be told from a late one.

## Frame checks

A frame of the End System is a record of at least 12 bytes whose source address is `02:00:00`, the
table's user_id in two bytes, then `20` (network A) or `40` (network B). Every other record is
skipped and counted (`value skipped`). The frames are judged in the order of the file, never sorted
by stamp.

| Check | Fails at |
|---|---|
| 030 | a frame whose source address is that of the other network than `--net` |
| 031 | a frame whose destination address is not that of a transmit VL of the network, or whose EtherType is not 0x0800; one that ends before its EtherType (12 or 13 bytes) |
| 032 | a frame whose captured length is not 14 + max(46, IP total length + 1), or is, with the 4 bytes of the FCS, above `lmax` of its VL; one that ends before the end of its IP total length, byte 18 |
| 033 | a frame without a whole IPv4 header; one whose header has not version 4, header length 5 words, the TOS and the TTL of the table, protocol 17, the reserved flag and the DF flag 0 and a total length of 21 to 1499; one whose header does not sum up to 0xFFFF with its checksum |
| 034 | a frame whose IP addresses are not those of a transmit port of its VL, each frame by itself |
| 035 | the first fragment of a datagram with a wrong UDP header |
| 036 | a fragment that begins before the end of the one before it in its datagram, or that has more-fragments set and data of no multiple of 8 bytes above 0 |
| 037 | a frame with offset 0 whose identification is that of a datagram in progress |
| 038 | the frame that shows a part of a datagram missing |
| 039 | a frame with a padding byte other than 0 |
| 040 | a frame whose sequence number is not the next after that of the frame of its VL before it: n + 1, and 1 after 255 |
| 043 | the last frame of a datagram whose message no port allows |
| 101 | the first frame of a VL in a segment whose sub-VL is not the one whose turn it is |

A frame that fails 031 belongs to no VL. 030, 032 (without `lmax`), 033 and 039 judge it, the other
checks here leave it out. 032, 034 and 039 read the total length and the IP addresses at their places
whatever the version, header length and protocol, which 033 alone judges. The UDP header is read only
of a frame that counts as a fragment (section "Datagrams"), so of protocol 17. No check judges what a
message contains.

040 lets the first frame of a VL have any number, and so the first one after a pause (section
"Pauses and placement"), which 077 judges (section "Timing checks"). It judges each step by itself:
one wrong number fails at that frame and at the next, numbers shifted from a frame on fail once.

### Datagrams

A datagram is the fragments of one VL with the same IP addresses and identification; a message in one
frame is a datagram of one fragment. A frame counts as a fragment when it has a VL, version 4, header
length 5, protocol 17, a total length of 20 or more and the captured length that goes with it. Any
other frame fails at its own place by 031, 032 or 033 and is in no datagram: it neither begins nor
ends one.

The fragments of several datagrams may lie between each other. A datagram ends

- with its fragment that has more-fragments clear;
- at a pause in which a TX entry of its VL went by;
- before a frame with offset 0 and its VL, addresses and identification. That frame fails 037 and
  begins a new datagram.

After its end the identification may be used again at once. What went by in a pause is taken from the
placement (section "Pauses and placement"), from the nearest one when none fits.

A datagram is **complete** when its fragments run from offset 0 to one with more-fragments clear, none
of them beginning after the end of the one before it. Its length is the end of its last fragment. Any
other datagram is **cut**.

035 judges a datagram whose first fragment, that with offset 0, is in the capture. That fragment holds
at least 8 bytes after the IPv4 header, its IP addresses and UDP ports are those of one transmit port
of its VL, and with more-fragments set its UDP length is above the bytes it holds itself. Of a
complete datagram the UDP length is also that of the datagram, and the UDP checksum is 0 or right. A
byte that several fragments hold is taken from the last of them in the file. The exact length and the
checksum of a cut datagram are not judged.

043 looks for a transmit port of the VL with the IP addresses of the datagram and, when its first
fragment is in the capture, with its UDP ports. The message, the end of the datagram less 8 bytes of
UDP header, is at most `max_msg` of that port, and a datagram in fragments needs a queuing port.
Without the first fragment one such port is enough. A cut datagram is judged by the end of its last
fragment in the capture. A smaller message and a fragment smaller than the frame allows are no
failure.

### Sub-VLs

The table gives each transmit port its sub-VL. On a VL whose ports all have the same one, every frame
is of that sub-VL. On any other VL a frame is of the sub-VL of the port that the first fragment of its
datagram names by its IP addresses and UDP ports, also when that fragment fails a check. Without such
a fragment or port the sub-VL is unknown; so it is for a frame in no datagram.

038 fails at

- a fragment that begins after the end of the one before it in its datagram, its sub-VL known or not;
- the next frame of a sub-VL after a fragment of it with more-fragments set, when it is not of the same
  datagram: the last part is missing, or two datagrams of the sub-VL are mixed;
- the first fragment of a datagram in the capture, when its offset is above 0 and a frame of the sub-VL
  lies before it: the first part is missing.

The last two pass over frames of unknown sub-VL. A frame before a pause in which a TX entry of its VL
went by does not count for the frames after it.

101 judges the VLs whose ports have two sub-VLs or more. These take turns in rising order, one turn for
each frame of the VL, a fragment too, and for each of its TX entries that went by in a pause. A frame
of known sub-VL is compared with the last one of known sub-VL before it, also when that one was
wrong. Frames of unknown sub-VL take their turn and are not judged. Each VL has at most one line in
each segment.

101 rests on full traffic (see the beginning of this document): an End System passes over a sub-VL with
nothing to send, and 101 then fails although the End System is right.

### Checks without their input

Three of these checks can lose their input at a frame. They print `FAIL TOR-TXCAP-nnn run not judged:
TOR-TXCAP-mmm failed` and still judge the others:

| Check | Not judged by | When |
|---|---|---|
| 034 | 033 | a frame of a VL ends before the end of its IP addresses, byte 34 |
| 039 | 032 | a frame ends before the end of its IP total length, byte 18 |
| 043 | 035 | the first fragment of a datagram holds fewer than 4 bytes after the IPv4 header, so no UDP ports |

### What these checks do not see

- A part of a datagram missing at the beginning or the end of the capture, or at a pause in which a TX
  entry of its VL went by: it may have been lost there.
- On a VL whose ports have several sub-VLs, a first fragment that the End System never sent: the sub-VL
  of the others is unknown then. When it was lost on the link without a mark, 040 still fails at the
  next frame of the VL in the segment, and 050 where the VLs then differ (section "Pauses and
  placement").

## Pauses and placement

The schedule here is the TX entries of the table: the entries with the TX action whose VL is a
transmit VL on the network, period after period. The capture does not say where in the schedule it
begins, nor how many entries went by while the link was lost. The analyzer finds both.

**A pause** lies between two consecutive frames of the End System when the capture marks a loss of
the link after the first, up to and with the second. A mark before the first or after the last frame
makes no pause. The frames between two pauses, those before the first and those after the last are
the **segments**. Within a segment every frame lies on the entry after that of the frame before it.

**A placement** says on which entry the first frame lies, the opening, and how many entries went by
in each pause, its size. The next frame after a pause may lie on any later entry that is no farther
away than the time between the two stamps allows, with J, the error of both stamps, `timebase_ppb`
and 100 ppm for the clock of the End System on top. The entry next in order, size 0, is always
possible.

**Delay, rate and spread.** The clocks of the End System and of the stamps differ in their zero and
their rate. For a placement the analyzer takes the one rate that makes the spread of all frames
smallest: the largest delay of a frame against the time of its entry less the smallest one. It
computes them exactly, in whole numbers. The rate printed tells how much more (above 0) or less time
passes by the stamps than by the schedule, in ppb. No check has a limit for it: a clock of the End
System that is too fast fails 091 (section "Timing checks"), a slow one can pass.

**A placement fits** when every frame carries the VL of its entry and the spread of all frames is at
most Ls (section "Limits"). All pauses are judged together, so a size counts only when the frames
after all other pauses fit with it. Where the schedule repeats within a period, several openings fit
alike, and the earliest is taken.

**When none fits**, the frames get the nearest placement. For every opening, the sizes are chosen
pause by pause: the one with the fewest frames on an entry of another VL, of these the one with the
smallest spread of the frames so far, then the smallest size. Of the openings it is the one with the
fewest such frames in all, then the smallest spread, then the earliest. The values then describe
this placement. A frame missing without a mark can make a pause look shorter or longer than it was,
and the rate and the spreads large.

050 fails at each frame whose VL is not that of its entry, one line a frame: `VL 0x0011 where the
schedule has VL 0x0013`, or `no transmit VL where the schedule has VL 0x0013` for a frame of no VL.
Without a frame of the End System it fails at the run: `no frame of the ES`. When every frame carries
the VL of its entry and only the spread is above Ls, 050 passes and 095 fails (section "Timing
checks").

A frame missing without a mark puts the frames on one side of it one entry off. The next pause takes
this up when it is long enough, about as many entries as the schedule takes to repeat (7 in the
sample table, 16 ms). Past a shorter pause the lines go on, through several such pauses if need be,
up to the end or back to the beginning of the capture. Look where the lines begin or end, or use
`--result`: the file names the missing entry itself where it can (section "Where no placement fits").

050 compares VLs only, so it does not show every missing frame. It has no line when all TX entries
from the missing one to the end of the capture, or back to its beginning, are of the same VL: always
so on a network with one transmit VL. (A pause that takes the missing frame up counts as that end or
beginning.) A frame lost on the link then still fails 040 at the next frame of its VL in the segment.
An entry that the End System left unused changes no sequence number: only the times tell of it. 095
fails then, or the run ends with the input error of section "A step that could hide a missing frame",
but for the cases of section "What the timing checks do not see".

### What a capture needs to be judged

With n the TX entries of a period on the network (56 in the sample table on network A), a capture
without these is an input error, the first in this order, unless 091 fails:

- every segment has at least n frames, and one of them at least 2 x n + 1;
- no pause is longer than one hour by its two stamps;
- the sizes of the pauses are the only ones that fit. A long pause between short segments may fit
  with two sizes, since the rate is not known well enough to count the entries of the pause. Longer
  segments help.

A capture without a frame of the End System is no such error. With one segment only (no pause) it
needs 2 x n + 1 frames.

091 fails for frames closer than the BAG allows (section "Timing checks") and is judged before these
errors: when it fails, the run gives none of them and ends with `FAIL`. When the capture then has a
pause or fewer than 2 x n + 1 frames in all, the analyzer takes no placement: it judges only the
checks that need none (section "Failure lines") and prints the values of the placement as `none`. From
a run on the sample with a pause and frame 1200 late by 300 us:

```
FAIL TOR-TXCAP-091 frame 1201 1796919298.270272912 VL 0x0013: frame 1201 comes 3699840 ns after frame 1200, too soon for 1 BAG of 4 ms
value opening none
value pause before=800 after=801 losses=1 pause_ns=457999280 entries=none
value vl vl_id=0x0011 frames=583 entries=none spread_ns=none
```

Such a run says nothing of what the other checks would find. Its result file can still tell where the
frames lie (section "Where no placement fits").

### Runs that last long

A run can last long in the search for the sizes of the pauses. The captures made up to show it have
all of this:

- many pauses;
- Ls near the least distance of two TX entries of one VL, so that two sizes of a pause can fit the
  same rate;
- stamps that fit no placement, so that the search has to go on to its end;
- no frames closer than the BAG allows: a capture with a pause and such frames, equal stamps after each
  pause for example, fails 091 and is not searched.

The nearest placement of a capture that none fits can last long too, and needs neither many pauses
nor such an Ls for it. The number of frames times that of the TX entries does not tell how long: of
two captures alike in both, one took nearly forty times as long (20 000 frames on a curve, below). It
depends on:

- **the VLs of the frames.** They rule out most openings and sizes. Frames of no VL, as with a table
  of another `mac_const`, rule out none; the long times of it below are all of such frames;
- **the TX entries near each pause.** For each opening the tool tries each entry of the period that
  the first frame after the pause can lie on. When no entry was lost, these are the next entry and
  those that follow it within about 2 x J. That is one or two in the captures below, but more in a
  table whose entries lie closer together, up to all of a period when they all lie that close. Once
  a period or more was lost, it is always all of them: then the square of the TX entries counts;
- **the pauses.** Each of them takes these trials anew;
- **how much the stamps bend.** A trial takes longer the more frames can have the largest or the
  smallest delay at some rate. Those are few when the frames keep to the schedule. When the stamps
  lie on a curve, as from a clock whose rate changes all the time, they are nearly all, and one pause
  is enough.

The tool sets no time limit. It goes on until it has a verdict or an input error, and prints nothing
before that, not even the first lines. A run stopped by hand gives no verdict.

The search remembers what it has ruled out, in at most 1 GiB. As long as that is enough, its work is
proven to stay within a bound, which grows as a fixed power of the numbers of TX entries, frames and
pauses. The bound is loose and promises no time. **The 1 GiB can be reached.** The result stays the
same then, but the search remembers no more, goes on more slowly, and the bound no longer holds. The
last capture of the table below, with 300 pauses, takes 875 MB of it, and what the search remembers
grows with about the third power of the pauses.

**An ordinary run that fails is short.** Ten minutes of the traffic of the sample table (262 000
frames, 56 TX entries a period) with one pause of five periods was tried with a frame missing without a
mark before the pause and with one missing after it. The placement took at most 0.03 s each time. With
a frame 300 us late in place of the missing one, the run takes no placement.

**With `--result`** a failing run over pauses can search a second time, after the checks: when 091
passes, no placement fits and none is told, for the first frame that does not fit any more (section
"Where no placement fits"). The first search ends early when the frames between two pauses fit nowhere
even by themselves; the second one still goes through the pauses before them, until the frames up to the
fault fit together, or to its end when they do not. So with many pauses a run that fails can last as long
with `--result` as the longest searches below, though it ends quickly without the option. The second search
has the same bound, the same 1 GiB and no time limit either. If it lasts too long, stop it and run without
`--result`: the output and the verdict are the same. A capture of a million frames with 100 pauses
and a frame missing after the last one took 0.17 s (a PC with Linux, x86-64, release build), the last
capture of the table below with a wrong frame at its end 1650 s; without the wrong frame it took 1642 s there.

Times of the placement alone, without reading the files and without the checks. These and the ones
above are from an Apple M5, release build, one run each or the best of several. All captures are made
up; for those that end in "none fits" it is the time of the search:

| Capture | Pauses | Time |
|---|---|---|
| 1 million frames, 200 TX entries a period, pauses of up to nearly an hour; a placement fits | 100 | 0.14 s |
| the same with one frame missing without a mark | 100 | 0.14 s |
| 10 million frames of no VL, 1000 TX entries a period, 40 321 entries lost in the pause | 1 | 5.1 s |
| 82 041 frames of no VL, 1000 TX entries a period, a pause every 2001 frames, no entry lost in any | 40 | 2.2 s |
| 162 081 such frames, no entry lost in any pause | 80 | 4.3 s |
| 82 041 such frames, a period lost in each pause | 40 | 38 s |
| 162 081 such frames, a period lost in each pause | 80 | 77 s |
| 20 000 frames of no VL, 1000 TX entries a period, stamps on a curve, no entry lost in the pause | 1 | 0.7 s |
| 40 000 such frames, no entry lost in the pause | 1 | 1.8 s |
| 20 000 such frames, a period lost in the pause | 1 | 26 s |
| 4002 such frames, a period lost in the pause, the TX entries evenly 128 us apart but for one | 1 | 153 s |
| a clock 100 ppm fast, Ls 1 ns below the distance of two entries; none fits | 300 | 404 s |

## Timing checks

These checks compare the times and the sequence numbers of the frames with the schedule. J and Ls are
the limits of the run (`value j_ns=<J> limit_ns=<Ls>`), acc and t the `stamp_acc_ns` and `timebase_ppb`
of the set-up line.

| Check | Fails at |
|---|---|
| 077 | a frame of a VL with a pause between it and the frame of its VL before it, whose sequence number is not that of the frame before advanced by k + 1 steps: k the TX entries of the VL in the pauses between the two, a step n + 1, and 1 after 255 |
| 091 | the later frame of the first pair of frames of a VL that are too close: (time between their stamps + J + 2 x acc) x (10^9 + 10^5) is below m x BAG x (10^9 - t), m 1 for two frames of the VL in a row, 2 with one between them, and so on. One line for each VL |
| 094 | the latest of the frames on the entries of a VL, when the spread of their delays is above Ls. One line for each VL |
| 095 | the latest of all frames, when the spread of all delays is above Ls |

Exactly the bound passes. These checks never lose their input to another one. Without a frame of the
End System they find nothing, and 050 fails at the run. The first of these lines is of a run on the
sample in which the numbers of VL 19 stood still in a pause, the others of one in which frame 1000 is
300 us late:

```
FAIL TOR-TXCAP-077 frame 801 1796919297.354272672 VL 0x0013: sequence number 202 is not 61: frame 799 has 201, TX entries of the VL in the pauses between: 114
FAIL TOR-TXCAP-091 frame 1003 1796919297.360272912 VL 0x0011: frame 1003 comes 7700080 ns after frame 1000, too soon for 1 BAG of 8 ms
FAIL TOR-TXCAP-094 frame 1000 1796919297.352572832 the latest frame on the entries of VL 0x0011: their delays spread over 300268 ns, above Ls 200961 ns
FAIL TOR-TXCAP-095 frame 1000 1796919297.352572832 the latest of all ES frames: their delays spread over 300489 ns, above Ls 200961 ns
```

To check such a line by hand:

- **077.** Add k + 1 to the number of the frame before and take off 255 until 255 or less is left:
  201 + 115 - 255 = 61. For k, count the TX entries from that of the first frame (`value opening`) on,
  one for each frame and `entries` for each pause, and of those in the pause the ones of the VL.
- **091.** Put the numbers of the line, of `value j_ns` and of the set-up line in: (7700080 + 196960 +
  2 x 2000) x 1000100000 is below 1 x 8000000 x 999995000.
- **094 and 095.** The delay of a frame is s - e x (1 + `rate_ppb` / 10^9), s its stamp from that of
  the first frame, e the time of its entry from that of the first frame's entry, over the periods of
  128 ms between, both in ns. The largest delay less the smallest, of the frames on the entries of
  the VL or of all, is the spread, rounded up in the line. The printed rate is rounded too, so the
  result can differ a little in a long capture.

What the lines tell:

- One late frame fails 094 and 095 at itself and mostly 091 at the next frame of its VL, which then
  comes too soon. When 091 fails in a capture with a pause, it is the only one of the four with a line:
  look at the earlier frame it names too.
- A whole VL early or late against the others fails 095 alone. 094 never fails without 095.
- The latest frame is the latest by the one rate that fits all frames best. When many frames are late,
  or a frame is missing, it can lie far from the place of the fault.
- A result file (`--result`) names the late frame itself where it can, not the one after it.
- 094 takes the frames on the entries of the VL, whatever VL they carry. With lines of 050, read those
  first.
- 091 compares every pair of frames of a VL, over pauses too. So a clock a little too fast passes for
  neighbours and fails at a pair far apart.

### What the timing checks do not see

Among others:

- Sequence numbers wrong by a multiple of 255 after a pause: 077 passes, also for numbers that stood
  still in a pause with 255 TX entries of the VL.
- A slow End System, since the BAG is a least distance. One that is slow by the same factor throughout
  passes, and only `rate_ppb` tells of it, until a step grows by nearly the smaller BAG of the VLs of its
  two frames (next section). In the sample table two TX entries in a row lie a BAG apart, so that is at
  about half the speed, with steps 1.95 times as long. With two VLs of a BAG of 4 ms that take turns every
  2 ms it is at about a third, 2.97 times (an Lmax of 128 bytes each, 100 Mb/s, acc and t of the sample).
- A fast clock of the End System in a short capture: 091 finds one that is faster by more than about
  100 ppm + t + (J + 2 x acc) / (the longest time between two frames of a VL). On the sample the last
  term is 785 ppm over 256 ms, the length of the shortest capture without a pause that is judged.
- Entries left out evenly, the order of the VLs kept, by an End System on a clock too fast: this looks
  like a slow End System.
- An extra frame with the next sequence number, where the BAG is not above 2 x (J + 2 x acc) with the
  tolerances of the clocks: it may stay unseen.
- Frames missing right before or right after a loss of the link: they count as part of the pause.
- An entry left unused, when the frames were at the same time so late, beyond J, that their times on
  the link are those of correct traffic.

### A step that could hide a missing frame

When no check failed, the analyzer looks last at each step from a frame to the next one, except over a
pause. A frame could be missing in it, of the VL of the later frame right before that frame, or of the VL
of the earlier one right after it. When the step is so long that the jitter could hide this, the run
ends with an input error in place of all results:

```
ERROR the step from frame 150 to frame 151 is so long that the jitter could hide a missing frame
```

This is no verdict on the End System: the capture does not tell whether a frame is missing. Repeat the
run. A correct End System gets here only when 2 x (J + 2 x acc), with the tolerances of the clocks,
reaches the BAG of a VL, and as a rule only when its jitter comes near the limit. A large acc can be
enough without any jitter: when J + 2 x acc alone nearly reaches the BAG, already a step as long as in
the schedule is long enough, and only stamps with a smaller acc help. For a BAG of 1 ms, entries 1 ms
apart, J 500000 and t 0 that is so from acc 249901 on. One that sends much slower than its schedule gets
here in every run: on the sample table from about half the speed on, on a table whose VLs take turns
only at a lower one (section "What the timing checks do not see").

To check it by hand: (time between the stamps + J + 2 x acc) x (10^9 + 10^5) is at least d x (10^9 - t),
d the sum of the time between the entries of the two frames and the smaller BAG of their two VLs, all in
ns. For entries 1 ms apart and a BAG of 1 ms d is 2000000; with J 500000, acc 2000 and t 5000 a step of
1495791 ns is long enough, as (1495791 + 500000 + 2 x 2000) x 1000100000 is not below 2000000 x
999995000, and one of 1495790 ns is not.

## The comparison of A and B

This run holds the two captures against each other, over the time both of them cover. It makes no check of
the sections before: it does not place the frames in the schedule and judges no frame by itself. It takes
the table and each capture as sections "The table" and "The capture" say, each capture with the acc and t
of its own set-up line.

**What has to hold.** Two boots are an input error. The files do not show the rest: where it does not hold,
either verdict can be wrong.

- Both captures are of one host and one boot of it, as those of one `capture` are.
- When the recording starts, each link is up at the speed of the table and settled, or still down.
- One cable of at most 100 m leads from the End System to each card, nothing else between.
- A link that was lost is back before the recording ends.

**Host time.** The clocks of the two cards have nothing in common, so the analyzer turns each stamp into
the time of the host by the clock blocks. The result is a range that holds the true time for certain: it
counts with P and Q of the clock blocks next to the stamp, with acc, and with e of the time to them (section
"The capture"). With clock blocks 500 ms apart, Q - P 10 us, acc 2 us and t 20000 it is up to about 49 us wide. The
frames have no part in this, so a network that is late by the same time in every frame is seen.

**The frames compared** are those of the End System, by the source address of the network of the file, whose
destination address is that of a transmit VL on both networks. Every other record is passed over.

**The common time** goes from the later of the two first clock blocks (its Q) to the earlier of the two last
ones (its P). A frame is **judged** when the whole range of its host time lies at least 500025 ns inside: its
copy is then in the other file, if it was sent in time. The 500025 ns are 0.5 ms on a host clock that is
50 ppm fast.

**The copy** of a frame is the frame of the other network with the same VL and the same sequence number (the
last byte) that is nearest to it in time, when it is also the nearest one the other way round and less than
127 BAG away. It need not be judged itself. A frame of fewer than 15 bytes has no number, so it has no copy.

**A gap** is a place in a file between two frames of the End System in a row, of any VL, before the first or
after the last (without a frame the whole file), in which the link was lost: the marks or the totals count a
loss there. The place before the first frame is also one when the first clock block has `link=down`. The
copies of the frames sent meanwhile are lost, so a judged frame without a copy is excused when it lies
beside a gap of the other file: from 500025 ns before the frame in front of the gap to 500025 ns after the
frame behind it, the ranges of host time counted in full; on a side without a frame there is no limit. Two
frames that 124 would fail are no copies of each other when one of them lies beside
a gap: each is then judged alone.

| Check | Fails at |
|---|---|
| 121 | a judged frame without a copy that no gap excuses. A frame sent twice on one network fails here too, one of the two, unless a gap excuses it |
| 123 | a judged frame that is not as long as its copy, or differs from it in a byte other than those of the source address |
| 124 | a judged frame sent for certain more than 0.5 ms before or after its copy: the whole range of the time between them is above 500025 ns, either way |

When both frames of a pair are judged, 123 and 124 fail at both. Without a failure the comparison still gives
no verdict, but an input error,

- when the range of the time between a judged frame and its copy goes beyond 499975 ns either way (125): the
  time may be above 0.5 ms or not. With ranges as wide as above, copies up to about 400 us apart get a verdict;
- then, when a transmit VL on both networks has no judged frame with a copy (127). Record for longer. Two
  files given the wrong way round end here too, unless a frame has the source address of the other network:
  then the run judges that frame, and any end is possible.

So `PASS` says: every judged frame has its copy, equal and in time, but for those counted in `no_copy`, and
each transmit VL on both networks has at least one pair.

A run in which the link of B was lost once, one byte of a frame of B was changed, one frame of B is missing
and another one is 0.8 ms late:

```
$ scope-analyze --table run.table.bin --capture-a run-A.pcapng --capture-b run-B.pcapng
tool 0.6.0
input table run.table.bin
input capture-a run-A.pcapng
input capture-b run-B.pcapng
FAIL TOR-TXCAP-121 frame A 223 1796919299.018030180 no copy on the other network
FAIL TOR-TXCAP-123 frame A 57 1796919297.513015130 byte 50 is not that of its copy
FAIL TOR-TXCAP-123 frame B 53 1796919297.636474685 byte 50 is not that of its copy
FAIL TOR-TXCAP-124 frame A 253 1796919299.305033050 its copy came 813825 to 843859 ns later
FAIL TOR-TXCAP-124 frame B 194 1796919299.429260343 its copy came -843859 to -813825 ns later
value setup net=A card=8086:150e mode=adapter stamp_acc_ns=2000 timebase_ppb=20000 evidence=VP-TX/CAP-1/example agent=0.3.1 config_sha256=cc2adcc1c90e4c19dacd06731cff26df7fc32a9bf66d556f6e4ef6125eb7988e
value setup net=B card=8086:150e mode=adapter stamp_acc_ns=2000 timebase_ppb=20000 evidence=VP-TX/CAP-1/example agent=0.3.1 config_sha256=cc2adcc1c90e4c19dacd06731cff26df7fc32a9bf66d556f6e4ef6125eb7988e
value file net=A skipped=0 frames=288 judged=288 readings=14 losses=0 damaged=0
value file net=B skipped=0 frames=250 judged=250 readings=14 losses=1 damaged=0
value common_ns=3075968000
value gap net=B before=103 after=104 losses=1 length_ns=415000679 no_copy=37
value copy vl_id=0x0011 pairs=167 skew_min_ns=7019 skew_max_ns=843859
value copy vl_id=0x0012 pairs=83 skew_min_ns=7037 skew_max_ns=52963
FAIL
```

The place of a failure line is `frame <A|B> <record from 1> <stamp>`, record and stamp those of the file of
that network. The value lines, printed after `PASS` and `FAIL` alike, network A before B:

| Line | Value |
|---|---|
| `value setup net=<net> <fields>` | the set-up line of the capture, as given |
| `value file net=<net> skipped=<n> frames=<n> judged=<n> readings=<n> losses=<K> damaged=<D>` | the records that are no frames of the End System on this network; the frames compared; those of them that are judged; the clock blocks; the losses of the link and the damaged frames counted while it was lost |
| `value common_ns=<n>` | the length of the common time, ns |
| `value gap net=<net> before=<r> after=<r> losses=<n> length_ns=<n> no_copy=<n>` | one line per gap, in file order: the records of the frames around it, `start` or `end` where there is none; its losses (0 only with `start` and `link=down`); the host time between the middles of the ranges of the two frames, an end of the common time in place of a missing one, 0 when that is negative; the judged frames of the other file it excuses, each counted in the first gap it lies beside |
| `value copy vl_id=<id> pairs=<n> skew_min_ns=<n> skew_max_ns=<n>` | one line per transmit VL on both networks, in the order of the table: its pairs with a judged frame, and the least and the most by which B may be later than A in them, below 0 when B is earlier; `none` without a pair |

### What the comparison does not see

- A copy missing at the start or the end, outside the common time or too near to its ends: compare `judged`
  with `frames`.
- **A silence beside a loss of its link.** A network that falls silent with its link up and loses the link
  only later is excused for all of that time. Compare each `value gap` line with the cut you made: a gap
  that is much longer, or one without a cut, is a fault.
- A network late by a whole cycle of 255 sequence numbers, with the same bytes in every frame.
- A step of the clock of a card that is smaller than the error of the clock blocks and the rates together. With
  clock blocks as above it can be up to 90 us, and the times between the copies there are wrong by as much.
- A frame missing on both networks, or wrong on both in the same way: the runs on one capture judge that.

## The result file

`--result <file>` writes what a run found in a form for a program: where each frame lies in the
schedule, each pair of a comparison, and a reason with a code at every place that is wrong or could not
be judged. The output names less: some checks print only the first of several faults, and where no
placement fits its lines can name frames that are right. Both kinds of run take the option, and the output
and the exit status are those of the run without it.

**Its life.** The file is always a new one. When anything is at the path (a file, a folder, a link) or no
file can be made there, the run ends with an `ERROR` line that names `--result`, and what is there stays
as it is. A wrong command line makes no file. Everything but the last line is written and put on the disk
first, then the last line, and only then does the run print more than its first lines. So **a file whose
last line is not `PASS`, `FAIL` or `ERROR ...` is not whole**: its run was cut off. A file that cannot be
written is removed; one that cannot be removed either is left empty.

The run of section "Output" with `--result tx_100.result` leaves this file, shortened here at each
`...`:

```
softes664-result/1 reasons=3
sha256 table 8e81cc40890522a8c6729e5a0826072dbc9bcd5706c907e5f7d75d866676c2e0
sha256 capture 2f82da3d56f99ccc4b33febdfe75e836c6c2024226813449a0a96ac596c8abf2
tool 0.6.0
option net=A
...
value spread_ns=1565
placement fits=yes
part frames=2040 openings=8
section frames=2040 rate_ppb=-158.42 spread_ns=1565
frame 1 0 0 1565
frame 2 0 3 925
...
frame 2040 39 179 1095
reason failure SEQ-001 TOR-TXCAP-040 frame 1500 found=231 expected=230 before=1496
reason failure SEQ-001 TOR-TXCAP-040 frame 1503 found=231 expected=232 before=1500
FAIL
```

1. `softes664-result/1 reasons=<version>`: the form of the file and the version of its reasons.
2. One `sha256 <role> <digest>` line per input file, of the bytes that were judged, `none` for a file that
   cannot be read. It shows which files the result belongs to.
3. The output, but its last line.
4. The detail lines, below. Those of a run that ends in a defect of a file are one reason alone.
5. The last line of the output.

The detail lines of a run on one capture, in this order:

| Line | Meaning |
|---|---|
| `placement fits=<yes\|no\|several\|none>` | whether a placement of the frames in the schedule fits; `several`: more than one does, and they differ in a pause; `none`: none was taken |
| `part frames=<n> openings=<n>` | the frames placed together, and how many entries of a period the first of them may lie on |
| `section frames=<n> rate_ppb=<n> spread_ns=<n>` | the rate of the card's clock and the spread of these frames, as in the value lines |
| `frame <record> <period> <entry> <delay>` | the place of a frame: periods from that of the first frame, the index of its entry in the schedule of the table, from 0, and its delay, ns |
| `stray <record>` | in a placement that is told: a frame of the End System of no VL |
| `unplaced <record>` | a frame of the End System without a place |
| `lost <part> <period> <entry> <count> <time>` | in a placement that is told: `count` TX entries in a row, from this one on, have no frame, and a loss of the link is marked there; `time` is that of the first, as a stamp. `part` is always 1 |

With `yes` every frame has its place. With `several` the frames before the first pause in doubt have
their places, with `none` for the rate, the spread and the delays, and the others are `unplaced`. With `no`
and `none` either a placement is told, or every frame is `unplaced` (section "Where no placement fits").

Those of the comparison:

| Line | Meaning |
|---|---|
| `pair <record of A> <record of B> <low> <high>` | a frame and its copy, one of them judged at least: B came `low` to `high` ns after A, below 0 when before it |
| `excused <A\|B> <record>` | a judged frame without a copy, beside a gap of the other capture |
| `unjudged <A\|B> <record>` | a frame of a VL on both networks that is neither judged nor in a pair line |

**A reason** is `reason <kind> <code> <requirement> <place>` and then its values, `<key>=<value>`:

- the kind is `failure`, `not-judged` (a check that was not made, or a question left open) or `input-error`
  (a defect of a file);
- the place is `frame <record>`, in the comparison `frame <A|B> <record>`, `entry <part> <period> <entry>`
  with the numbers of the detail lines, `vl <id>`, `run` or `file <role>`.

The frames come first, in the comparison those of A, then the entries, the VLs and the run; at one place the
codes in their order. A run that passes has no reason. One that fails has every `failure` and `not-judged`
there is, also where the output names only the first; section "Where no placement fits" has the exceptions.
One that ends in an `ERROR` line has the reasons why there is no verdict and says nothing about the frames
without one: for a defect of a file that defect alone, else every cause of the
first group that has one (the column `group` below).

The codes are in `crates/scope-analyze/dictionary/reasons.tsv`, a table with tabs between its columns.
Its first line gives its form and version, its second the names of the columns:

| Column | Holds |
|---|---|
| `code`, `state` | the code; `live`, or `withdrawn` for one that no run gives any more |
| `kind`, `requirement`, `place` | what the reason line has for them |
| `description` | what is wrong, in a few words |
| `fields` | the header fields concerned, whose bytes `fields.tsv` gives |
| `values` | the keys of the values in their order, each with its form |
| `when` | what has to be so for the condition to be judged |
| `group` | for a run without a verdict: only the reasons of the lowest group are given |
| `lines` | which detail lines stand before such a reason |

`words.tsv` beside it explains the words of these columns. A later version may add codes; the number in
the first line of the result file goes up then.

### Where no placement fits

The nearest placement, on which the output rests then, follows every fault it meets: one missing frame
moves all frames after it. So the file does not give its places. It looks for a placement of which most
frames keep the schedule and the others do not, and says one of two things:

- **A placement is told**: only this one can be that of the capture. A `part` and a `section` line follow, a
  line `frame` or `stray` for each frame of the End System, and the `lost` lines. The rate and the spread are
  those of the frames **in range**, which all fit together within Ls. A frame **out of range** has a delay
  below 0 or above that, its distance from an entry of its VL. Two frames can have one entry. Periods count
  from the earliest entry these lines name.
- **Not determined**: every frame is `unplaced`, and one reason at most says how far the capture fits.

From a run on the sample in which frame 1000 is 300 us late and the frame after 1401 is missing:

```
placement fits=no
part frames=2239 openings=8
section frames=2239 rate_ppb=-158.42 spread_ns=1568
frame 1 0 0 1568
...
frame 1000 17 153 300490
...
frame 1401 25 0 715
frame 1402 25 5 476
...
reason failure TIME-015 TOR-TXCAP-151 frame 1000 vl=0x0011 distance=300490
reason failure SEQ-001 TOR-TXCAP-040 frame 1405 found=146 expected=145 before=1399
reason failure TIME-016 TOR-TXCAP-149 entry 1 25 3 count=1 vl=0x0011 at=1796919298.272272197
reason failure TIME-013 TOR-TXCAP-050 run
FAIL
```

The output of this run has 599 lines of 050, from frame 1402 to the last one, and its value lines hold for the
nearest placement: a rate of 524006.29 ppb and a spread of 3997584 ns. Where a placement is told, take these
numbers from the detail lines.

With `fits=none` a placement can be told too. In the run of section "What a capture needs to be judged", with
a pause and frame 1200 late, it counts the entries of the pause, and the late frame has its reason:

```
lost 1 14 51 200 1796919296.897272418
reason failure TIME-015 TOR-TXCAP-151 frame 1200 vl=0x0013 distance=300871
```

| Code | Place | Says |
|---|---|---|
| TIME-013 | run | no placement fits; in every run with `fits=no` |
| TIME-014, TIME-015 | frame | out of range in a placement told: before its entry (014) or after it (015), by `distance` |
| TIME-016 | entry | `count` TX entries in a row, from this one on, have no frame, and no loss of the link is marked there; `vl` and `at` are the VL and the time of the first |
| TIME-017 | entry | `count` frames are in range at this one entry. Which of them is too many is not told |
| TIME-018 | frame | not determined: the first frame with which no placement fits the capture up to it. Frames of TIME-020 count by their VL alone, not by their time |
| TIME-019 | run | not determined: the frames before the first pause fit, those of TIME-020 again by their VL alone; the frames after it were not looked at (091 fails in a capture with a pause) |
| TIME-020 | frame | too close to others of its VL, which keep the BAG without it. `other` is the nearest of them, `distance` the time between the two, `least` the shortest one allowed |
| TIME-021 | frame | too close to the frame `other`; which of the two is out of its time is not determined |

A time is `none` when it would lie below 0. TIME-018 and TIME-019 are of the kind `not-judged`, the others are
failures.

**Frames closer than the BAG allows.** A late frame is too close to each frame of its VL that comes soon after
it. The file has one reason for it, at the late frame: TIME-015 where a placement is told, else TIME-020. When
all other frames fit, there is no TIME-018 beside TIME-020; nor beside the only TIME-021 of a run, when all fit
without the time of one of its two frames. In a capture with a pause that is asked of the frames before the
first pause alone, and TIME-019 says so. In one without a pause TIME-020 then stands without both, as in the
first 60 frames of the sample with frame 31 late by 300 us, too few for a placement to be told:

```
reason failure TIME-020 TOR-TXCAP-152 frame 31 other=38 distance=15700320 least=15797361
```

TIME-020 and TIME-021 also come with `fits=yes`, but not for a VL that has a frame out of range or an entry of
two frames in a placement told. TIME-021 names one pair for each VL, the first. When several frames near each
other are at fault, TIME-020 can name one that was sent in time.

**When a placement is told.** It rests on something the capture cannot show: that the End System kept to one run
of its table, that both clocks kept their tolerances (100 ppm and `timebase_ppb`), and that more than half of
the frames were in time everywhere. If all frames but one were late by the same time, that one would be told as
early. If you doubt this, use only the reasons of the other checks and TIME-013. What the capture has to show:

- Of the VLs with the largest BAG, with m TX entries in a period, it has at least 2 x m + 1 frames, and of any
  that many in a row more than half are in range. The same holds with n for all VLs whose BAG is long enough
  that the drift of the clocks cannot hide an entry; at least two VLs have to be so, if the network has two. In
  the sample table m is 8 and n is 56: a little more than two periods do.
- No frame out of range could be in range at another entry.
- Of the first two of these frames, and of the last two, at least one is in range.

**"Not determined"** says that these conditions do not hold, not that the frame named is wrong: a frame in time
can be the first that does not fit, after one that came late. The run fails as before. Such cases are a reset of
the End System; a schedule that goes on earlier or later from some frame on; two frames in the wrong order, each
in range; a silence of about 10 minutes with a BAG of 128 ms, or less with a large `timebase_ppb`; a short
capture; half of the frames out of range in one place, however long the capture is; a frame a little out of
range while the others use much of Ls. From a run in which every frame from 1101 on comes 300 us too early:

```
reason not-judged TIME-018 TOR-TXCAP-150 frame 1101
reason failure TIME-021 TOR-TXCAP-153 frame 1101 other=1098 distance=7700080 least=7798201
...
reason failure TIME-013 TOR-TXCAP-050 run
```

**What a told placement leaves open:**

- why a frame came late or not at all, and a frame sent at the wrong time that still fits with the others;
- which entry a frame out of range was meant for. It gets one of the two of its VL beside its stamp: the one
  without a frame in range, or the nearer. With a BAG of 4 ms a frame 3 ms late lies 3 ms after its entry when
  the next frame is in time, but 1 ms before the next entry when it is the last of its VL;
- entries before the first and after the last frame in range, and a frame missing where a loss is marked: it is
  counted in the `lost` line;
- a reset in the last few frames: each of these can be told as out of range.

**Reasons that are missing.** In a run with a pause in which no placement fits, the file has no reason, before
the pause or after it, of 036, 037, 038, 043 and 101, of the UDP length of a whole datagram and the UDP checksum
(035), nor of a number after a pause (077) unless it is 0, also where a placement is told. With `fits=none`
reasons of the kind `not-judged` say so at the run, with `fits=no` nothing does: there the output alone has
these failures, by the nearest placement.

## Input errors

The first that applies ends the run with one `ERROR` line, in this order:

1. the command line, its first defect in the order of the words: an unknown option, `--net` or
   `--capture` in a comparison, an option given twice, an option without its value, a `--net` other than
   `A` or `B`, a path that a line cannot show; then a missing option;
2. a table that cannot be read, a capture that cannot be read;
3. the table: its form, the header first, then the VL, the port and the entry records, each record in
   turn; then the rules between its records;
4. the capture, block by block: in a block its fields and options, then an option missing or a comment
   that contradicts another part of the file; then the snap length against the table, then the first
   record longer than it;
5. the limits;
6. the placement of the frames, unless 091 fails: a segment too short, no segment long enough, a
   pause too long, two placements that fit and give a VL different numbers of TX entries in a pause
   (section "What a capture needs to be judged"); also a number of the placement out of range, a
   guard that no capture is known to reach. Placements that fit and differ in the opening alone are
   no error: the earliest opening is taken;
7. after all checks and only when none failed, a step that could hide a missing frame (section "A step
   that could hide a missing frame").

In the comparison the capture of A comes before that of B in 2 and in 4, each judged in full, and in place
of 5 to 7 there are:

- what cannot be compared: a capture without a clock block, two boots, a table without a transmit VL on
  both networks;
- after its checks and only when none failed, first 125, then 127 (section "The comparison of A and B").

With `--result` there are two more. A file that cannot be made comes after the command line and before
2. One that cannot be written takes the place of any other end of the run, a verdict too.

A missing option is always named, also when another defect is the cause; `--result` is never missing.

```
ERROR missing option --table --capture --net
ERROR argument 1 is an unknown option; missing option --table --capture --net
ERROR option --net value outside its set: A or B; missing option --capture
ERROR option --table path not UTF-8 or with a backslash or a control character
ERROR option --result no new file can be made at its path
ERROR table unreadable
ERROR capture at byte 0: not a pcapng file, it begins with 0x4d3cb2a1
ERROR capture snaplen 100, expected 0 or at least 1536, the largest lmax of the table + 18
ERROR capture record 5 has 1537 captured bytes, expected at most the snaplen 1536
ERROR table has no transmit VL on network B
ERROR segment 2 of the capture has 30 ES frames, expected at least 56, the TX entries of a period
ERROR the longest segment of the capture has 95 ES frames, expected at least 113, the TX entries of two periods + 1
ERROR pause 1 of the capture lasts 3600457999280 ns, expected at most 3600000000000
ERROR two fitting placements of the frames give a VL another number of TX entries in a pause
ERROR the step from frame 150 to frame 151 is so long that the jitter could hide a missing frame
ERROR option --net is none of the comparison; missing option --capture-b
ERROR capture-a record 55 at byte 7788: stamp is 9000090 ns below that of a clock block before it, more than stamp_acc_ns
ERROR capture-b at byte 6804: before_ns and after_ns do not fit an earlier clock block at the rates of the two clocks
ERROR capture-a has no clock block, so it cannot be compared
ERROR capture-a and capture-b are of two boots of the host
ERROR table has no transmit VL on both networks
ERROR frame A 57 1796919297.513015130 and its copy may lie more than 0.5 ms apart: B is 490486 to 508714 ns behind A
ERROR VL 0x0012 has no frame with a copy in the time both captures cover
```

`argument <n>` counts the words after the program's name from 1, `segment <n>` and `pause <n>` those of
the capture in file order from 1; `record <n>` and `frame <n>` give the number of the record, as in a
failure line, `frame` in the comparison with the network before it. No cause repeats a word of the
command line: a refused word is named by its place or its option. The lines before the cause show a
refused path or `--net` value; an unknown option they do not show, so count the words to find it. One
defect is named, the first one found, which within the header or a record need not be the first in the
order of its bytes.

## Exit status

0 after `PASS`, 1 after `FAIL`, 2 after `ERROR` and when a write to standard output fails. A
standard output closed before the start is no failed write: the program writes to `/dev/null` then
and ends with the status of its verdict.

The analyzer reads only the files it is given. The same arguments and files give the same output,
byte for byte, in any working folder and environment.

## Memory

A run needs several times the memory its files take, up to 29 times in the measurements below.
Files that fit in the memory of the machine can still be too large for a run. It has no limit of its
own and does not check beforehand: when the machine has too little memory, the run ends abnormally,
without a verdict or an `ERROR` line and never with the exit status of `PASS`.

A run on one capture holds both files whole, a record of each packet, the entry and the datagram of each
frame of the End System, and every failure line until all are sorted. The search for the sizes of the pauses
takes up to about 1 GiB more for what it remembers (section "Runs that last long"), and gives it
back before the checks; the second search of a run with `--result` comes after them. A correct capture takes about 370 bytes a frame beside the file. The most
memory a run held, measured on macOS (Apple silicon, release build), against the size of its two
files:

| Input | Files | Memory |
|---|---|---|
| a capture of 8.4 million packets without data, the smallest there are | 268 MB | 608 MB, 2.3 times |
| 100000 correct frames of 139 bytes on average, in datagrams of two | 18.5 MB | 58 MB, 3.1 times |
| 200000 frames of 12 bytes, each failing four checks | 8.8 MB | 197 MB, 22 times |
| 100000 frames of 61 bytes, nearly each failing nine checks, six in seven a tenth | 9.6 MB | 274 MB, 29 times |
| a table of 33.5 million schedule entries, refused by its header | 268 MB | 271 MB, 1.0 times |

The comparison holds all three files whole at the same time. It was measured once, on Linux (x86-64, release
build), with two captures of a million frames each: a right pair took about 0.9 GB, its files included, and
0.6 s once they were decoded. Of the four shapes tried, three of them made up to be slow, the most was 1.7 GB.

With `--result` a run also holds its reasons, and the place of each frame until the file is written. On
captures of a million frames each (Linux, x86-64, release build) that was at most 251 MB more,
and the run took at most 3.9 s longer than without the option, the time of the disk not counted.
These captures were made up to cost much: comparisons with several reasons at every frame, whose largest file
has 11 million lines and 873 MB, and runs without a pause in which no placement fits.

## The rules of the crate

The analyzer has to give the same verdict on the same files everywhere, and may never pass over a
defect of its input in silence. So its code keeps rules the rest of the repository does not. They
hold for `crates/scope-analyze` and for `crates/scope-decode`, the library that decodes its frames
and tables and holds the rules between the records of a table. The analyzer decodes only what a check of
its own needs: the console log and the classic pcap, which only the viewer reads, are decoded in
`scope-core` and `scope-file`.

- **A workspace of its own.** The analyzer is no member of the root workspace: it has its own
  `Cargo.lock` and release profile. That profile checks arithmetic overflow (`overflow-checks = true`)
  in the library's code too. The library is a member of the root workspace. The analyzer's `Cargo.toml`
  repeats the root's `[workspace.lints]`; a change of one needs the same in the other.
- **Own versions.** The `Cargo.toml` of each of the two gives `version` itself, not from the
  workspace; the binary prints the analyzer's on the first line of every output. Each of them goes up
  in the first change of the crate's code after a release that holds it.
- **One dependency.** The analyzer depends on the library, by its path
  (`scope-decode = { path = "../scope-decode" }`), and on nothing else; the library has no
  dependency. Neither has a `[build-dependencies]` entry; `[dev-dependencies]` serve their tests
  only. So all the code the analyzer runs is in this repository and the pinned toolchain.
- **A recorded build configuration.** `crates/scope-analyze/build-config.txt` holds the parts of the
  analyzer's build that are not files of the two crates: the pinned toolchain, the edition and
  `rust-version` the library inherits from the root `Cargo.toml`, any `.cargo/` configuration and the
  dependency tree, with the versions of both crates. When a change moves it, review the difference
  and write it again with `tools/analyze-check.sh --write`.
- **Lines of at most 100 characters.** This holds for every Rust file of both crates, tests, comments
  and strings included, which `cargo fmt` does not wrap. Characters count, not bytes.
- **Lints.** `src/lib.rs` of both crates and the analyzer's `src/main.rs` forbid `unsafe` and deny
  `unwrap`, `expect`, `panic!`, `unreachable!`, `todo!`, `unimplemented!`, indexing and slicing,
  arithmetic that can overflow and `as` conversions that can truncate, wrap or lose a sign: a decoder
  reports bad input with its place and never ends abnormally on it. The `clippy.toml` of each crate
  forbids hash-ordered collections, clocks, the environment, the working folder, child processes and
  the network, so that the same input gives the same output on every machine; a test that has to run
  the binary under a deadline says so in an `#[expect(..., reason = "...")]` at that site. The two
  files have the same settings and repeat the workspace's two limits (function length, complexity).
- **Strict input.** A decoder never skips input in silence; `table::read` of the library, for the
  viewer, is the one exception. The table decoder returns what it read and a list of diagnostics,
  each with its place (header offset or record); the capture decoder stops at the first defect and
  gives its place (file offset and record).
- **A copy of the dictionary.** The three files of `crates/scope-analyze/dictionary/` come from the
  documents of the requirements and are never edited here. A test compares the codes in
  `src/result/codes.rs` with the live ones there both ways, and another one asks that a run gives each.
- **The `Implements:` line.** The doc comment of an item of the analyzer that implements a tool
  requirement ends with `Implements: TOR-TXCAP-nnn, ...`. The library has no such lines: they stand
  on the analyzer's functions that call it.
- **The `TOR impact:` line.** A commit that changes `crates/scope-analyze/`, `crates/scope-decode/`,
  `rust-toolchain.toml` or `.cargo/` carries a line `TOR impact: none` or
  `TOR impact: TOR-TXCAP-nnn, ...`, naming the analyzer's tool requirements it affects. A change of
  the root `Cargo.toml` that reaches the library's build changes `build-config.txt` or, for the
  lints, the analyzer's `Cargo.toml`, so it needs the line too. The maintainer writes the line for a
  contributor's patch. The `HLR-CFG-nnn` identifiers in the comments of both crates name the
  requirements of the configuration table format; like those of the analyzer they are not published
  here.
- **A tagged version is frozen.** A version of the analyzer can get a tag of its own,
  `analyze-v<version>`, beside the tags of the releases (`v*`). Once it exists, both folders equal it,
  and a change of either needs a new version of the analyzer. The version of `scope-decode` it is
  built with is frozen with it; the viewer may go on with a newer one.

`tools/analyze-check.sh` checks the versions, the dependencies, the build configuration, the
length of the lines, that the two crates have the same settings of `clippy.toml` and the same lints in
`src/lib.rs`, that the analyzer's workspace lints are the root's, and its release profile.
`tools/analyzer-steps.sh` runs it after the analyzer's format, clippy, doc build, `cargo deny` and
tests. The last two rules are checked over the history of the work repository, which this copy, one
commit per release, does not have.
