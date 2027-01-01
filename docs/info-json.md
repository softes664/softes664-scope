<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# `info --json` output

`softes664-scope info --json PATH` prints the summary of `info` as one JSON object, for scripts
and checks: what the files of a capture hold, and the verdicts of the analyzer's results that lie beside
its recordings. It says the same as the text summary. `info` judges nothing itself and does not start the
analyzer. Its exit status is 0 when the file was read, also with the verdict `FAIL`. With `--find QUERY`,
`info --json` prints the matches of a search query instead ("`info --find --json`" below).

## Conventions

- Times are integer nanoseconds (`_ns` fields).
- `null` means unknown or not applicable.
- Negative values are plain JSON numbers (`-160`); the U+2212 minus is only for text: the text
  summary and the lines of `info --find` without `--json`.
- Networks are `"A"` and `"B"`. VL numbers are plain decimal integers.

## Versioning

`schema` is the version of this layout, today `2`. Adding a field does not change it; renaming or
removing a field, or changing a field's meaning or unit, raises it. A reader should ignore fields
it does not know.

Schema 1 had judgements that `info` made itself. In schema 2 these are gone:

- `allowed_jitter_ns`, `copy_skew` and `warnings` of the summary: the verdicts of the analyzer are in
  `results`, and what a file lacks or lost is in `facts`;
- `fit` of a channel;
- `slots` of a VL row;
- `slot` and `warnings` of a match of `--find`, and the matches of the kind `"slot"`: a match is always a
  frame.

`facts`, `results`, `clocks`, and `other`, `unparsed` and `host_frames` of a channel are new. `net` of a channel and of
a match can be `null` now. `t_ns` of a match counts from the first frame of the capture; it could count
from the first slot before.

## Fields

| Field | Type | Meaning |
|---|---|---|
| `schema` | integer | Version of this layout (`2`). |
| `file` | string | The path as given on the command line. For a recording the rest is about the whole capture that it belongs to (`file-format.md`, "The files of a capture"), and the same for either recording. |
| `board` | string or `null` | Name of the End System that was captured, from the agent's note or the file's metadata (`end system:` in the text); `null` when not recorded (a trio and a capture of another program have none). |
| `speed_mbps` | integer or `null` | Link speed, Mb/s: what the agent's note, the console log or the metadata says, else the table's. |
| `timer_ticks_per_ms` | integer or `null` | Board timer rate, ticks per ms (console log `tpm`). |
| `periods` | integer or `null` | Expected number of table periods of the run, as the console log or the user's file gives it. |
| `lb_ns` | object | The board's own start tolerance Lb per network, from the console log: `{"A": ns or null, "B": ns or null}`. |
| `lb_source` | string or `null` | Where Lb comes from: `"console"` (a console log was read), `"manual"` (typed in by hand; nothing writes it now, the sample `tests/data/sabre_tx100.scope.pcapng` has it), `null` when not recorded, as in every capture made with the agent. It names the source even when `lb_ns` holds no value: none was typed in, as in that sample, the console log has none, or the value is more than a table period (128 ms) and unknown; the text summary then says `unknown`. |
| `late_max_ns` | object | The board's own worst lateness per network, same form as `lb_ns`. |
| `drops` | array or `null` | What the capture counted, one object per capture interface, below, also for one that the agent's note names and whose recording is missing. The whole field is `null` for a `.pcap` (of a trio or of another program) and for every file made by `pack`: they have no capture statistics. A pcapng of another program, read directly, has the array with every count `null`. |
| `clocks` | object or `null` | How well the times of A and B lie on one clock: `{"error_ns": ns or null}`, the largest error of the offsets between the clocks of the capture ports, either way. `error_ns` is `null` when the error is too large for a number (`error unknown` in the text). The whole field is `null` when no offset is known, when an offset cannot be right (it would move stamps to impossible times), and when only one network has frames that the capture host did not send. |
| `channels` | array | One object per channel (network), below. |
| `facts` | array | What the files lack or lost, one object per fact, below; empty when there is nothing to say. |
| `results` | array | The verdicts of the analyzer, one object per result file that belongs to the open files, below; empty without one. |

An entry of `drops`:

