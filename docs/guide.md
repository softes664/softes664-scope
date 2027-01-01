<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# Viewer guide

`softes664-scope view` shows the frames of an End System capture on a time axis: which frame left when, and
what it held. For a recording it also starts the capture analyzer and shows what that found: the times
of the configuration table over the frames, the frames that are missing there, and every fault at its place.
The window judges nothing by itself.

## Opening a run

- `softes664-scope view PATH`, where `PATH` is a recording of a capture (below), a `*.scope.pcapng` file
  (`file-format.md`), the `.pcap` of a trio or of a board run's folder (both layouts in `trio-format.md`)
  or a pcapng of another program.
  `softes664-scope` with no arguments opens an empty window. To record an End System of your own, see
  [agent-service.md](agent-service.md).
- In the window: "Open…", or drop a file on it. "Capture…" takes a new capture through the
  capture agent ([agent-service.md](agent-service.md#the-first-capture), "The first capture"). It
  shows and stops only its own capture
  ([agent-service.md](agent-service.md#sharing-a-capture-machine), "Sharing a capture machine").
- A file that cannot be read is refused with its reason, also a table that is there but cannot be opened. A table
  whose contents cannot be decoded is no such error: the frames are shown, and the row above the timeline says
  `table unusable` with the reason.
- **A capture** has a folder of its own, with these files:
  - `NAME-A.pcapng` and `NAME-B.pcapng`, the recordings of the two networks. **Open either one: the viewer
    shows both networks as one capture.** With `.failed` after the name a recording did not end well: it
    opens too, with the frames up to then;
  - `NAME.table.bin`, the configuration table;
  - `NAME.capture.json`, the note of the capture agent: the End System, the times, and how far the clocks
    of the two ports are apart;
  - `NAME.user.json`, your own note and the number of periods, when you gave them;
  - `NAME.commands.log`, what your own commands wrote, when the viewer ran some before or after the capture
    ([agent-service.md](agent-service.md#commands-of-your-own));
  - `NAME-A.result.txt`, `NAME-B.result.txt` and `NAME-AB.result.txt`, when the analyzer judged the capture
    ("The analyzer's result" below);
  - `NAME-A.pcap` and `NAME-B.pcap`, only with `capture --pcap`: the same frames and time stamps for
    programs that cannot read the recordings, such as those with Apple's libpcap 1.10.1.
- To pass a capture on, give the whole folder. The viewer finds the files by their names, so keep the names
  and keep the files together. Only the recording has to be there: without the agent's note the frames of A
  and B are not on one clock, and the window says so. [file-format.md](file-format.md#the-files-of-a-capture) has the details.
- A capture without a table (`capture --speed`, or copied by hand) shows its frames alone; the speed for the
  wire time comes from the agent's note. Give it a table with the button
  "Choose table…" at the right end of the row above the timeline: the viewer copies the file you choose beside the
  recordings, as `NAME.table.bin`, and opens the capture again. It writes over no file.
- The capture analyzer, `scope-analyze`, judges the recording of network A or B, one per run, against the
  configuration table ([analyzer.md](analyzer.md)). The viewer starts it by itself. A run of its own (`--capture-a`, `--capture-b`) compares
  the recordings of both networks with each other; they need the readings of the card's clock, which the capture
  recorder writes from its version 0.2.0 on. ["The analyzer's result"](#the-analyzers-result) tells what its
  verdict is worth, and which files it judges.
- A capture has no filter: it holds every frame that the port received undamaged. Damaged ones are only
  counted, as drops.
- The recordings made of a fault scenario open the same way; [fault-scenarios.md](fault-scenarios.md)
  tells how to make one.

## `pack` and `info`

Both work without a window, on every kind of file that `view` opens, except that `pack` refuses a
`.scope.pcapng`, which is packed already, and a recording of a capture, which opens as it is. The examples here and below use the samples in the folder
`tests/data` of the [repository](https://github.com/softes664/softes664-scope): run them in a checkout,
or give the path of your own file.

```
softes664-scope pack tests/data/tx_100.pcap -o tx_100.scope.pcapng   # one file of capture, table and log
softes664-scope info tx_100.scope.pcapng             # summary as text
softes664-scope info --json tx_100.scope.pcapng      # the same as JSON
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
- **`info FILE`** prints what the files of the capture say: the End System, the link speed, the board's timer
  and period count, the board's own Lb and `late_max`, the dropped frames and lost links, the frames of each VL,
  other traffic, frames that could not be parsed and what the recording lacks. Then it prints the verdicts of the result files beside the recordings. It judges
  nothing itself and starts no analyzer; without a result there is no verdict, and a `FAIL` does not change
  its exit status. Given one recording of a capture it tells of the whole capture. `--json` prints one JSON
  object ([info-json.md](info-json.md)).
- **`info FILE --find QUERY`** lists the frames that match a query (see "Search"),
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

- **Header**: the name of the file or of the capture, and the buttons (Open, Capture, zoom − and +, Fit all, Clear markers,
  Summary, Details). In a small window the names give way to the buttons; the window title has
  both. When a file cannot be opened, the reason stands there, shortened if it has to be; the
  pointer on it shows all of it.
- **Summary**, when open: the Summary button shows and hides it, its × closes it, and it is hidden
  whenever a file is opened. It holds the End System, channels and their capture ports, link speed
  and the number of transmit VLs, frames and drops per channel, how often the link was lost (see "Lost
  links") and the note. In a capture made with the capture
  recorder the drops hold the frames that the card found damaged too (a wrong FCS, for example); one such
  frame can count more than once. `A 0 · B unknown` means that only the drops of B are not known. An older
  file can also hold `Lb` and `late_max`, the limit and the worst lateness by the board's own account; nothing is
  judged by them. A field
  without any value is left out; where only one network has a value, the other shows `—`.
- **The row above the timeline**: what the analyzer said ("The analyzer's result"), then in grey what the
  recording says of itself ("What a recording says of itself"). The row is absent when there is
  neither.
- **Marker bar**: M1, M2 and M2 − M1, the active marker in bold; at its right the magnifier
  button, which opens or closes the search bar.
- **Search bar**, when open (see "Search").
- **Timeline**: the time axis in ms or us from the first frame, and one row per channel. Time 0 is the first
  frame of any kind; a file opens at the first 20 ms of the VL frames, with results that are there already at the
  earliest fault.
- **Overview**: a minimap of the run with the visible part marked.
- **Legend**: a line with the colours and marks that this file has. With the pointer on it, a list above it says
  what each of them means; in the smallest windows it may cover the line.

### Channels and VL rows

A channel is one network (A or B) of the run. Its row holds every frame of that network. The network of a
recording is the one in its name: with the cables of A and B exchanged, the rows stay as the files are named, and
the analyzer reports the frames. In a file that names no network it is the one that most frames name in their
source MAC. When no frame names one either, the row says `Network unknown` with the port, and has no VLs of the
table. A click on the channel label opens or closes one row per VL below it, labelled `VL 17` (VL numbers are
always decimal), with a table also with the VL's BAG and Lmax. The rows are those of the VLs that the table sends
on this network, then those of other VLs with frames.

Each frame is a box as long as its time on the wire, with its sequence number (SN) when the zoom allows.
That time covers more than the bytes in the capture. The parts the capture does
not hold are computed from the frame length and drawn lighter: preamble and SFD (8 bytes) before
the captured bytes, then the FCS (4 bytes) and the inter-frame gap (12 bytes). Between frames the
line is idle and the row is empty. When the frame of a VL is off-screen to the left, its last
sequence number is shown at the left edge of the row.

Without a result the timeline has these frames and the lost links, and nothing else.

### The schedule over the frames

A result says to which entry of the table each frame belongs and how late it came. The viewer draws this
over the frames of that network:

- **Triangle**, in the row of the VL: the time of an entry of the table.
- **Dashed red outline**: a **missed** frame. The analyzer found an entry without a frame there. The outline
  stands at the time of the entry, as long as the longest frame of the VL (its Lmax), in the row of the VL and in that
  of the channel.
- **Dashed grey outline**: an entry whose frame was **lost with the link**. This is no fault.

The outlines reach from the first to the last frame that the analyzer found in its time; before and after them
nothing is known of missing frames. Zoomed out, where many entries fall on one pixel, one is drawn, a
missed one first.

The capture card's clock is not the End System's clock, so the analyzer fits the times of the table to the
frames. Of the frames in their time the earliest against the table has a lateness of 0, and all others count
from it; a frame out of its time can come before its entry and then has a negative one. A delay that all frames
share cannot be seen in a capture. [analyzer.md](analyzer.md#pauses-and-placement) tells how the frames are
placed.

When single frames do not fit the schedule, the analyzer can often still tell the places, and it names the late,
early, missing and doubled frames. Sometimes it cannot, for example in a recording with many faults or a very
short one. Then there are no triangles and no outlines, and the list at the right has what it could find: the first
frame with which the recording no longer fits, or that only the frames before the first pause were looked at. In
the details `Slot` then says `not determined`, stands without `Lateness`, or is left out.

`Network A: schedule cannot be shown` in the row above the timeline means that the times in the result of A do not match
the recording. Its verdict and its faults are shown all the same.

### Colours of the frames

| Look | Meaning |
|---|---|
| blue | a frame without a remark |
| red | the analyzer found a fault in it, for example a frame out of its time |
| grey | other traffic, or a frame that is not parsed; with a result also a frame on which a check was not made |

A frame that the capture host sent is grey with a thin outline.
Zoomed out, a bar that stands for several frames is red when one of them is, and grey only when all of them are.

Blue is no praise of a single frame: when the analyzer cannot tell the places, it may not be able to say which
frame is wrong. The fault is then the whole run's.

### What a recording says of itself

These grey texts in the row above the timeline are no judgement. They say what the recording lacks, and a click
on them does nothing. `A: ` or `B: ` before one names its network.

| Text | Meaning |
|---|---|
| `3 frames not recorded` | the capture dropped them, or the card found them damaged |
| `link lost 2 times` | see "Lost links" |
| `file cut or damaged after 2000 frames` | the frames before that place are shown |
| `no frames recorded` | the file holds no frame |
| `2 frames left out: impossible time stamp` | their time cannot be right, so they are not shown |
| `table unusable: ...` | the contents of the table cannot be decoded, for the reason given |
| `clocks of A and B not aligned` | the offset between the two port clocks is not known. The rows of A and B can be shifted against each other |

Whether the capture dropped frames is not known of every file. Only the summary tells: `Drops` says `unknown` or is
left out. The summary also gives the error of a known clock offset: `aligned ± 120 ns`.

### Lost links

The capture recorder marks in the recording where the link of a port was lost. The viewer shows it:

- **In the timeline** the rows of the network are hatched from the last frame before the loss to the first
  one after it, with the words `link lost` where they fit. The area is as long as the time without frames, not
  as the loss itself. After a loss that no frame followed it reaches to the end of the capture. The pointer
  on it shows the text, for example
  `Link of network B lost 2 times between 12.301 ms and 14.870 ms`. Zoomed out, losses close to each other
  are one area.
- **In the row above the timeline** stands how often it was lost, for example `B: link lost 2 times`.
- **In the summary** `Link lost` has the number for each network, for example `A 0 · B 2 (3 damaged
  frames)`: the frames that the card found damaged around the losses. One damaged frame can count more than
  once. `unknown` stands for a recording that is not whole or is missing.

A lost link is no fault. The analyzer knows these places and does not count the frames as missing that would
have come in them. Only recordings have these marks; a `*.scope.pcapng` or a pcap shows nothing of it.

### Other traffic

A VL frame is IPv4 to a group, locally administered MAC address, but not to the broadcast one. Other frames are
labelled by protocol (ARP, IPv4/ICMP, IPv4/TCP, IPv4/UDP, TFTP). "Not parsed" is a frame too short for its headers,
a VL frame that is not UDP or names no network, and a frame to 03:… that is not IPv4.
A frame whose source MAC is the capturing host's own port MAC shows
`Sent by` `capture host` in its details and has a thin outline. It is drawn at its stamp, to which no offset
between the port clocks is applied.
A capture made with the capture recorder has no such frames: the recorder leaves out what its own
computer sends.

### Details

A click on a frame selects it and opens the details panel ("Details" toggles it); it does not
move the markers. A click on empty space changes nothing. The panel shows:

- on the left, the list of the frame's values (below);
- a field tree of the frame's layers;
- a dump with offsets, hex and an ASCII column, each field group in its own tint.

The list begins with the faults of the frame, and with the checks on it that were not made, each with its code.
With a result, two values from the schedule follow:

- `Slot`: the entry of the table that the frame belongs to, for example `period 0, entry 3`. Both count from 0,
  the periods from the first one in the recording;
- `Lateness`: the time of the frame after the time of this entry. A frame before its entry has a negative one.

After them stand network and port, VL and SN, the start, the time on the wire, the captured length, protocol, UDP
ports, IPv4 identification and fragment, as far as the frame has them, and at the end the `A/B skew`.

The **A/B skew** is the time between the two copies of a frame on networks A and B, from the result of the
comparison: `3.500 us (B − A) ± 9.114 us`. It is negative when the copy on B came first. How the clocks of the two ports
differ is known only roughly, and the value after ± says how far the skew can be off. A frame without a compared
copy has no such line.

A field that a fault names is a filled red label with white text: its row in the tree and its bytes in the dump.
In a frame that the viewer cannot take apart, for example with a wrong IP version, only the bytes are exact: the red
field is all of `Data`. When a frame is newly selected, the columns scroll to the first such field, so what is
wrong is in view.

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
| Next / previous fault of the analyzer | `↓` / `↑`, or `N` / `⇧N`; ▼ / ▲ over the list of faults |
| Open the search bar | ⌘F (other systems: Ctrl+F), or the magnifier button |
| Next / previous match | Enter / ⇧Enter in the search field, ▼ / ▲ beside it; ⌘G / ⇧⌘G (other systems: Ctrl+G / Shift+Ctrl+G) |
| Close the search bar | `Esc` |
| Zoom at the pointer | macOS: pinch or ⌘-wheel; other systems: Ctrl-wheel; the − and + buttons |
| Pan | macOS: sideways swipe; other systems: shift-wheel |
| Scroll the rows | vertical scroll, or the scrollbar at the right (click its track to page, drag its thumb) |
| All VL frames in view | Fit all |
| Jump in the run | click or drag in the Overview |
| Open or close VL rows | click on a channel label |

While a text field has the keyboard (the search field, a field of the capture dialog), the keys
go to the field.

## Markers

The two markers M1 and M2 measure time. The marker bar shows their times and M2 − M1, positive
when M2 is to the right; only negative numbers carry a sign (`−1.250 ms`).

- **Placing.** Key `1` puts M1 and key `2` puts M2 at the pointer, in the row under it. Over a
  frame (or within a few pixels of one in that row), at any zoom, the marker goes to the frame's
  start when the pointer is on the left half of the box, and to the end of its FCS when it is on
  the right half. The start is the left edge of the box, where the preamble begins. Between
  frames the marker snaps to the nearest frame edge within a few pixels, in the row of a VL also to a
  triangle of the schedule, and else stays at the pointer.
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
  with its details open.
- While the bar is open, every match in view has a thin outline.
- `Esc` closes the bar and drops the outlines; the markers stay.
- A term that does not parse outlines the field in red and shows a hint under it as a filled red
  label (white text on the frame red), such as `vl: a VL number, e.g. vl 17`. A VL or network
  the run does not have is named in the counter (`VL 99 is not in the run; present: VL 17, VL 18,
  VL 19`).

### Queries

A query is terms separated by spaces; a match meets every term. The same queries serve the window and
`info --find`. It finds frames only; faults stand in their list ("The list of faults"). Keywords are case-insensitive,
numbers are decimal, and a keyword given twice is an error (`vl: given twice`). An operator of
`len` may stand apart from its number (`len > 100`).

| Term | Values | Matches |
|---|---|---|
| `vl N[,N…]` | VL numbers | VL frames of those VLs |
| `net A` / `net B` | network | frames of that network's channel |
| `sn N` / `sn A..B` | 0–255, inclusive | VL frames with that sequence number |
| `t T` / `t T1..T2` | time on the axis | `t T`: the frame on the wire at T; `t T1..T2`: frames starting from T1 to T2 |
| `len N` / `len >N` / `len <N` / `len >=N` / `len <=N` / `len A..B` | bytes as captured (no FCS) | frames of that captured length |
| `arp` `icmp` `tcp` `udp` `tftp` | — | other traffic of that protocol |
| `other` | — | any parsed frame that is not VL traffic (`unparsed` frames are not included) |
| `unparsed` | — | frames that could not be parsed |
| `vlframes` | — | VL frames |
| `host` | — | frames sent by the capture host |

- **Traffic words.** `arp`, `icmp`, `tcp`, `udp`, `tftp`, `other`, `unparsed`, `vlframes` and
  `host` may be listed together and then mean any of them: `vlframes arp` finds VL frames and ARP
  frames.
- **Times** are a number with a unit `ns`, `us`, `ms` or `s` (`10ms`, `10.25ms`, `250us`, `-5ms`;
  the minus may also be `−`); a bare number is ms. In a range a unit written only at the end
  applies to both ends (`10..20ms`), and each end may carry its own (`10us..2ms`). The first end
  of a range is not after the second, in `t`, `sn` and `len` alike.
- Matches are in time order.

Examples: `vl 17,18 net A sn 0..9`, `t 10..20ms len >1000`, `arp tftp`.

`softes664-scope info FILE --find QUERY` lists the matches without a window, one line each, or as
JSON with `--json` (`info-json.md`).

## The analyzer's result

The analyzer ([analyzer.md](analyzer.md)) judges a capture against its table. The viewer starts it when you open
a recording that has a table, and shows the faults at the frames: first for network A, then for B, then for the
comparison of both. Each result is on the screen as soon as it is ready, and you can work with the capture
meanwhile.

To see it without a board, open [the sample](../README.md#try-the-sample), a made recording in which one frame
of VL 17 is missing on both networks. A and B then say `FAIL, 3 faults`, and the comparison says `PASS`. The three are
the missing frame, the next frame, whose sequence number does not follow, and the recording as a whole, which does not
fit the schedule.

When all runs are over, the results lie beside the recordings, as `NAME-A.result.txt`, `NAME-B.result.txt` and
`NAME-AB.result.txt`. The next time you open the capture they are there, and only what is
lacking is made. To have a newer analyzer judge the capture, delete these files and open the recording again.

The analyzer judges tables of format version 6. A recording with a table of version 5 opens with its frames and
with the results that lie beside it. Keep those results: a new run can only say `file cannot be used`.

While the analyzer runs, the row above the timeline has the button **Cancel** at its right end. It ends the
analysis, and the capture is as if there had been none: nothing of it stays on the screen or in the folder. Results
that lay there before stay. Another file opened, or the end of the viewer, cancels the analysis too. Open the
recording again to have it judged after all.

A result belongs to the bytes of the files it was made from. When the recording or the table is another one now,
the result counts as not there: the viewer makes a new one and replaces the file. It does the same with a
result of another run under this name, and with a file that was cut off or damaged. A file under one of these
names that is no result of the analyzer stays as it is. The new result is then on the screen only, and so it is
when the folder cannot be written: the text under the pointer says `not saved` and why.

The viewer takes the `scope-analyze` that lies in its own folder, as in the release archive, else the first one on
your `PATH`; `SCOPE_ANALYZER` with the path of a program goes before both. Without one the row says
`Analyzer not installed`, and the text under the pointer where to put it. Then open the
recording again. A run needs memory of its own, several times the size of the files
([analyzer.md](analyzer.md#memory)).

The analyzer judges recordings of the capture agent only. A pcap, a `.scope.pcapng` and a file of another program
show their frames alone, also when they hold a table.

You can also run it yourself, for example in a script:

```
scope-analyze --table NAME.table.bin --capture NAME-A.pcapng --net A --result NAME-A.result.txt
scope-analyze --table NAME.table.bin --capture NAME-B.pcapng --net B --result NAME-B.result.txt
scope-analyze --table NAME.table.bin --capture-a NAME-A.pcapng --capture-b NAME-B.pcapng --result NAME-AB.result.txt
```

The first two judge a network each, the third compares both. Run like this, the analyzer writes no file over
another one: remove an old result first.

The analyzer is an aid for development. It is not a qualified tool, and its verdict is no evidence for a
certification.

### The verdicts

The row above the timeline says what the analyzer found in each network and in the comparison ("A and B
compared"). With results that are there already, the timeline stands at the earliest frame or entry with a fault; a
result that comes later does not move it.

| It says | It means |
|---|---|
| `Network A: PASS` | every check was made, and no fault was found |
| `Network A: FAIL, 15 faults` | 15 faults were found |
| `Network A: no verdict` | no fault was found, but a check could not be made. This is no PASS |
| `Network A: file cannot be used` | the recording or the table has a defect, so nothing was judged |
| `Network A: running 0:12` | this run goes on, for 12 seconds so far |
| `Network A: waits` | this run comes after another one |
| `Network A: analyzer gave no result` | the run ended without a result that can be used; the cause is under the pointer |
| `Network A: no result` | the file with this name cannot be used, for example because it was cut off |

Rest the pointer on one for the file and the version of the analyzer, or for the cause.

When no run gave a result, the right end of the row says why, with the cause under the pointer:
`Analyzer not installed`, `Analyzer gave no result`, or, when the table is the trouble, `Table cannot be read`,
`No table in this file` or `Table not saved`.

`details not shown` means that a newer analyzer wrote the file in a form this viewer does not know.

### The list of faults

The list at the right opens by itself when there is something to tell, unless you closed it; the button
"Faults" in the row above shows and hides it. It has a line for each kind of fault: how often it was found,
what is wrong, and its code. A click on the line opens it and shows where: the network, the VL and the
sequence number, and the value found.

A click on such a place goes there: to the frame, whose details open; to the time of an entry without a frame,
whose triangle gets an outline; or to the row of the VL. A fault may also hold for the
whole run, or for an entry whose time is not known; there is no place to go to then.

▲ and ▼ step through the faults one by one, in the order in which they stand in the list, and open what hides the
next one. The keys `↑` and `↓`, or `⇧N` and `N`, do the same. `3 of 17` beside them counts them. The list has
three orders:

- **By count**: the most frequent fault first.
- **By class**: under headings by what the fault belongs to, such as IPv4 or the timing.
- **By time**: every fault on a line of its own, in the order of time.

A click on `Network A: FAIL, 15 faults` narrows the list to that run, another click widens it again.

Checks that were not made stand below the faults, closed. When there is no fault but also no verdict, the list and
its button say why: "Why no verdict".

A code that this viewer does not know stands in the list as the file has it, without a description.
