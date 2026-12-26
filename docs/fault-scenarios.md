<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# Fault scenarios

A fault scenario is a schedule with faults we choose: every transmit entry of a configuration
table, sent on networks A and B for a number of periods, plus a list of faults (a frame dropped,
moved, added, or with a field changed). Each scenario states the warnings scope shows on it, so
scope's output on the fault is checked against a known answer.

One scenario gives two things from the same frames:

- a **schedule file** per network: every frame and its planned time, for a sender that transmits
  each frame at its planned time (format below);
- a **synthetic capture** (`*.scope.pcapng`, `file-format.md`): the frames as a capture of both
  networks would hold them, which the viewer opens like any run.

The catalogue is `tests/data/scenarios.toml`; the file itself is the list of scenarios, their
faults and their expected warnings. All its data is synthetic. A test runs scope on the synthetic
capture of every scenario that states its expected warnings (`scope`; see "The check" below). The
schedule files can also be played on real hardware, and scope's warnings on that capture compared
with those on the synthetic one (see "Playing a scenario on the bench").

## IDs and versions

- Every scenario has an ID (`FS-02`) and a version (from 1). Cite a scenario by both: FS-02 v1.
- A scenario's frames, and the schedule files it sends, change only with a new version. Its table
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
  - IPv4 source: `10`, the user ID (two bytes), then the partition of the VL's first port (5 bits,
    the spare bits 0), as Part 7 3.4.1.4.1 lays it out; IPv4 destination `224.224` and the VL ID;
    type of service and time to live from the table; the IPv4 identification counts the VL's
    messages from 0, the fragments of one message sharing it;
  - UDP ports and message length of the VL's first port, UDP checksum 0 (not used); a message
    larger than the VL's Lmax allows is sent in IPv4 fragments, one frame each, the UDP header in
    the first;
  - the sequence number (SN) last, just before the FCS, as one byte per VL and network: 0 for the
    first frame, then 1, 2 and so on, 255 wrapping to 1 (Part 7 3.2.6.1);
  - a frame shorter than 64 bytes with its FCS, the smallest a switch passes (Part 7 4.2.1), is
    padded with zero bytes before the SN up to that size.
- `nth` names a frame in a fault: the VL's frames on one network counted from 0 in the base
  schedule. A fault that adds frames does not change the `nth` of the others. A frame added, or
  sent again after a `restart`, has no `nth`, so no fault can name it.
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
scope = { copy_missing = 1 }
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
| `scope` | the warnings scope shows: warning keys of `info-json.md` with their counts; `{}` for none; a count of 0 is the same as the key left out |
| `gap` | what scope does not check of this fault (`scope` then holds what it shows today) |
| `pending_bench` | the fact from a run on real hardware the expectation waits for; the check skips the scenario. `scope` may then be left out |
| `bench` | why the bench cannot play the scenario: it is synthetic only (see "Pending and synthetic only scenarios"). `scope` may then be left out; never with `pending_bench` |
| `swap_ports` | `true`: the synthetic capture carries A's frames on the port set as network B and B's on the port set as A |

- Reading the file refuses an unknown key (in a scenario, in `[defaults]` or at the top), an
  unknown fault kind or field, a missing required key, an empty ID or one with other characters,
  a duplicate ID, version 0, periods 0, a speed no table has, an unknown warning key, a table that
  cannot be read, a scenario without `scope` and without `pending_bench` or `bench`, an empty
  `bench`, and `bench` together with `pending_bench`. The error names the scenario (its ID, or
  `scenario[i]` when it has none) and, for a fault, its place in the list (`faults[2]`).
- Building the frames refuses a table without a link speed, a fault that names a VL the table
  does not have, a frame the network does not carry (dropped by an earlier fault, or past the
  last period), a field out of range (the cases are under "Fault kinds"), and frames that start
  before T0 or meet on the wire; `gen_scenario` and the check name the scenario and the fault.
- Numbers may be written in hex (`0x40`) and with `_` (`-4_900_000`), as TOML allows.

### Pending and synthetic only scenarios

A scenario whose expectation depends on what real hardware does with its frames carries
`pending_bench` until a run on the bench shows it. The run settles it in a new version:

- the bench does what the synthetic capture models: `pending_bench` goes, the expectation stays.
  FS-26 v2: the sending card sent the frame with its wrong FCS, and the capture port dropped it
  (counting one receive CRC error), as the synthetic capture leaves it out;