| Field | Type | Meaning |
|---|---|---|
| `iface` | string | Capture interface name. |
| `net` | string or `null` | `"A"`, `"B"`, or `null` when the interface has no network. |
| `frames` | integer or `null` | Frames that the capture recorded on the interface. |
| `drops` | integer or `null` | Frames that it dropped; the damaged ones that the card found are among them (`file-format.md`, "The files of a capture"). |
| `link_losses` | integer or `null` | How often the link was lost. |
| `damaged` | integer or `null` | Frames that the card found damaged around those losses; one can count more than once. |

`drops`, `link_losses` and `damaged` are `null` for a recording that is not whole or has `.failed` after its
name. Only a recording has `link_losses` and `damaged`: in every other file they are `null`. An interface
whose recording is missing has `null` in `frames` too, and no entry in `channels`.

A channel:

| Field | Type | Meaning |
|---|---|---|
| `net` | string or `null` | `"A"` or `"B"`; `null` when neither the files nor a frame name the network (`unknown` in the text). |
| `iface` | string | Capture interface name. |
| `frames` | integer | Frames on the channel, of every kind. |
| `vls` | array | One object per VL row of the channel, below. |
| `other` | array | The frames of other traffic, one object per protocol: `proto`, its name as in a match of `--find`, and `frames`, their number. Empty when there are none. |
| `unparsed` | integer | Frames that could not be parsed; they are not in `other`. |
| `host_frames` | integer | Frames that the capture host sent; each counts by its kind too. |

A VL row:

| Field | Type | Meaning |
|---|---|---|
| `vl` | integer | VL number. |
| `frames` | integer | Frames of the VL on this channel. |
| `bag_ns` | integer or `null` | BAG of the VL, ns; `null` for a VL not in the table. |
| `lmax` | integer or `null` | Lmax of the VL as the table holds it, bytes; `null` for a VL not in the table. |

A fact:

| Field | Type | Meaning |
|---|---|---|
| `key` | string | What it is about, below. |
| `net` | string or `null` | `"A"` or `"B"`; `null` for one about the whole capture or about an interface without a network. |
| `text` | string | The words of the text summary (`fact: ...`, there with the network in front) and of the viewer; with `table_unusable` the file of the table too. |

| Key | Fact |
|---|---|
| `drops` | The capture dropped frames on this interface; how many is in `drops` too. |
| `link_lost` | The link was lost, once or more often. |
| `file_truncated` | The file ends inside a record or block, or a recording has a damaged block: what comes before is read. |
| `table_unusable` | The table cannot be read: the VL rows have no `bag_ns` and no `lmax`. |
| `no_frames` | No frame on any channel. |
| `stamps_dropped` | Frames with an impossible time stamp were left out. |
| `clocks_apart` | Both networks have frames that the capture host did not send, and the capture holds no offset between the clocks of the capture ports, or one that cannot be right: their times are not on one clock. |

That the lost frames were not counted is no fact here: the count in `drops` is `null`.

A result. The files are `NAME-A.result.txt`, `NAME-B.result.txt` and `NAME-AB.result.txt` beside the
recordings of the capture `NAME`. One is taken only when it was made from the very files that are open, by
their SHA-256, as in the viewer. One of other files, of another run, or one that was cut off or damaged is
left out. The results come in the order A, B, AB.

| Field | Type | Meaning |
|---|---|---|
| `net` | string | What was judged: `"A"` or `"B"`, the recording of this network, or `"AB"`, the comparison of both. |
| `verdict` | string | `"PASS"`, `"FAIL"` or `"ERROR"` (no verdict), as the file says it ([analyzer.md](analyzer.md)). |
| `error` | string or `null` | The cause of an `ERROR`. |
| `faults` | integer or `null` | How many faults the file lists. |
| `checks_not_made` | integer or `null` | How many checks it lists as not made. |
| `file` | string | The name of the file. |

`faults` and `checks_not_made` are `null` when a newer analyzer wrote the file in a form that is not known.

## Example

`softes664-scope info --json tests/data/sabre_tx100.scope.pcapng`:

```json
{
  "schema": 2,
  "file": "tests/data/sabre_tx100.scope.pcapng",
  "board": "sabre",
  "speed_mbps": 100,
  "timer_ticks_per_ms": null,
  "periods": null,
  "lb_ns": {
    "A": null,
    "B": null
  },
  "lb_source": "manual",
  "late_max_ns": {
    "A": null,
    "B": null
  },
  "drops": [
    {
      "iface": "sabre",
      "net": "A",
      "frames": 2319,
      "drops": 0,
      "link_losses": null,
      "damaged": null
    }
  ],
  "clocks": null,
  "channels": [
    {
      "net": "A",
      "iface": "sabre",
      "frames": 2319,
      "vls": [
        {
          "vl": 17,
          "frames": 640,
          "bag_ns": 8000000,
          "lmax": 128
        },
        {
          "vl": 18,
          "frames": 320,
          "bag_ns": 16000000,
          "lmax": 256
        },
        {
          "vl": 19,
          "frames": 1280,
          "bag_ns": 4000000,
          "lmax": 1518
        }
      ],
      "other": [
        {
          "proto": "ARP",
          "frames": 6
        },
        {
          "proto": "TFTP",
          "frames": 73
        }
      ],
      "unparsed": 0,
      "host_frames": 0
    }
  ],
  "facts": [],
  "results": []
}
```

With the results of a capture in which one frame is missing on B, `results` is:

```json
  "results": [
    {
      "net": "A",
      "verdict": "PASS",
      "error": null,
      "faults": 0,
      "checks_not_made": 0,
      "file": "NAME-A.result.txt"
    },
    {
      "net": "B",
      "verdict": "FAIL",
      "error": null,
      "faults": 3,
      "checks_not_made": 0,
      "file": "NAME-B.result.txt"
    },
    {
      "net": "AB",
      "verdict": "FAIL",
      "error": null,
      "faults": 1,
      "checks_not_made": 0,
      "file": "NAME-AB.result.txt"
    }
  ]
```

## `info --find --json`

`softes664-scope info --find QUERY --json PATH` prints the matches of a search query (the query of
the viewer's search bar, `guide.md`, "Search") as one JSON object instead of the summary. The
conventions and the versioning above hold; `schema` is the same version as that of `info --json`,
today `2`, and changes with either layout.

| Field | Type | Meaning |
|---|---|---|
| `schema` | integer | Version of this layout (`2`). |
| `file` | string | The path as given on the command line. |
| `query` | string | The query in its normal form: keywords in lower case, one space between terms, the terms in a fixed order, times in ms (`vl 18 sn 5` for `VL 18  sn 5`). |
| `count` | integer | Number of matches; `0` when nothing matches. |
| `matches` | array | One object per match, in time order, below. |

A match is a frame:

| Field | Type | Meaning |
|---|---|---|
| `t_ns` | integer | Start of the frame (its preamble), ns from the first frame of the capture, as in the viewer. |
| `net` | string or `null` | `"A"` or `"B"`: the network of the match's channel; `null` when it is unknown. |
| `channel` | integer | Index of the channel in the summary's `channels`. |
| `kind` | string | `"vl"` (a VL frame), `"other"` (other traffic) or `"unparsed"` (a frame that could not be parsed). |
| `frame` | integer | Index of the frame in its channel, from 0, in time order. |
| `vl` | integer or `null` | The VL of a VL frame; `null` otherwise. |
| `sn` | integer or `null` | Sequence number of a VL frame; `null` otherwise. |
| `len` | integer | Captured length of the frame in bytes (without FCS). |
| `proto` | string or `null` | Protocol of other traffic (`"ARP"`, `"ICMP"`, `"TCP"`, `"UDP"`, `"TFTP"`, `"IPv4 proto N"`, `"Ethertype 0x…"`); `null` otherwise. |

A query that does not parse, or names a VL or network the run does not have, ends with exit code
2, the reason on stderr and nothing on stdout; a file that cannot be opened ends with exit code 1.
No match is not an error: `count` is `0` and the exit code 0. Without `--json`, `info --find`
prints one line per match: the time in ms (6 decimals), the network and what matched.

`softes664-scope info --find "vl 18 sn 5" --json tests/data/sabre_tx100.scope.pcapng`:

```json
{
  "schema": 2,
  "file": "tests/data/sabre_tx100.scope.pcapng",
  "query": "vl 18 sn 5",
  "count": 2,
  "matches": [
    {
      "t_ns": 4254095520,
      "net": "A",
      "channel": 0,
      "kind": "vl",
      "frame": 49,
      "vl": 18,
      "sn": 5,
      "len": 143,
      "proto": null
    },
    {
      "t_ns": 8334090640,
      "net": "A",
      "channel": 0,
      "kind": "vl",
      "frame": 1834,
      "vl": 18,
      "sn": 5,
      "len": 143,
      "proto": null
    }
  ]
}
```
