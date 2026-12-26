<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# Viewer guide

`softes664-scope view` shows the frames of an End System capture on a time axis, against the
schedule of the configuration table the board ran. It answers the questions a PASS or FAIL line does
not: which frame left when, how far from its schedule slot, within the allowed jitter or later, and
what it held.

## Opening a run

- `softes664-scope view PATH`, where `PATH` is a `*.scope.pcapng` file (`file-format.md`), the
  `.pcap` of a trio or of a board run's folder (both layouts in `trio-format.md`) or a pcapng of another
  program, such as the recorder's own file (below).
  `softes664-scope` with no arguments opens an empty window. To record an End System of your own, see
  [agent-service.md](agent-service.md).
- In the window: "Open…", or drop a file on it. "Capture…" takes a new capture through the
  capture agent ([agent-service.md](agent-service.md#the-first-capture), "The first capture"). It
  shows and stops only its own capture
  ([agent-service.md](agent-service.md#sharing-a-capture-machine), "Sharing a capture machine").
- A file that cannot be read is refused with its reason. A table that cannot be read is not an
  error: the frames are shown without slots, with a red warning naming the table and the reason.
- A capture made without a table (`capture --speed`) shows its frames without slots, with the
  warning "no table"; the speed for the wire time comes from the file.
- `softes664-scope capture` can put more files beside the capture. Open the `.scope.pcapng` here: it alone
  holds the frames of all channels with the table and the counts. The others are for other programs, one
  file for each channel:
  - `-A.pcap`, `-B.pcap` (`--pcap`): the same frames and time stamps as a plain pcap;
  - `-A.pcapng`, `-B.pcapng` (`--recording`): the file of the capture recorder, unchanged, with the losses
    of the link and the accuracy of the stamps, which the viewer does not show
    ([capture-recorder.md](capture-recorder.md#what-is-in-the-file)). Programs with Apple's libpcap 1.10.1
    reject its frames; give them the pcap. The capture analyzer, `scope-analyze`, judges the file of
    network A against the configuration table ([analyzer.md](analyzer.md)). It is an aid for development.
    It is not a qualified tool, and its verdict is no evidence for a certification.
- A capture has no filter: it holds every frame that the port received undamaged. Damaged ones are only
  counted, as drops.
- A fault scenario's synthetic capture opens the same way; [fault-scenarios.md](fault-scenarios.md)
  tells how to make one and where each scenario's expected warnings are written.

## `pack` and `info`

Both work without a window, on every kind of file that `view` opens, except that `pack` refuses a
`.scope.pcapng`, which is packed already. The examples here and below use the samples in the folder
`tests/data` of the [repository](https://github.com/softes664/softes664-scope): run them in a checkout,
or give the path of your own file.

```
softes664-scope pack tests/data/tx_100.pcap -o tx_100.scope.pcapng   # one file of capture, table and log
softes664-scope info tx_100.scope.pcapng             # summary as text
softes664-scope info --json tx_100.scope.pcapng      # the same numbers as JSON
softes664-scope info tx_100.scope.pcapng --find "vl 17 sn 128"   # the matches of a search query
```

- **`pack CAPTURE`** puts a capture, its configuration table and the console log of the board into one
  file: `<case>.scope.pcapng` next to the capture, or the file given with `-o`.
  A file that exists is refused with exit status 1, unless you add `--force`. The table and the
  console log are found by their names ([trio-format.md](trio-format.md) has the names of a trio and
  of a board run's folder) or given with `--table` and `--log`; `pack` prints which ones it took.
  `--end-system NAME` records the name of the End System in the file. A table whose
  contents cannot be decoded is packed as it is, with a warning; a table file that cannot be opened
  ends `pack` with exit status 1.
- **`info FILE`** prints the End System, the link speed, the board's timer and period count, the
  allowed jitter, the board's own Lb and `late_max`, the clock fit of each channel, the frames and
  slots of each VL, the frames the capture dropped, the largest A/B skew and the warnings. `--json`
  prints the numbers as one JSON object ([info-json.md](info-json.md)).
- **`info FILE --find QUERY`** lists the frames and empty slots that match a query (see "Search"),
  one line each, instead of the summary; with `--json` as one JSON object. No match is not an error.
  A query that does not parse, or that names a VL or network the run does not have, ends with exit
  status 2.

A file that cannot be opened ends both with exit status 1.

## Open on a frame

`softes664-scope view PATH --at MS [--vl N] [--net A|B]` opens the run on one frame: the VL frame
nearest to `MS` milliseconds on the time axis, of VL `N` and network A or B when given. The
window opens on 1 ms around the frame, its channel open, the frame selected and the details panel
showing it.

```
softes664-scope view tests/data/sabre_tx100.scope.pcapng --at 50 --vl 17
```

`MS` is a number of milliseconds as the time axis shows it (`12`, `12.5`, `-0.25`; the minus may
also be typed as `−`); digits beyond the sixth decimal are rounded. A tie goes to the earlier frame;
a time outside the run takes the first or last frame.

Other traffic and frames sent by the capture host are never picked. A VL or network the run does
not have, or no frame left to pick (a VL with no frame on the chosen network, or a run with no VL
frame), ends with exit code 2 before the window opens, naming what the run has. A file that
cannot be opened ends with exit code 1.

`view PATH --find QUERY` opens the run on the first match of a search query (see "Search") in the
same way, with the search bar open on that query:

```
softes664-scope view tests/data/sabre_tx100.scope.pcapng --find "vl 18 sn 5" --at 50 --m1 10ms
```

- With `--at MS`, the first match at or after `MS`; when none is later, the first match.
- `--vl N` and `--net A|B` add the terms `vl N` and `net A|B` to the query; a term given both
  ways is an error (`vl: given twice`).
- Without `--find` and `--at`, `--vl N` opens on the first frame of VL `N` and `--net A|B` on the
  first VL frame of that network, with the search bar open on that query.
- A query that does not parse, a VL or network the run does not have, or no match ends with exit
  code 2 before the window opens, with the reason.

`--m1 T` and `--m2 T` open the window with the markers already set. `T` is a time on the axis in
the query's form (`10.25ms`, `250us`, `-5ms`; a bare number is ms). They need `PATH`, not `--at`.

## What the window shows

From top to bottom:

- **Header**: the file name and the buttons (Open, Capture, zoom − and +, Fit all, Clear markers,
  Summary, Details). In a small window the names give way to the buttons; the window title has
  both. When a file cannot be opened, the reason stands there, shortened if it has to be; the
  pointer on it shows all of it.
- **Summary**, when open: the Summary button shows and hides it, its × closes it, and it is hidden
  whenever a file is opened. It holds the End System, channels and their capture ports, link speed
  and the number of transmit VLs, the clock fit per channel (drift in ppm and the residual spread in
  ns), the allowed jitter per network, the board's own Lb and `late_max`, frames and drops per
  channel, the largest A/B skew (see "Networks A and B") and the note. In a capture made with the capture
  recorder the drops hold the frames that the card found damaged too (a wrong FCS, for example); one such
  frame can count more than once. A field without any value is
  left out; in a field with a value for one network only, the other shows `—`, or `none` for the
  clock fit.
- **Warnings**, always shown: one chip per kind and network (see "Warnings").
- **Marker bar**: M1, M2 and M2 − M1, the active marker in bold; at its right the magnifier
  button, which opens or closes the search bar.
- **Search bar**, when open (see "Search").
- **Timeline**: the time axis in ms or us from the first slot, and one row per channel.
- **Overview**: a minimap of the run with the visible part marked.
- **Legend**: a line with the colours and marks. With the pointer on it, a list above it says what
  each of them means; in the smallest windows it may cover the line. The last two marks are there only
  for a file with areas or frames drawn as "The ends of a capture" describes.

### Channels and VL rows

A channel is one network (A or B) of the run. Its row holds every frame of that network. The
network is the one the frames name in their source MAC (bits `001` A, `010` B), not the port's: a
board cabled to the other port still shows on its own network. The port's network from the capture
is used only when no frame names one. A port set as one network whose frames name the other gets a
red warning on its channel (cables or ports swapped). A port that receives frames of both networks
gets a red warning on the first frame of the network that is fewer there. A click
on the channel label opens or closes one row per VL below it, labelled `VL 17` (VL numbers are
always decimal) with the VL's BAG and Lmax. A VL row shows:

- the **schedule slots** of the VL, as small triangles: when a frame should start;
- the **allowed jitter** after each slot, as a green window: how late a frame may start;
- the **frames**, each a box as long as its time on the wire, with its sequence number when the
  zoom allows.

A frame's time on the wire covers more than the bytes in the capture. The parts the capture does
not hold are computed from the frame length and drawn lighter: preamble and SFD (8 bytes) before
the captured bytes, then the FCS (4 bytes) and the inter-frame gap (12 bytes). Between frames the
line is idle and the row is empty. When the frame of a VL is off-screen to the left, its last
sequence number is shown at the left edge of the row.

### Slots, lateness and misses

- The capture card's clock is not the board's clock, so the slot times are fitted to the capture
  per channel (offset and drift). The summary shows the drift and the residual spread of the fit: the
  widest range of the frames counted from one reference (see "What lateness is counted from"), without
  the late and the early ones.
- A frame gets its slot by its sequence number (SN) and its time. So a late frame keeps its own slot,
  also when later frames of its VL overtook it, and the slot of a lost frame stays empty. A frame that
  fits no slot is an **unmatched** frame.
- The **allowed jitter** of a network is 40 us plus the time that one frame of every VL sent on it
  takes at the speed of the link, each frame of its Lmax and 20 bytes more, and never over 500 us
  (ARINC 664 P7, 3.2.4.3). It is computed from the configuration table, for new captures and
  existing files alike; a table without a speed gives none.
- A frame that starts later than that after its slot is **late** and drawn orange.
- `Lb (board)` and `late_max (board)` in the summary are the board's own limit and worst lateness,
  from its console log; `Lb (manual)` is one that was typed in by hand, which a capture file can
  hold though nothing writes it now. They are only shown: no frame is judged by them.
- The late marks need time stamps that the capture card made for every frame it received; the capture
  agent takes no others. A `.pcap` does not say who stamped its
  frames, so the viewer judges it whoever did: its late marks mean something only when a card made
  the stamps. Stamps made by the computer's software can be off by a few hundred microseconds, as
  much as the allowed jitter itself: with them, frames sent on time may be marked late. A residual
  spread close to the allowed jitter in the summary is a sign of such stamps. Not every card
  that offers stamps makes good ones ([agent-service.md](agent-service.md#the-cards), "The cards").
- A slot without a frame is a **miss** (an orange triangle), but only between a channel's first
  and last VL frame, or within the run's known periods when the console log (or
  `capture --periods`) gives the period count. Slots before the first and after the last frame are
  not drawn and give no warning, and neither is one just before the last frame whose frame could
  still have come (see "The ends of a capture"), nor the time in which the End System restarted (see
  "A restart of the End System").

### What lateness is counted from

A capture does not tell when the End System began its table, so lateness is counted from the frames
themselves. All VLs of a channel share one **reference**: the time that most of its VLs keep, within
the allowed jitter, counted from the earliest of their frames there. One frame out of time does not move
it, and it moves only when the whole channel has moved (exceptions: "Known limits of slots and
lateness").

One VL with a BAG of 4 ms, alone on its channel (times in ms):

| What happened | Frames at | Late | Reference afterwards |
|---|---|---|---|
| one frame was held up | 1, 5, **11**, 13, 17 | 11 only | the same |
| all frames moved | 1, 5, **11**, 15, 19 | 11 only | new, from 11 |
| a frame was lost (its SN is skipped) | 1, 5, 13, 17 | none | the same |
| the End System restarted | 1, 5, 112, 116 | none | new, from 112 |

Two VLs with a BAG of 4 ms, VL 18 due 1 ms after VL 17:

| What happened | VL 17 at | VL 18 at | Late |
|---|---|---|---|
| the channel moved | 1, 5, **11**, 15, 19 | 2, 6, 12, 16, 20 | 11 only; all later frames count from the new reference |
| VL 18 alone moved | 1, 5, 9, 13, 17 | 2, 6, **12, 16, 20** | every frame of VL 18 from 12 on |

- The frame with which the channel moves still counts from the old reference, so the move shows as one
  late frame; the slots after it are drawn at their new times. A move to an earlier time has no late
  frame.
- A frame before its slot shows a negative lateness and gets no warning. A VL that is early all the time
  does not make the others late, as long as more VLs are on time than early with it.
- A VL that is later than the others all the time, by more than the allowed jitter, is late in every
  frame.
- A slot without a frame makes no other frame late (exceptions: "Known limits of slots and lateness").
- A delay common to all frames cannot be seen in a capture. The true lateness may be larger than shown,
  and a frame just outside its window may stay unmarked.

### A restart of the End System

After a restart the End System begins its table again, and every VL counts its SNs from 0. Scope tells
a restart by one of these:

- **SN 0.** More VLs of a channel begin again than go on as before, and at least two begin again. They
  need not do so at the same time: one can send its first frame later than the others. Where only one
  VL has sent on the channel, its SN 0 is enough.
- **The same new start on three VLs or more.** When the frames with SN 0 were lost, the SNs after them
  still lead back to the start of the table. When all VLs show the same new one, it is a restart.

With neither, scope shows a lost link, with its missed frames. Two VLs that lost their SN 0 also show a
restart when they no longer come equally far from the times of the table as it ran before: after a lost
link the End System goes on, and all its VLs are off by the same time.

Then:

- The frames before and after the restart are judged apart: lateness counts from a new reference, and
  copies are compared only with copies of the same side.
- No slots are drawn between the last frame before the restart and the first one after it, and none is
  missed there: the End System sent nothing. A frame lost on both networks right beside that gap cannot
  be told from it.
- "SN restarted at 0" on the first frame of each VL says what happened (see "Sequence numbers"). When
  that frame was lost, the next one mostly shows "SN outside the receiver's window" instead.
- A message that the restart cut is an incomplete message, also when its VL sends nothing more
  before the capture ends: its rest is never sent. Fragments from before and from after the restart
  never make one message. A frame that the End System sent on one network only as it stopped is a
  copy missing.
- A known number of periods is not used: it is that of one run without a restart.
- When one network has no frames from before or from after the restart, though it has others, that side
  is not compared, and the warning "phase ambiguous" says so. Without the port clock offset (see
  "Networks A and B") nothing is compared unless both networks show the same restarts.

One VL that starts at 0 again while the others go on is no restart of the End System: it gets the SN
warning and keeps its slots. Nor is a lost link: the End System goes on sending and counting then, so
every slot of that time is a miss or a copy missing. Nor is a time in which the End System left its slots
empty and then counted on. "Known limits of slots and lateness" has the exceptions.

### Known limits of slots and lateness

In any capture, when frames are far from their time:

- A frame more than half its BAG early has no slot, or gets a free one near its time. Its own slot shows
  as a miss.
- A frame late by more than about 127 BAGs (half the cycle of its SNs, 510 ms for a BAG of 4 ms) is taken
  for one that follows lost frames.
- A VL that is always more than half its BAG away from its place in the table can get its neighbours'
  slots and look on time.
- A VL that moves by a whole number of its BAGs from a frame on, alone or with its channel, looks like
  one whose End System left slots empty: misses at the move, and its frames on time. A single frame held
  up by whole BAGs is late in its own slot, but the last frame of a VL held up that long is on time in a
  later slot, with misses before it. When the channel moves by a whole number of BAGs of some VLs but not
  of the others, the first show misses at the move and no late frame, and the others are late in every
  frame from there on.

When VLs disagree with each other:

- When as many VLs keep one time as another from the start, the earlier time is the reference, whichever
  is wrong.
- When some VLs moved and those that did not then stop sending, the ones that moved stay late to the end
  of the capture.

In short captures, at the end of a capture, and with much jitter:

- With only two frames of a VL in the capture, nothing tells which of them is out of time.
- With fewer than about 127 frames of a VL in the capture, a wrong SN on its last frame or the one before
  can give the last one a slot far before its time.
- When a VL is held up by several BAGs until the end of the capture, up to its last 127 frames can get
  other slots than their own.
- When the period count is not known and the board stops inside a period, a last frame so late that it
  leaves after later slots (a late copy, for example) gives false misses at the slots it passes.
- When the usual jitter is close to the allowed one, a few frames can be marked late without a fault: in
  a short capture, where the drift of the clock is known less well, or beside an early frame.

When two faults meet:

- A frame held up where other frames of its VL are missing, or where the End System left slots empty, can
  get the empty slot it comes at, also among the first frames of a VL.
- A frame held up just when its channel moves by more than half its BAG can cost the later frames of its
  VL their slots, with misses beside them.

Restarts that are not seen. Scope shows a lost link then, with misses from the last frame before the
restart to the first one after it. A VL can be late by the same time in every frame after it, and with a
known number of periods the frames after the last period are unmatched:

- No second VL has a frame after the restart, for example because the capture ends.
- The frames with SN 0 of all VLs were lost, for example because the link came up late, and all VLs
  come equally far from the times of the table as it ran before. This is seldom with three VLs or more,
  more often with two, above all two with the same BAG, and the longer nothing was received.
- The frames with SN 0 of all VLs were lost, and one VL had sent more than 255 frames before its first
  one was received (510 ms for a BAG of 2 ms).
- The first frames after it were lost, and the End System left slots empty after it.
- Only one VL sends on the channel, and its frame with SN 0 was lost.
- Without the port clock offset (see "Networks A and B"), one network can show the restart while the
  other misses it. Then the known number of periods is not used, and the frames of the other network
  after the restart can be late instead of unmatched.

What can be taken for a restart without being one, so that lateness begins anew and the misses just before
it are not shown:

- Only one VL sends on the channel, and one of its frames has a wrong SN of 0.
- The link was lost for all VLs of a channel, and all VLs show the same new start, while the frames
  that tell it are not equally far from the times of the table as it ran before. This is rare, and needs
  slots that the End System left empty: when three VLs or more show the same new start, and more seldom
  when the frames' jitter is close to the allowed one or after a long time without frames on a clock far
  off.

A restart that is seen can still show misses for one VL: when its first frame after the restart does not
have SN 0, or a frame with another SN came just before it, scope reads that VL as going on from before
the restart. Its slots from the restart up to that frame are then missing; how late a frame is does not
change.

### Networks A and B

When the run has both networks, each frame of one network is paired with its copy on the other
(same VL and sequence number, by schedule position). A copy that should be on the other network but
is not is a **copy missing**, and the frame without its copy is orange. A network that has no VL
frame at all shows copy missing for the whole capture; before the first and after the last frame of
a network nothing is reported (see "The ends of a capture").

The **A/B skew** is the time between the two copies of a frame, B − A. The two capture ports have
separate clocks, so it is measured only when the file holds the offset between them, with an error
of at most 10 us for each port. The capture agent reads the clocks and records the
offset ([agent-service.md](agent-service.md#4-the-clocks-of-the-ports), "The clocks of the ports").

- The summary shows the largest skew of the run with its error
  (`max 3.500 us (B − A) ± 0.200 us`), the details panel that of the selected frame. The error is
  the sum for the two ports of the error of reading the clock and half of the change of its offset
  during the capture. Nothing else is in it. In particular it does not contain the delays of the
  Ethernet transceivers (PHYs) and of the ports, on the board and on the capturing host: they can
  differ between the two networks and with the link speed, and that difference is in the skew shown.
- Copies more than 0.5 ms apart, the limit of ARINC 664 P7-1, 3.2.6.1, are **too far apart**. The
  measured value alone decides, without its error. The limit is one of the End System's outputs:
  the skew measured behind a switch also holds the switch's delays.
- Both copies of such a pair are pink, and so are the chip and the skew in the details (see
  "Colours" under "Warnings").
- Only VLs that the table sends on both networks are compared, so without a table no copies are
  paired. The copies are paired in two passes. The first pairs two frames that share the VL, the
  sequence number (SN), the IPv4 identification and the fragment offset, each the other's nearest
  such frame and at most 100 ms apart: a copy farther away is not compared, and a sender that
  repeats the identification after a whole cycle of sequence numbers can get frames of two cycles
  paired. The second takes the frames the first left without a copy on both networks and pairs two
  that share the VL, the IPv4 identification and the fragment offset, whatever their SNs (see
  "Sequence numbers"): each the other's nearest such frame, of the same captured length, and less
  than half the VL's BAG apart. Two copies of one frame are far closer than that, while a sender
  may give the same identification to frames of a VL that follow each other: when one network lost
  one of them and the other network the next, the two left over are a BAG apart and stay unpaired.
- When a network was captured on several interfaces, the one with the most frames of these VLs is
  compared (the first of equal ones). Frames of the others read `not measured on this A interface`
  or `B paired with another A interface`.
- Most pairs of a run have about the same skew, its usual skew. When a pair is more than 0.25 ms off
  it, one of its copies strayed. The frames with the usual skew show when each VL is due; when one
  copy is on time by them, within 0.125 ms of a slot that its sequence number allows, and the other
  is not, the other one strayed. That copy gets the slot it would have had on time, worked out from
  the copy on time, so it does not take the slot of the next frame. It is marked late like any other
  frame (see "What lateness is counted from").
- When that does not tell which copy strayed, each copy is matched by its own time and SN, as in a file
  without the clock offset, unless a copy of its VL next to it strayed and it fits the schedule better
  when moved by the same time. So is a copy whose other copy was not captured. Which copy strayed is
  not told when both copies are more than 0.125 ms late, for example, when the frames with the usual
  skew are so few that they fit the schedule at several places, or when a copy lies where these frames
  do not tell the time well enough. That is farther from them than they span and a period
  more; more than 62.5 ms from their middle when they span less than a period, as they do not tell
  the drift of the clock then; and nearer when they scatter much about their line.
- When one network is later than the other from some point on, as on another way through the network,
  its first frame there is late and the ones after it are not: each network has its own reference. The
  copies are still too far apart when the skew is above 0.5 ms.
- A pair from the second pass is left out of the usual skew, and its sequence numbers count no
  slots. Its skew is measured, and it is too far apart above 0.5 ms. When it is more than 0.25 ms
  off the usual skew, one copy on time for a slot and the other on time for none, the other one
  strayed and gets the slot of the copy on time. Otherwise its copies keep the slots their own
  times give.
- Known limits: when the copies of a frame are late on both networks and one of them strays back to
  about the time it was due, or when the board left out slots just where copies stray by whole slots,
  the wrong copy can be taken for the stray one.
  When a whole VL is off on one network, the run can start at another place of a regular schedule:
  the slots of both networks then shift together. When one network moves by a whole BAG of a VL and a
  copy of that VL strayed on the other network before that, its copy on the network that moved can be
  left without a slot.

`not measured (port clock offset unknown)` in the summary means that the file has no usable offset:
the agent could not read the clocks or the capture was interrupted (the warning "A/B skew not
checked", when frames came on both networks), or the error of a port is above 10 us (the warning
"port clock offset not usable"). The details then show the skew as "approx.", and
no copies are reported as too far apart. No copies are paired then, so none are reported with
different SNs either; the SN checks of each channel still run.

`no pairs` in the summary means that the offset is known but no frame has a copy to compare, for
example because one link was dead. In the details of a single frame,
`not paired with a copy (by SN or IPv4 identification)` means that neither pass
paired the frame, although a frame is in its slot on the other network. A frame of the other network
with its identification may still exist and be paired with another frame nearer to it, or be too
far from it or of another length for the second pass.
`not measured: sent by the capture host` means that the frame's stamp is from another clock.
Neither is a warning.

### The ends of a capture

The ports of a capture do not start and stop at the same moment, and they do so in the middle of
messages. What is not there for that reason is no fault, so scope does not report it:

- **a copy missing before the first or after the last frame of its network**, however long that is.
  Any frame the port received counts as its first or last one, but not those the capture host sent;
- **a message cut by the beginning or the end of its channel's recording** (incomplete message): the
  first message of a VL there without its beginning, when the fragment before was not due after the
  channel's first frame, and the last message of a VL without its end, when the next fragment was
  not due before the channel's last frame;
- **a slot whose frame could still have come**: an empty slot without a copy on the other network,
  when the capture ended before the allowed jitter after the slot was over. What counts is the start
  of the last frame received on the networks the VL is sent on, and the limit of the slot's own
  network. When one of them went on until that time was over and has no frame either, the frame was
  not sent, and the slot is a missed one. Such a slot is not drawn, like those after the last frame.

Between the first and the last frame of a network everything is reported, also while its link was
lost and came back, but not while the End System restarted (see "A restart of the End System"). A
network without any VL frame has no first and last one: all its copies are missing, and reported. When
the period count of the run is known (the console log or `capture --periods`), it says what should be
there, and everything is reported up to the ends of the run, unless the End System restarted.

The time a copy was due is that of the frame on the other network, moved by the usual time between
the copies around it; this needs no offset between the port clocks. The time a fragment was due is that of its
copy on the other network; without one, its slot and the allowed jitter after it, so a fragment that
could still have come is not called missing; without a table, the longest time between two fragments
of one message of the VL in the capture.

The timeline shows these places, at the beginning and at the end of the file:

- **A hatched area** over all rows of a network, before its first frame and after the end of its last
  one, with a line at the border and, where they fit, the words `network A: no frames before this` or
  `network A: no frames after this`. It says only that no frames of that network are in the file, not
  why. Slots get no green window in it. The network that goes on longest has a narrow one at the most:
  the timeline ends with the run.
- **A pale frame with a dashed border** (zoomed out, a pale bar): its copy or a part of its message
  is left out as described above. It is no fault and has no chip; it is selected, found and marked as
  any other. A frame a warning names keeps the colour of the warning.

The details of such a frame say why, with the time of that first or last frame on the axis of
`Start`: at `A/B skew` `no copy: last frame of network A at 4035.500 ms`, at `Fragment` `message cut:
last frame of network B at 4006.005 ms`, and `first frame` at the beginning.

Nothing is hatched at an end where no copy or message is left out and no network has frames beyond
those of the other, nor with a known period count, and a network without any VL frame has no area.
Without a table the areas are drawn, but frames without a copy are not known and stay blue.

What this does not report:

- A network that goes silent and does not come back before the end of the capture has no warning,
  and neither has one that is silent at first. The timeline shows it: the network is
  hatched from its last frame on, or up to its first, and the frames of the other network there are
  pale. Look at both ends of the run, or capture with a known number of periods to have it reported.
- Without a table, the cut message of a VL that shows no two fragments of one message anywhere in
  the capture is never reported: nothing tells when its next fragment was due.

What can still be reported wrongly at the ends:

- A copy that would have come much later than usual (a stray one), when its port stopped in between:
  it was due before the last frame, so it is a copy missing. The same holds at the start for a copy
  that came much earlier than usual.

### Sequence numbers

Each VL frame carries a one-byte sequence number (SN) just before its FCS. Per VL, the sender
starts at 0 after it restarts, adds one for each frame and wraps from 255 to 1 (ARINC 664 P7-1,
3.2.6.1). A receiving End System checks the SNs of each network on its own (3.2.6.2.1): it accepts
a frame whose SN is one or two after that of the VL's previous frame received on that network,
whether that frame was passed on or not (two allows for one lost frame); it also accepts a frame
with SN 0 and the first frame after its own reset, and discards the others. The SN 0 is sent only
after the sender restarts.

Scope makes the same check on each channel, in time order, for every VL frame not sent by the
capture host, on a VL sent on both networks or on one, with or without a table. A frame's network is
the one its source MAC names, else the channel's, so a port that carries frames of both networks
checks each network on its own. The first frame of a network and VL on a channel has no frame
before it and is never warned. Each frame is compared with the frame before it, warned or not, as
a receiver does.

- **SN outside the receiver's window** (`sn_rejected`): an SN that is not 0 and not one or two
  after the previous one; a receiver would discard the frame. A repeated SN, a step back, a jump,
  two SNs swapped, and the first frame after two or more lost frames give it. One lost frame (a
  step of two) is not an SN fault: its empty slot shows as a missed slot or a copy missing.
- **SN restarted at 0** (`sn_restart`): SN 0 on a frame that is not the first of its network and
  VL on its channel. A receiver accepts it, but it means that the sender restarted during the run,
  or wrapped from 255 to 0 instead of to 1. When the whole End System restarted, the slots and
  the lateness begin again too (see "A restart of the End System").
- **Copies with different SNs** (`copy_sn_differs`): two copies paired by the second pass (see
  "Networks A and B") whose SNs differ. A receiver's redundancy management tells copies by their SN
  (3.2.6.2.2), so it would take the two for different frames. Such pairs come in stretches: after a
  jump on one network, every later pair of the VL differs. One warning stands for each stretch of a
  VL's pairs, in the order of the frames on A, and names the first pair of it. It sits on the copy
  of that pair that has no SN warning of its own, so that its pink chip leads to a pink frame; when
  both copies or neither have one, on the later copy, and on A when the two are at the same time.
  The skew of such a pair is measured like any other.

The frame of an SN warning is red. In the details its `SN` field reads the SN with the reason as a
filled red label (white text on the frame red): `119, after 19: a receiver drops it` or `0: the
sender restarted`; the `Sequence Number` row of the field tree and the SN byte of the dump are
filled red as well. Both copies of the pair a
`copy_sn_differs` names are pink, and each has a field `Copy SN` after `SN`, in pink, with the other
copy's SN and network (`21 on B`).

What these checks do not see:

- A sender that skips one SN with no frame lost: the step of two is in the window, and each frame
  still fills its slot.
- A sender that gives one IPv4 identification to two frames of a VL that follow each other: when
  the two swap their SNs on one network, or one network's SNs run one ahead, a frame shares SN and
  identification with its neighbour's copy a BAG away. The first pass pairs the two (see "Networks
  A and B"), so the fault shows as `copy_skew` a BAG apart, with the late, copy missing or
  unmatched marks a stray copy can bring, and not as `copy_sn_differs`. `sn_rejected` still flags
  the SN fault on that network.
- A VL whose integrity checking is turned off: the configuration table can turn it off per VL
  (3.2.6.2.1), but the table scope reads has no such setting, so every VL is checked.
- Frames the capture dropped (`drops` in the summary) are missing from their channel, so a frame
  after two or more dropped frames of its VL shows as an SN outside the window, although the board
  sent it in sequence. Read the drops before taking an SN warning for the board's; with the warning
  "lost frames unknown" the file cannot tell.
- Frames left out for an implausible time stamp (`stamps_dropped`, "frames with implausible stamps
  left out") are missing from their channel the same way: two or more of them in a row on a VL
  can give the same false SN warning.
- Without the port clock offset no copies are paired, so there is no `copy_sn_differs`.

### Frame checks

Scope checks the length and the header fields of each VL frame. The rule it follows: with a
configuration table, the traffic is checked for conformance to that table; without one, the run
gets the `no_table` warning (`table_unusable` when the table cannot be read) and only the general
errors are checked, those that need no table (the Ethernet, IPv4 and ARINC 664 P7-1 frame
rules). Each check below says on which side it is:
**general** (with and without a table) or **table** (only with a table that can be read).

The checks look at every VL frame not sent by the capture host. A frame sent by the host is left
out, as it can be captured before its card pads it; a frame that is not parsed and other traffic
have warnings of their own and are left out too. The table checks also leave out a frame whose VL
is not a transmit VL of the table: that frame is already `unmatched`. A VL's record is the first
transmit record of the table with its VL number, on whatever network, and its transmit ports are
the ports of that record.

- **Frame under 64 bytes** (`frame_short`, general): the frame from the destination MAC to the FCS
  (the captured bytes and the 4 bytes of FCS) is under 64 bytes, the Ethernet minimum; a switch
  discards it (P7-1, 4.1.1.2 and 4.2.1).
- **Frame over Lmax** (`frame_long`, table): the frame with its FCS is longer than the VL's Lmax
  (P7-1, 3.3.3.1, 4.1.1.2 and 4.2.1).
- **Wrong constant field in the source MAC** (`source_mac`, general): the first three bytes of the
  source MAC are not `02:00:00`, or one of the five low bits of its last byte, below the
  Interface_ID, is set (P7-1, 3.2.5.2, Figure 3-11). The User_Defined_ID is not compared, and an
  Interface_ID that names neither network gives "network taken from the interface" (see "Channels
  and VL rows").
- **Wrong IPv4 header checksum** (`ip_checksum`, general): the ones' complement sum of the
  header's 16-bit words, options included, is not all ones (RFC 791, 3.1; P7-1, Attachment 2,
  Table 2-3). The chip and the details give the checksum found and the one the header should have.
- **IPv4 total length does not match the frame** (`ip_length`, general): the total length is under
  21 (P7-1, 3.3.3.2.1: the header and at least one byte), or it is not the number of bytes from the
  IPv4 header up to the SN, which sits just before the FCS (3.2.6.1). A smaller total length is
  accepted only in a frame of exactly 64 bytes, which may be padded; what the padding holds is not
  looked at. A longer frame with spare bytes is warned, although a receiver could still read it.
- **IPv4 destination not in the table** (`ip_destination`, table): the destination address is
  that of no transmit port of the VL (P7-1, 3.4.1.4.2 and 3.4.1.5.1). A port sends to
  `224.224.<VL ID>` when its record names a multicast destination, and to the unicast address
  `10.<User_Defined_ID>.<partition>` of the destination End System when it names a unicast one; a
  SAP port, or a port whose kind of destination is unknown, allows any address. The address is held
  against the ports whose UDP ports the frame has (see the next rule), or against every transmit
  port of the VL when it has the UDP ports of none or its UDP ports are not read. So a frame with
  wrong UDP ports gets `udp_ports`, and `ip_destination` only when its address is that of no port
  of the VL.
- **UDP ports not in the table** (`udp_ports`, table): the UDP source and destination ports,
  taken as a pair, are those of no transmit port of the VL (P7-1, 3.4.1.1 and 3.4.1.5.1); a wrong
  source port is found as well as a wrong destination port. Of a SAP port only the source port is
  compared, as the partition gives the destination (3.4.1.5.2). The ports are read only in the
  first fragment of a message whose IPv4 header has no options.

The last two are not checked on a VL that has no transmit port in the table. One frame may get
several of these warnings, each kind once. A frame with a wrong field keeps everything else: its
slot, its lateness, its copy on the other network and its place in the SN sequence of its VL.

The frame of such a warning is red, as one of an SN warning, and so is its chip. A chip names its
first frame and what is wrong with it, then the count when there are more:
`A · VL 17 SN20: 54 bytes with FCS, under 64`, `140 bytes with FCS, over Lmax 128`,
`source MAC 02:55:00:01:02:20, constant field wrong`, `IPv4 checksum 0x1235, should be 0x1234`,
`IPv4 total length 96, the frame holds 92` (or `IPv4 total length 20, under 21`),
`IPv4 destination 224.224.0.99 not in the table`, `UDP ports 1100 → 2999 not in the table`.
`info` lists them by kind with the names above, and `warn KEY` finds them (see "Search").

The details panel shows what is wrong as a filled red label (white text on the frame red), in
three places:

- in the list of values on the left: `Captured` reads the length with the FCS and the limit, `50 B: 54 with
  FCS, under 64` or `136 B: 140 with FCS, over Lmax 128`; `UDP ports` reads `1100 → 2999: not in
  the table`; after `Fragment` come the fields of the other checks, each only on a frame that has
  its warning: `Source MAC` (`02:55:00:01:02:20: wrong constant field`), `IPv4 checksum`
  (`0x1235: should be 0x1234`), `IPv4 length` (`96: the frame holds 92`, or `20: under 21`) and
  `IPv4 dest.` (`224.224.0.99: not in the table`);
- in the field tree, the row of the wrong field: `Source: Constant field` and/or
  `Source: Interface_ID` for `source_mac` (the row of the part that is wrong; the five zero bits
  share their byte with the Interface_ID), `Header checksum`, `Total length`,
  `Destination address`, and both `Source port` and `Destination port` for `udp_ports`;
- in the dump, the bytes of those fields.

The length of a frame is in no field of the frame, so `frame_short` and `frame_long` mark no row
of the tree and no byte: their reason is shown only on the `Captured` line.

What these checks do not see:

- Fields of the table not compared with the frame: the End System's User_Defined_ID (in the
  source MAC and the IPv4 source address), the partition (the last byte of the IPv4 source
  address), the IPv4 time to live and type of service, and a port's largest message against the
  UDP length.
- Frames sent to the End System, on its receive VLs: their Lmax, UDP ports and address are not
  checked; such a frame is `unmatched`.
- General rules not checked: the UDP length against the datagram, the UDP checksum when one is
  used, an IPv4 header with options (P7-1 forbids them; such a frame has its checksum checked but
  not its UDP ports, and its address is held against every port of its VL; the details and the
  search read its UDP ports after the options, while the field tree shows the UDP header at byte
  34), and the Ethernet
  maximum of 1518 bytes on a VL whose Lmax is larger or that is not in the table.
- A later fragment of a message carries no UDP header, so its address is held against every
  transmit port of its VL: the address of another port of the same VL passes.
- The length of a frame on a VL that is not in the table, which has no Lmax to compare.
- Frames under 64 bytes that the capture port itself drops as runts never reach the file, and a
  sending card may pad a short frame to the minimum before it leaves; `frame_short` sees only the
  short frames that were captured as sent.
- A capture that cuts frames (a short snap length) shows as `ip_length` on every frame cut,
  below 60 captured bytes also as `frame_short`, and can hide a `frame_long`.
- The link speed, the queue depth of a port and the sub-VLs are in the table but not in a
  captured frame, and cannot be checked from it.
- SkewMax, the time with which a receiver's redundancy management tells the two copies of a frame
  apart, besides their SN (P7-1, 3.2.6.2.2): the system integrator sets it, and the table scope
  reads does not carry it. Copies more than 0.5 ms apart are `copy_skew` (see "Networks A and
  B"), but whether a receiver would take the later copy for a new frame and deliver it twice is not
  checked.

### Other traffic

Frames that are not VL frames are labelled by protocol (ARP, IPv4/ICMP, IPv4/TCP, IPv4/UDP, TFTP).
"Not parsed" is only for VL-like frames that fail their checks (too short, wrong constant, not
IPv4/UDP, no network). A frame whose source MAC is the capturing host's own port MAC shows
"Sent by: capture host" in its details and has a thin outline. Its time stamp may come from
another clock than those of the received frames: the frame is drawn at its stamp, not corrected,
its start in the details is marked "approx. (another clock)", and one warning per channel says so.
A capture made with the capture recorder has no such frames: the recorder leaves out what its own
computer sends.

### Details

A click on a frame selects it and opens the details panel ("Details" toggles it); it does not
move the markers. A click on empty space changes nothing. The panel shows:

- on the left, the list of the frame's values (network and port, VL and SN, the SN of the other copy on the pair a
  `copy_sn_differs` warning names (see "Sequence numbers"), start, time on the wire, captured
  length, protocol, UDP ports, fragment, the fields of the frame checks a frame fails (see "Frame
  checks"), slot, lateness, A/B skew), some of them in the colour of a warning they are about
  (see "Colours" under "Warnings"); for a frame at an end of the capture, why it has no copy or
  its message is cut (see "The ends of a capture");
- a field tree of the frame's layers;
- a dump with offsets, hex and an ASCII column, each field group in its own tint.

A wrong field (an SN out of sequence, a field a frame check finds wrong) is a filled red label
with white text, the look of a red frame: its value in the list on the left, its row in the tree and
its bytes in the dump. When a frame is newly selected, each of the three columns scrolls to its
first wrong field, so what is wrong is in view.

Clicking a byte in the dump or a row in the tree selects that field in both. A selected field is
shown in the full colour of its group. A selected wrong field keeps its red: its tree row gets a
white edge, and its bytes one thin white outline around them as a group, in the hex and in the
ASCII column alike: outside the hex cells, so that it never covers the digits, and along the
edge of the characters, which touch, so that it covers no other character.

A click anywhere in the panel (title, fields, tree, dump; not on ×) brings its frame back into
view: when the frame is not fully visible, the view moves, with the zoom kept, to centre it in
time and to show its row; when it is visible, nothing moves. A double click on the panel's title
also zooms, so that the frame takes about a third of the timeline's width.

The panel is made higher and lower by dragging its upper edge; the timeline keeps some room above it,
except in a very low window.

## Controls

| Action | Control |
|---|---|
| Select a frame, open its details | click on the frame |
| Marker M1 / M2 at the pointer | key `1` / `2` over the rows |
| Move a marker | drag its line in the timeline or its handle on the time axis |
| Step the active marker to the previous / next frame edge | `←` / `→` |
| Switch the active marker | `Tab` |
| Clear the markers | `Esc` (search bar closed), or Clear markers |
| Open the search bar | ⌘F (other systems: Ctrl+F), or the magnifier button |
| Next / previous match | Enter / ⇧Enter in the search field, ▼ / ▲ beside it; ⌘G / ⇧⌘G (other systems: Ctrl+G / Shift+Ctrl+G) |
| Close the search bar | `Esc` |
| Zoom at the pointer | macOS: pinch or ⌘-wheel; other systems: Ctrl-wheel; the − and + buttons |
| Pan | macOS: sideways swipe; other systems: shift-wheel |
| Scroll the rows | vertical scroll, or the scrollbar at the right (click its track to page, drag its thumb) |
| The whole run in view | Fit all |
| Jump in the run | click or drag in the Overview |
| Open or close VL rows | click on a channel label |

While a text field has the keyboard (the search field, a field of the capture dialog), the keys
go to the field.

## Markers

The two markers M1 and M2 measure time. The marker bar shows their times and M2 − M1, positive
when M2 is to the right; only negative numbers carry a sign (`−0.16 ppm`).

- **Placing.** Key `1` puts M1 and key `2` puts M2 at the pointer, in the row under it. Over a
  frame (or within a few pixels of one in that row), at any zoom, the marker goes to the frame's
  start when the pointer is on the left half of the box, and to the end of its FCS when it is on
  the right half. The start is the left edge of the box, where the preamble begins. Between
  frames the marker snaps to the nearest frame edge or slot of the row within a few pixels, and
  else stays at the pointer.
- **Dragging.** A marker can be dragged by its line in the timeline or by its handle, a small
  triangle on the time axis; the pointer changes over a marker that can be grabbed. A drag snaps
  the same way.
- **Active marker.** The marker set or dragged last is the active one, shown in bold in the marker
  bar. `Tab` makes the other one active.
- **Stepping.** `←` and `→` move the active marker to the previous or next frame edge (a frame's
  start or the end of its FCS) in that marker's own row, and the view follows, with the zoom kept,
  so that the marker stays in view. A marker placed on a frame takes that frame's VL row, even
  when it was placed in the channel row; one placed between frames keeps the row it was placed
  in. Each marker keeps its own row: setting one never changes the other's. A marker set with
  `--m1` or `--m2` takes the VL row of the selected frame at its first step and keeps it; with
  no VL frame selected, it steps over the edges of every channel.
- **Edge sign.** In each row where a marker is on a frame's start or on the end of its FCS, a
  small triangle in the marker's colour sits beside the line, its tip towards the frame: left of
  the line on a start, right of it on an end. It shows which edge the marker is on even when the
  frame is narrower than a pixel at the zoom chosen.
- **Clearing.** `Esc`, when the search bar is closed, clears both markers; so does Clear markers.

## Search

The search bar finds frames by their parameters and steps through them. ⌘F (Ctrl+F on other
systems) or the magnifier button opens it with the keyboard in its field; the field takes a query
as you type.

- The counter beside the field shows the match shown and the count (`3 of 41`), or `no matches`.
- Enter goes to the next match and ⇧Enter to the previous one, wrapping round at the ends; the ▼
  and ▲ buttons beside the counter do the same (they are greyed when there is nothing to step
  to). With the bar closed, ⌘G and ⇧⌘G (Ctrl+G and Shift+Ctrl+G) step through the last query.
- Going to a match centres it in time and shows its row, with the zoom kept; a frame is selected
  with its details open. A match that is an empty slot is centred but has no frame to select.
- While the bar is open, every match in view has a thin outline.
- `Esc` closes the bar and drops the outlines; the markers stay.
- A term that does not parse outlines the field in red and shows a hint under it as a filled red
  label (white text on the frame red), such as `vl: a VL number, e.g. vl 17`. A VL or network
  the run does not have is named in the counter (`VL 99 is not in the run; present: VL 17, VL 18,
  VL 19`).

### Queries

A query is terms separated by spaces; a match meets every term. Keywords are case-insensitive,
numbers are decimal, and a keyword given twice is an error (`vl: given twice`). An operator of
`len` may stand apart from its number (`len > 100`).

| Term | Values | Matches frames | Matches empty slots |
|---|---|---|---|
| `vl N[,N…]` | VL numbers | VL frames of those VLs | slots of those VLs |
| `net A` / `net B` | network | frames of that network's channel | slots of that network's channel |
| `sn N` / `sn A..B` | 0–255, inclusive | VL frames with that sequence number | never |
| `t T` / `t T1..T2` | time on the axis | `t T`: the frame on the wire at T; `t T1..T2`: frames starting from T1 to T2 | slots at T / from T1 to T2 |
| `len N` / `len >N` / `len <N` / `len >=N` / `len <=N` / `len A..B` | bytes as captured (no FCS) | frames of that captured length | never |
| `warn` / `warn KEY[,KEY…]` | warning keys (below) | frames carrying such a warning (any of the keys below for a bare `warn`) | slots carrying it |
| `arp` `icmp` `tcp` `udp` `tftp` | — | other traffic of that protocol | never |
| `other` | — | any parsed frame that is not VL traffic (`unparsed` frames are not included) | never |
| `unparsed` | — | frames that could not be parsed | never |
| `vlframes` | — | VL frames | never |
| `host` | — | frames sent by the capture host | never |

- **Traffic words.** `arp`, `icmp`, `tcp`, `udp`, `tftp`, `other`, `unparsed`, `vlframes` and
  `host` may be listed together and then mean any of them: `vlframes arp` finds VL frames and ARP
  frames.
- **Times** are a number with a unit `ns`, `us`, `ms` or `s` (`10ms`, `10.25ms`, `250us`, `-5ms`;
  the minus may also be `−`); a bare number is ms. In a range a unit written only at the end
  applies to both ends (`10..20ms`), and each end may carry its own (`10us..2ms`). The first end
  of a range is not after the second, in `t`, `sn` and `len` alike.
- **Warning keys** for `warn`: `late`, `unmatched`, `missing`, `copy_missing`, `copy_skew`,
  `copy_sn_differs`, `sn_rejected`, `sn_restart`, `frame_short`, `frame_long`, `source_mac`,
  `ip_checksum`, `ip_length`, `ip_destination`, `udp_ports`, `unparsed`, `incomplete_message`,
  `other`, `host_frame`, `network_from_interface`, `networks_mixed` (the keys of
  `info-json.md`). A key about the whole run or a channel, such as `no_table`, is an error. After
  `warn`, `other` and `unparsed` are read as warning keys. `host_frame` marks only the first frame
  sent by the capture host on each channel; `host` finds them all. `copy_skew` marks the later copy
  of a pair too far apart; `copy_sn_differs` marks one copy of the first pair of each stretch (see
  "Sequence numbers"); `sn_rejected` and `sn_restart` mark the frame whose SN is at fault, and
  the keys of the frame checks the frame whose length or field is wrong (see "Frame checks").
- **Empty slots** are found only by `warn` (bare, `missing` or `copy_missing`), narrowed by `vl`,
  `net` and `t`; `sn`, `len` and the traffic words leave them out. A query without `vl`, `sn`,
  `len`, `warn` or a traffic word finds every frame.
- Matches are in time order; a frame with two warnings is one match.

Examples: `vl 17 warn late`, `vl 17,18 net A sn 0..9`, `t 10..20ms len >1000`, `arp tftp`,
`warn missing,copy_missing net A`.

`softes664-scope info FILE --find QUERY` lists the matches without a window, one line each, or as
JSON with `--json` (`info-json.md`).

## Warnings

Each chip names a kind of finding and its network, with a count. A click on a chip opens the
search bar with the chip's query (for example `warn late net A`, `other net A` or `host net A`)
and goes to its first match at or after the centre of the view, the first one when none is later;
Enter then steps through them. Chips about the whole run or a whole channel do not search.
`softes664-scope info FILE` prints the same list as text.

The kinds:

- late frame, missed slot, unmatched frame, copy missing on the other network, copies too far apart,
  copies with different SNs, SN outside the receiver's window, SN restarted at 0, incomplete
  message;
- the frame checks: frame under 64 bytes, frame over Lmax, wrong constant field in the source MAC,
  wrong IPv4 header checksum, IPv4 total length does not match the frame, IPv4 destination not in
  the table, UDP ports not in the table;
- no clock fit, phase ambiguous between the networks, port clock offset not usable;
- not parsed, other traffic (by protocol), frames sent by the capture host;
- network taken from the interface, link speed unknown, console unusable, no table, table
  unusable, no console, expected periods not used, Lb or `late_max` implausible;
- checks not done (grey, see "Checks not done"): lost frames unknown, A/B skew not checked;
- no frames, truncated file, time stamps dropped, drops (red when a port dropped frames), frames
  of both networks on one port (red), a port set as the other network than its frames (red).

### Checks not done

Two warnings say that scope could not check something, not that the End System is at fault:

- **`lost frames unknown: the file has no counts`**: the file does not say how many frames the
  capture dropped, so a frame may be missing because the capture lost it. A trio and
  every file that `pack` makes have this warning always. So does a capture that was interrupted
  before it was closed, and one in which the recording of a channel did not end well, for example because
  the link was down at the stop ([agent-service.md](agent-service.md#what-happens-to-the-cards), "What
  happens to the cards"). When only one port has no count, the chip names its network: `B · lost frames
  unknown: no count for this port`.
- **`A/B skew not checked: no offset between the port clocks`**: frames came on both networks and the
  table sends a VL on both, but the time between the two copies of a frame could not be checked
  against its limit, nor were their sequence numbers compared (see "Networks A and B"). When the file
  has an offset with too large an error, "port clock offset not usable" says so instead. Without a
  table, or with one that sends no VL on both networks, the skew is never judged, so there is no such
  warning.

Their chips are grey, as that of other traffic. They name no frame: no frame, slot or place in the
timeline has their colour, a click on them does nothing, and `warn` does not find them.

### Colours

A warning's chip is drawn exactly like the frames it names: its ground is the main colour of those
frames and its text is the colour of the text on them, in every family. A click on the chip of a
warning that names frames goes to frames that look like it.

| Colour | Chip and frame | Warnings | Frames |
|---|---|---|---|
| orange | dark text on orange | late frame, unmatched frame, incomplete message, copy missing, network taken from the interface | the frame the warning names; for copy missing, the frame whose copy is missing; for the network taken from the interface, every frame whose network came from its interface |
| pink | dark text on pink | copies too far apart, copies with different SNs | both copies of the pair |
| red | white text on red | SN outside the receiver's window, SN restarted at 0, the seven frame checks (see "Frame checks"), frames of both networks on one port | the frame whose SN, length or field is wrong; for both networks on one port, every frame of the other network on that port |
| grey | light text on grey | not parsed, other traffic, frames sent by the capture host | the frame the warning names; for the host, every frame it sent on that port |

A chip whose warning names no frame is drawn as a frame of its family: red for drops, a table that
cannot be read, no frames and a port set as the other network than its frames; grey for a check that
was not done; orange for the other warnings about the whole run or a channel, such as no table.

A missed slot names a slot, not a frame: it is the orange triangle. A frame that is not parsed
keeps its red-orange outline, and a frame of the host its thin outline. A frame that several
warnings name takes grey first, then red, then pink, then orange. Zoomed out, a bar that stands
for several frames is red when one of them is, else pink, else orange, and grey only when all of
them are. The list of the legend names the frame colours: orange `late, or copy missing on the
other network`, pink `copies too far apart or with different SNs`, red `wrong SN or frame field`,
grey `not parsed`.

Two looks are no warning and have no chip (see "The ends of a capture"); the legend has each only
when the file has it. A hatched area is `no frames of this network`. A pale blue frame with a dashed
border is `no copy or message cut at the edge of the capture: not a fault`; any warning's colour goes
before it, and zoomed out a bar is pale only when all its captured VL frames are.

In the details, a wrong field is a filled red label with white text, in the list of values, the
field tree and the dump: the `SN` of a frame with an SN warning, and the fields of the frame checks
(see "Frame checks"). `Copy SN` and the skew of copies too far apart are pink text, and the
lateness of a late frame, the `Slot` of a VL frame without one and a missing copy orange text.