- the bench cannot send the frame as planned: `bench = "REASON"` takes the place of
  `pending_bench`, and the scenario is synthetic only. FS-25: the I210 pads a frame shorter
  than 60 bytes with zero bytes, so the 50-byte frame leaves as 60 bytes. Since v3 its `scope`
  is `{ frame_short = 1 }`, what the synthetic capture shows with the frame as planned (54 bytes
  with its FCS, under 64), and it has no `gap`.

A synthetic only scenario is never played on the bench: `gen_scenario --bench-args` refuses it,
`tools/scenario-bench.sh --all` skips it and lists it, and naming it there is refused with its
reason; the bench check lists it as synthetic only. One with a `scope` is checked on its
synthetic capture as any other.

## Fault kinds

A fault is an inline table naming its `kind`. `net` is `"A"`, `"B"` or `"both"`; on `"both"` the
fault applies to the frame on each network. Times are ns.

| Kind | Fields | Effect |
|---|---|---|
| `drop` | `net`, `vl`, `nth`, `count` (1 when left out, at least 1) | removes frames `nth` to `nth + count − 1` |
| `shift` | `net`, `vl`, `nth`, `ns` | moves the frame's planned time by `ns` (negative: earlier) |
| `shift_from` | `net`, `vl`, `nth`, `ns` | moves the planned time of frame `nth` and of every later frame of the VL on that network by `ns` (negative: earlier) |
| `restart` | `at_ns`, `gap_ns` (at least 0) | the End System restarts: removes every frame planned at or after `at_ns` on both networks and sends the base schedule again from `at_ns + gap_ns` |
| `extra` | `net`, `vl`, `after_nth`, `ns` | adds one frame `ns` (above 0) after the start of frame `after_nth`, before the VL's next frame on that network |
| `burst` | `net`, `vl`, `after_nth`, `count` (at least 1) | adds `count` frames after frame `after_nth`, back to back: each starts when the one before has left the wire, inter-frame gap included |
| `dst_vl` | `net`, `vl`, `nth`, `to` | writes VL ID `to` into the destination MAC |
| `src_mac` | `net`, `vl`, `nth`, `byte`, `value` | sets byte `byte` (0 to 5) of the source MAC to `value` |
| `sn` | `net`, `vl`, `nth`, `value` | sets the frame's SN; the frames after it keep theirs |
| `sn_from` | `net`, `vl`, `nth`, `value` | from frame `nth` on, the SN starts at `value` and counts on (255 wraps to 1) |
| `sn_swap` | `net`, `vl`, `nth` | swaps the SNs of frames `nth` and `nth + 1` |
| `length` | `net`, `vl`, `nth`, `len` | pads or cuts the frame to `len` bytes without FCS, the SN kept last |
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
  is an error on `gap_ns`. It names no VL and no network.
- `extra` and `burst` add the frames the VL would send next, from a new message: the first
  added frame carries the next SN and the next IPv4 identification, and the SNs and
  identifications of the VL's later frames on that network move on past the frames added and the
  messages they begin. `after_nth` must name a frame that ends a message (on a fragmented VL, a
  last fragment); another is an error, and so is an `extra` whose `ns` reaches the VL's next
  frame on that network, or a `burst` whose frames would start past the latest time a signed
  64-bit count of ns holds (an error on `count`). On a VL whose messages are fragmented, `extra` adds the
  first fragment of a message only, whose other fragments are never sent, and a `burst` whose
  `count` is not a whole number of messages ends with such a message; scope then shows it as
  incomplete. On the synth table, a `burst` of 16 frames of VL 19 is 8 whole messages.
- `ip_len`, `ip_dst`, `ip_proto` and `length` set the IPv4 header checksum again, so only the
  field is at fault; a checksum an earlier `ip_checksum` broke stays broken (the new checksum
  keeps the bit it flipped). The renumbering of `extra` and `burst` does the same.
- `length` keeps the IPv4 total length (and the UDP length of a message in one frame) in step with
  the datagram, so only the frame length is at fault: they grow by the bytes added and are cut
  only where the frame cuts into the datagram; the zero padding of a short message stays padding.
  `len` must leave the headers and the SN whole.
- `udp_dst` needs a frame with a UDP header: the first fragment of a message. On a later fragment
  it is an error.
- `fcs_bad`: the schedule file carries the frame with its own wrong FCS (flag below); the
  synthetic capture leaves it out, as a port drops a frame with a bad FCS.
- `vl_networks` edits the table, and writes its CRC-32 again, before the base schedule is built,
  wherever it stands in the list.
  The table the frames come from is the edited one.
- A fault sees the frames as the faults before it left them.

## Making a scenario's files

`gen_scenario` lists the scenarios of a file, or writes the files of one. It is an example
program of the source tree (crate `scope-file`), run through cargo; the release archive does
not carry it.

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
| `FS-02.scope.pcapng` | the synthetic capture |

It prints the frames per network (`FS-02 v1: A 224 frames, B 223 frames -> out`).

```
cargo run -p scope-file --example gen_scenario -- --bench-args tests/data/scenarios.toml FS-14
```

prints the one line a bench run of the scenario needs, its version, periods, whether it swaps the
ports, and the networks on which it sends a frame with a wrong FCS (`A`, `B`, `AB` or `-`):
`version=1 periods=4 swap_ports=1 bad_fcs=-`. A scenario with `bench` has no
such line: it ends with exit code 1 and the reason.

A wrong argument list ends with exit code 2, an error of the file or the scenario with exit code 1
and the reason. All four files are made before any is written, so a frame the schedule file cannot
hold (over 65,535 bytes with its own FCS) leaves none.

## Opening the synthetic capture

```
softes664-scope view out/FS-02.scope.pcapng
softes664-scope info out/FS-02.scope.pcapng
softes664-scope view out/FS-02.scope.pcapng --find "warn copy_missing"
```

(`cargo run -- view out/FS-02.scope.pcapng` from the source tree.) FS-02's run shows one warning,
copy missing on B at 162 ms, the slot of VL 17's frame 20.

What the capture holds:

- each frame stamped 10 us after its planned time, T0 being 2026-01-01T00:00:00Z, without FCS;
- interface `synth-a` with A's frames, set as network A, and `synth-b` with B's, set as B
  (`swap_ports` sets them the other way round);
- the meta block: board `synthetic scenario`, note `ID vN: title`, the table's link speed, the
  scenario's periods (with a `restart`, those of one run of the End System), no Lb;
- the table the frames were built from;
- the stats block: no drops, and port clock offsets of 0 read with an error of 200 ns, so the
  time between the A and B copies is measured. So no scenario shows `drops_unknown` or
  `copy_skew_unchecked`.

## The check

`cargo test -p scope-file --test scenarios` takes every scenario of `tests/data/scenarios.toml`
with a `scope`, writes its synthetic capture, opens it as the viewer does, checks that each
frame read is the frame planned, byte for byte, and compares the warnings, counted by key, with
`scope`. Each fault must change the frames or the table, so a fault that does nothing fails its
scenario. A failure prints the ID, the version, the counts expected and found, and each warning
with its network, VL, SN and planned time. The scenarios with `pending_bench` are listed as
skipped, with the reason; one that carries a `scope` has its synthetic capture checked all the
same. A scenario with `bench` and without `scope` is listed as skipped too.

Every warning that names a frame or a slot must also be traced to a frame a fault touched, or
the scenario fails even when the counts match:

- a warning naming a frame is traced when a fault touched, added, removed or moved a frame of
  the same network and VL at that frame's planned time; an `incomplete_message`, named by the
  message's first fragment, is also traced when a fault touched another frame of that IPv4
  message on that network: one with its identification, every frame of the VL planned between
  the two carrying it too (the identification wraps, so it alone names no message);
- a `copy_skew` names both copies of a frame, and is traced when a fault touched, added, moved
  or renumbered either of them; the two must be the pair scope makes (on the two networks, with
  the same VL, SN, IPv4 identification and fragment offset, each the other's nearest in planned
  time; or, when neither has such a copy, paired by identification as below), and the warning
  must sit on the later copy on the capture's time axis;
- an `sn_rejected` or `sn_restart` is checked against the frame's predecessor: the previous frame
  of its network (the one its source MAC names, else the channel's) and VL on its channel that
  scope parsed as VL traffic and the host did not send. There must be one. For `sn_rejected`, its PSN must be the predecessor's SN, and the frame's SN neither 0
  nor one or two after it (255 wrapping to 1); for `sn_restart`, the frame's SN must be 0. The
  warning is traced when a fault touched the frame itself (a frame only renumbered does not
  count), or removed a frame of its network and VL planned between the predecessor and it;
- a `copy_sn_differs` names both copies of a frame, and is traced like a `copy_skew`. The two
  must be paired by identification: on the two networks, with the same VL, IPv4 identification
  and fragment offset, of one length in their planned bytes, less than half the BAG of their VL
  apart in planned time (the BAG from the scenario's table, of a VL it sends on both networks),
  neither with a frame on the other network sharing its VL, SN, identification and fragment
  offset within 100 ms, and each the other's nearest of the frames without one. Their SNs must differ, and theirs must be the first
  pair of its stretch: the last of A's earlier frames of the VL that has a copy on B (by SN or
  by identification) has one with its SN, or there is none; a frame without a copy does not end
  a stretch. The warning must sit on the copy that should have no SN warning of its own when
  exactly one should (decided from each copy's predecessor by the rule above, not from scope's
  warnings), else on the later copy on the capture's time axis, or on A when the two are at the
  same time;
- a warning naming an empty slot is traced when a fault touched or removed a frame of that
  network and VL there; the copy a `copy_missing` names must be the frame of that VL on the
  other network planned at the slot's time, which scope put in the slot of that time;
- a frame renumbered only (its SN and IPv4 identification moved on, after `extra` or `burst`,
  or its SN, after the first frame of `sn_from`) also traces a warning on itself when scope
  matched it as a copy that strayed: the planned frames give it a copy on the other network at
  another time (a frame without a copy takes the shift the frames of its VL just before and
  after it share), and scope matched it to the slot that shift gives, or to none; for an
  `unmatched` warning the frame must lack that slot: there is none at that time, or scope put
  another frame in it. It traces nothing else.

The warnings of the frame checks (`frame_short`, `frame_long`, `source_mac`, `ip_checksum`,
`ip_length`, `ip_destination`, `udp_ports`; `guide.md`, "Frame checks") are checked by rules the
check states again from the planned bytes, apart from scope's own:

- the rules are applied to every planned frame that scope parsed as a VL frame and the host did
  not send; a frame of another kind must have none of these warnings;
- the general rules: under 64 bytes with the FCS; the source MAC not `02:00:00` in its first
  three bytes, or a low five bits of its last byte set; the header checksum not the one computed
  over the header's 16-bit words with the field taken as zero (0 and `0xFFFF` are the same); the
  total length under 21, over the bytes from the IPv4 header up to the SN, or under them in a
  frame that is not 64 bytes long with its FCS;
- the table rules apply only when scope read a table, from the scenario's own table bytes: the VL
  record and transmit ports of the frame's VL; over Lmax with the FCS; the UDP ports, read in a
  first fragment with a 20-byte IPv4 header, fitting no transmit port of the VL as a pair (of a
  SAP port only the source port); the IPv4 destination allowed by none of the ports the UDP ports
  fit, or of all the VL's ports when they fit none;
- a warning of these kinds must be true of its frame by these rules, its payload included (the
  Lmax, the source MAC, the checksum found and expected, the total length and the room, the
  address); it is traced only when a fault set that very frame, not one that only renumbered it,
  as the fields of such a frame stay right;
- a frame these rules give a warning and scope gave none is a failure: the trace shows it with
  `<- missing`.

A `late` warning is checked by a judgement the check makes itself, from the planned frames and the
scenario's own table, apart from scope's: a frame it finds late must have the warning, and no other
frame may. How late scope says a frame is plays no part in it, and is compared with it: the two may
differ by 1 us, as the check knows the planned times where scope fits a line through the stamps. It
applies only when scope read a table, and goes by channel and, after a `restart`, by run of the End System:

- every frame of the base schedule has the time that schedule sends it, whatever a fault did to it;
  its offset is its planned time less that. A frame that `extra`, `burst` or `wrong_net` added has no
  such time and is not judged, nor is one whose destination MAC names another VL;
- the limit is the allowed jitter of the network from the table (`guide.md`, "Slots, lateness and
  misses"). A frame is confirmed when the offset of the next frame of its VL is within the limit of
  its own;
- the channel has one reference for all its VLs. It is chosen from the first confirmed frame of each
  VL: the offset that has most of them between itself and the limit after it, of equal ones the least;
- the channel is gone through in the order of the table. A frame keeps the reference when all frames
  that keep it lie within the limit of each other. Only a frame where its own VL moves can move the
  reference: a confirmed one that does not keep it, while the frame before it of its VL does or is
  further away than the limit; the first frame of a VL cannot. It moves it when no VL keeps it any
  more, by the first confirmed frame of each VL from there on, or the last frame of a VL without
  one. That frame still counts by the old reference; the new one is chosen from that frame on and
  counts for those after it;
- the zero of a reference is then settled by all frames that count by it, but for the one that moves
  it away: of their offsets at most the limit away from the earliest frame that kept it, the one with
  the largest vote between itself and the limit after it, of equal ones the least. Each VL has one
  vote, shared evenly by its frames. A frame more than the limit after the zero is late.

So one frame held up is late alone, a channel that moved is late once, and a VL that moved alone is
late in every frame. A test compares the limit with scope's for the table of every scenario, also at
other link speeds and with a VL received instead of sent.

Every frame with a time in the base schedule must be in its own slot: the one of that time in the
table, however early or late the frame is sent. A frame put into its neighbour's slot would read as
on time, or late by another amount, with nothing else wrong. After a `restart` the table begins
again with the first slot of the new run, whose first period is one past the last one before it with a frame.

The synthetic captures give the number of periods, so scope reports up to the ends of the run. The
check opens every one again without that number, as most captures come, and must find the same
warnings. Then it leaves out the frames before and after some moment on each network, as ports that
start and stop at different times record them (`guide.md`, "The ends of a capture"), and compares
every warning with what it works out itself from the planned frames: a `copy_missing` only when the
copy is planned between the first and the last frame left on its network; an `incomplete_message`
when a fragment it lacks was due between those two, at its planned time when the other network has it
and at most the allowed jitter later when it has not; a `missing` when that time after the slot was
over before the last frame left on a network of the VL; every other warning on a frame that is left.
The good run, cut anywhere, must show no warning. Three scenarios whose SNs begin again or run on
soon after the first period are not started at different times on the two networks: scope phases the
networks by the SNs of the first period.

The captures of the scenarios of the frame checks are also opened without their table: the
general warnings are the same, and the table ones are gone, with `no_table` in their place, and
`drops_unknown`, as the file written again has no count of lost frames.

The warnings that a check was not done, `drops_unknown` and `copy_skew_unchecked`, are held to a rule
of the check's own: the counts in the file, its port clock offsets, the frames sent and the table tell
which of them a run must have. The captures of all scenarios with a `scope` are also opened without
counts, with one port's only, without offsets, with ones that are not usable, and never closed.

A traced warning must also give the network of its frame or slot and its time: the frame's
stamp, or the slot's planned time on the capture's time axis, within 1 us (scope places slots
by its clock fit; the next slot of a VL is a BAG away).

A warning of a kind that names a frame must name one, and one of a kind that names a slot
(`missing`, `copy_missing`) a slot; a `copy_skew`, `copy_sn_differs` or `copy_missing` must also
name the copy on the other network, and no other kind may. A warning that names what its kind
does not, or another warning of the same kind on the same frame or slot, fails its scenario, so a
warning said twice cannot stand in for one left out.

Scope checks the SNs of each channel as a receiving End System's integrity checking does (Part 7
3.2.6.2.1; `guide.md`, "Sequence numbers"): `sn_rejected` on a frame whose SN is neither 0 nor one
or two after that of the previous frame of its network and VL on the channel, `sn_restart` on SN 0
after the first frame of its network and VL there. It pairs the two copies of a frame in two passes: first by VL, SN, IPv4
identification and fragment offset, then, of the frames left without a copy on both networks, by
VL, identification and fragment offset alone, for two frames of one captured length less than half
the VL's BAG apart. A renumbering done alike on both networks keeps the
pairs of the first pass. On one network only, a frame whose SN changed but not its identification
(`sn`, `sn_from`, `sn_swap`) pairs in the second pass; the time to its copy is measured, and the
first pair of each stretch of a VL's pairs whose SNs differ gets `copy_sn_differs`. After `extra`
or `burst` on one network, the added and renumbered frames carry the numbers of the other
network's later frames and pair with them in the first pass, a BAG or more apart: `copy_skew`.
Scope may then match such a copy at its twin's time, as a copy that strayed, which moves it to
another slot or to none. With a pair of the second pass it does so only when time alone tells
which copy strayed: one copy on time for a slot, the other for none. The generator gives each
message of a VL its own identification; a sender that gives one identification to frames that
follow each other is not in the catalogue. Scope's own tests check the second pass's bounds against
it, and the limit it leaves to the first pass (`guide.md`, "Sequence numbers"): after an SN swap
inside two such frames, or with SNs one ahead on one network, a frame pairs by SN with its
neighbour's copy a BAG away.

What the check does not reach: on a frame within about 1 us of the limit of lateness scope and the
check can differ, and no scenario may have one there; the lateness of a frame that scope gives no
slot, or that has no time in the base schedule, is not compared, and that of a frame in another slot
than its own is compared from there. The slot is not checked of a frame that `extra`, `burst` or
`wrong_net` added, of one that names another VL or is not UDP, nor of a frame and its copy when frames
added on one network only renumbered one of the two, as scope can take such a frame for a copy that
strayed. Warnings about the whole run, a channel
or a network name no frame or slot and are checked by their count only (but for the two that say a
check was not done); a warning traced to a touched frame is not
checked to be the kind that fault causes (except `incomplete_message` on another fragment),
only counted with the others of its kind, so one left out on a touched frame can be made up
for by one of its kind on another touched frame; and a renumbered frame scope left without a
slot is checked to lack the slot its shift gives only for an `unmatched` warning. A `copy_skew`
on a pair of the second pass is checked as a pair only: the slots scope gives its copies are not
checked. A warning on an
untouched frame or on a slot that follows from scope matching a copy at its twin's time is not
traced, and fails its scenario; so does one that follows from a renumbering within the first
period, over which scope phases one network's channels against the other's by SN.

## Playing a scenario on the bench

A bench run sends the schedule files of a scenario from a real machine, captures them on another,
and compares what scope shows on that capture with what it shows on the synthetic one. It needs
two machines; `tools/scenario-bench.sh` is not made for one machine in both roles:

- the **sender**: Linux with two Ethernet ports that send a frame at a hardware launch time and
  stamp sent frames (the tools were written for the Intel I210, driver `igb`), chrony keeping its
  clock and its TAI offset, a C compiler, `ethtool`, `tc`, `phc2sys` (linuxptp), and `sudo` without
  a password;
- the **bench host**: the capture host with the capture agent and network cards that it can record with
  ([agent-service.md](agent-service.md#the-cards), "The cards"), the agent deployed from the same version of
  the source as the `softes664-scope` used with `tools/deploy-agent.sh` (an agent that does not
  know `periods` refuses the capture), one capture port cabled to each of the sender's ports.

Both must answer ssh without a question. The computer the run starts from needs a checkout with
its toolchain, `python3` (it sends the magic packets) and a release build of `softes664-scope`.

### The tools

| File | What |
|---|---|
| `tools/scenario-bench.sh` | the run script: plays scenarios one after another and keeps every capture and log |
| `tools/sender/txs.c` | the sender program: sends one schedule file out of one port, each frame at its launch time, and logs the hardware stamp of each |
| `tools/sender/sch.c`, `sch.h` | the schedule file reader `txs` uses |
| `tools/sender/setup.sh` | sets up the sender's two ports and clocks for `txs` (`start`) and gives them back (`stop`) |
| `tools/sender/clocks.c` | reads the clocks of ports against the system clock; for `setup.sh start --shared` and the card check, not for this run |
| `tools/sender/sch_check.c` | prints what a schedule file holds; used by the tests only |

The run script copies `txs` and `setup.sh` to a folder of its own on the sender, builds `txs` there
and runs both, and removes the folder at the end; nothing has to be installed by hand. The header
of each file gives its arguments and exit codes.

### The run script

```
cargo build --release
tools/scenario-bench.sh OUT_DIR FS-02 FS-14    # these scenarios
tools/scenario-bench.sh OUT_DIR --all          # every scenario the bench can play
```

`OUT_DIR` is a new folder; take one under `target/` (`target/scenario-bench/DATE`), which git
ignores: the captures are not to be committed.

Each value below comes from its variable, else from its key in `bench/bench.toml` (copy
`bench/bench.example.toml`; the file is not tracked). A missing one ends the run with both names; a
port or End System name with characters other than letters, digits, `_`, `.` and `-` is refused
before a host is contacted, and so is a `capture_host` that is no `ssh://` or `unix://` address.

| Variable | Key | Value |
|---|---|---|
| `SCOPE_SENDER` | `sender` | `user@host` of the sender |
| `SCOPE_SENDER_PORTS` | `sender_ports` | `A_IF,B_IF`: the sender's ports on networks A and B |
| `SCOPE_SENDER_WOL` | `sender_wol` | `MAC broadcast:port` for the sender's Wake-on-LAN |
| `SCOPE_BENCH` | `target` | `user@host` of the bench host |
| `SCOPE_BENCH_WOL` | `bench_wol` | `MAC broadcast:port` for the bench host's Wake-on-LAN |
| `SCOPE_CAPTURE_HOST` | `capture_host` | the address of the capture agent on the bench host, as `capture --host` takes it (`ssh://user@host`; [agent-protocol.md](agent-protocol.md), "Addresses") |
| `SCOPE_CAPTURE_END_SYSTEM` | `capture_end_system` | the End System to capture, as the agent on the bench host names it; it must have channels A and B, and the agent's configuration says which port is which |
| `SCOPE_BENCH_BUSY` | `bench_busy` | a command run on the bench host before the run: exit code 1 means the host is free, 0 that it is in use. The run refuses on every code but 1: a command that is not found (127) or fails says nothing, and 255 is ssh not reaching the host |

These have a default and no key:

| Variable | Default | Value |
|---|---|---|
| `SCOPE_BIN` | `target/release/softes664-scope` of the checkout | the softes664-scope binary |
| `SCOPE_WAKE_WAIT` | 180 | seconds to wait for each host to answer ssh, and for the sender's TAI offset |
| `SCOPE_START_WAIT` | 60 | seconds to wait for a capture to start |
| `SCOPE_LINK_WAIT` | 10 | seconds to wait after that for the link of the sender's ports; each capture is longer by it |
| `SCOPE_STOP_WAIT` | 420 | seconds a capture gets to end and to fetch its file |
| `SCOPE_SSH`, `SCOPE_SCP` | `ssh`, `scp` | the programs to use |

The run first refuses an unknown ID and a synthetic only one. It wakes both hosts, refuses unless
the bench host is free, and sets up the sender. A sender just woken has no TAI offset until chrony
has set its clock, so the run waits for it. Then, for each scenario, it makes the files, starts the
capture, waits until both ports of the sender have a link (the agent sets the capture ports as it
starts, which drops it), starts `txs` on both ports with one common T0, and fetches the logs. The
capture lasts as long as the scenario's periods, the link wait (`SCOPE_LINK_WAIT`) and 15 s more; the
time a `restart` adds (its `at_ns` and `gap_ns`) comes out of those 15 s, so keep it to a few seconds. A
scenario that fails is reported and the run goes on with the next one. At the end, also after a
failure, Ctrl-C or a closed terminal, a capture that still runs is stopped, what still sends is
ended and `setup.sh stop` gives the sender's ports and clocks back, except the port settings it made
with `ethtool`: 100 Mb/s full duplex (the link speed of the catalogue's table), no pause, no EEE, a
longer TX ring. The run leaves both hosts powered on. A capture that is stopped gets 7 minutes to end
and to fetch its file, more than it needs to give up by itself; one that is ended then leaves its file
with the agent, in `captures/` of the agent's data folder, and the run says so.

A port of the sender that the capture recorder has used before has one queue, and the sender needs two.
`setup.sh start` then gives it all its queues, GRO and `rxvlan` back first, as after power-on, and says
so (`queues of PORT: ...`); that stays too. If the port cannot have two queues, the run ends there with
the port, the queues it has and those it needs. It ends there too when somebody has set a queueing
discipline on a port of the sender (`tc qdisc show dev PORT`: one whose handle is not `0:`), since
the set-up would replace it; `stop` removes only what `start` has set. IPv6 and ARP, which `start`
switches off on both ports, come back as they were before.

One run has the sender at a time: `setup.sh start` refuses while the sender is set up, and the
refused run leaves that set-up alone. A set-up whose run could not end it (the computer it was
started from lost power, say) is ended by hand, on the sender, as root, from the run's folder in
`work/scope-sender/`: `bash setup.sh stop A_IF B_IF`. A `stop` that could not put everything back
says so and exits 1, and the sender counts as set up until a repeated `stop` succeeds.

`OUT_DIR/ID/` holds:

| File | What |
|---|---|
| `ID.A.sch`, `ID.B.sch`, `ID.table.bin`, `ID.scope.pcapng` | the files of `gen_scenario` |
| `version` | the version played |
| `ID.bench.scope.pcapng` | the bench capture; `view` and `info` open it as any other |
| `ID.A.txs.log`, `ID.B.txs.log` | per frame: its number, launch time (T0 plus the planned time, `CLOCK_TAI`, ns) and hardware stamp in ns (`-` when none came or the frame was not sent, `nofcs` when the port cannot send a frame with its own FCS) |
| `capture.out`, `capture.err`, `sender.out`, `sender.err` | what the capture and the sender printed |
| `link.err` | what the last look at the links of the sender printed on stderr |
| `info.out` | the `info` summary of the bench capture |

`OUT_DIR/run.log` holds the summary: per scenario the frames planned, sent and captured, the late
and dropped ones, and the load of the bench host. An `OUT_DIR/ID` that exists is refused: play a
scenario again into a new `OUT_DIR`. The exit code is 0 when every scenario was played without a
sender or capture failure (a capture port that failed or dropped frames is one); it says nothing
about the warnings, which the bench check compares.

The capture recorder counts a damaged frame as a dropped one. So a port that is sent a frame planned
with a wrong FCS (`fcs_bad`, as in FS-26) has to have 1 drop or more, and 0 there is a failure; every
other port, and every port of any other scenario, has to have 0. An unknown count is a failure
everywhere. With `swap_ports` the frame reaches the port set as the other network, and `drops:` names
that port. How many drops one damaged frame gives is not judged, for the card may count it in more than
one counter. So these counts do not tell whether another frame was lost on the same port: the bench
check does, which finds every planned frame missing from the capture. Nothing finds a lost frame of
other traffic there. FS-26 has not been played with the recorder yet.

Frames closer together than about 0.5 ms may have no stamp in the log: the card stamps one frame
at a time. They are sent on time all the same.

### The bench check

```
SCOPE_BENCH_CAPTURES=/absolute/path/OUT_DIR \
    cargo test -p scope-file --test scenarios -- --ignored --nocapture bench
```

`SCOPE_BENCH_CAPTURES` names one `OUT_DIR`, or several separated by `:`. A scenario in a later
folder replaces the same one from an earlier folder, so list the folder of a repeated run last. A
repeated run that left no capture replaces it too, and fails the check. The paths must be absolute:
cargo runs the test in the folder of its crate, not in yours. The check reads files only and
contacts no host.

For each scenario with a bench capture:

1. the version played must be the catalogue's;
2. the frames of each channel must be one network's planned frames, byte for byte and in order,
   without those planned with a wrong FCS, and each network must have one channel;
3. a frame planned with a wrong FCS must have a hardware stamp in the sender's log of its network's
   schedule file (`ID.A.txs.log`, `ID.B.txs.log`), from 0 to 5 us after the launch time on its
   line: the capture port drops the frame, so the capture is the same when it was never sent, or
   sent at another time. A log that is missing, or has `-`, `nofcs` or a stamp outside these limits
   for that frame, fails the scenario and the frame is named. Other frames need no stamp: the
   capture shows them;
4. the times of a channel's frames must lie on one straight line against their planned times, each
   within 5 us, at a rate within 100 ppm of the plan's, and the lines of A and B must stay within
   5 us of each other, plus the error of the offset between the port clocks. A capture without
   that offset fails;
5. the warnings must be those of the synthetic capture: the same kinds on the same planned frames
   and slots. A warning about a pair of copies may sit on either of the two. A bench capture without
   counts of lost frames differs by its `drops_unknown`. One difference is expected: `drops` on the
   port that carries a network with a frame planned with a wrong FCS. Without a drop there the check
   fails.

A difference fails the check and is printed with the side it was found on. A capture fails it too
when its ID is not in the catalogue or its `version` file is missing, and so does a check that
compared no capture at all (a wrong folder). A scenario with
`pending_bench` is reported with its result and never fails; one with `bench` is listed as
synthetic only, whatever the folders hold for it; those without a capture are listed, and do not
fail the check.

What it does not reach:

- timing finer than the limits of step 4, and a delay that A and B share: T0 itself is not checked;
- what a frame with a wrong FCS held when it left the sender: its stamp tells only when it left;
- the time between A and B when no VL of the table is on both networks: scope does not measure it
  then;
- scenarios without a capture, and the synthetic only ones: the report lists them;
- frames the sending card changes, as the I210 pads a frame shorter than 60 bytes: the capture
  fails at step 2, and its warnings are not compared. Such a scenario is made synthetic only
  (`bench`);
- traffic other than VL frames: the check leaves out the frames whose destination MAC does not start
  with `03:00:00:00`, the constant field of the catalogue's table;
- the text and the measured values of a warning: only its kind and what it names are compared.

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
