<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# `info --json` output

`softes664-scope info --json PATH` prints the run summary of `info` as one JSON object, for scripts
and checks. It holds the same numbers as the text summary; the text's per-warning lines (the first
time, the protocol list of other traffic) are not in it. With `--find QUERY`, `info --json` prints
the matches of a search query instead ("`info --find --json`" below).

## Conventions

- Times are integer nanoseconds (`_ns` fields). `fit.offset_ns` is an absolute capture-clock
  stamp, ns since 1970 (about 1.8e18), beyond 2^53: read it with 64-bit integers, as Python and
  serde_json do. JavaScript's `JSON.parse` rounds it, and so does jq once it computes with it.
- `null` means unknown or not applicable.
- Negative values are plain JSON numbers (`-160`); the U+2212 minus is only for text: the text
  summary and the lines of `info --find` without `--json`.
- Networks are `"A"` and `"B"`. VL numbers are plain decimal integers.

## Versioning

`schema` is the version of this layout, today `1`. Adding a field does not change it; renaming or
removing a field, or changing a field's meaning or unit, raises it. A reader should ignore fields
it does not know.

## Fields

| Field | Type | Meaning |
|---|---|---|
| `schema` | integer | Version of this layout (`1`). |
| `file` | string | The path as given on the command line. |
| `board` | string or `null` | Name of the End System that was captured, from the file's metadata (`end system:` in the text); `null` when not recorded (a trio and a capture of another program have none). |
| `speed_mbps` | integer or `null` | Link speed, Mb/s: the table's, else the run's (console log or metadata). |
| `timer_ticks_per_ms` | integer or `null` | Board timer rate, ticks per ms (console log `tpm`). |
| `periods` | integer or `null` | Expected number of table periods of the run. Not used when the End System restarted in the capture (`guide.md`, "A restart of the End System"). |
| `allowed_jitter_ns` | object | The allowed jitter per network, computed from the table (`guide.md`, "Slots, lateness and misses"): `{"A": ns or null, "B": ns or null}`; both values are `null` without a table and when the table gives no speed. Frames are judged `late` by it. |
| `lb_ns` | object | The board's own start tolerance Lb per network, same form. Nothing is judged by it. |
| `lb_source` | string or `null` | Where Lb comes from: `"console"` (a console log was read), `"manual"` (typed in by hand; nothing writes it now, the sample `tests/data/sabre_tx100.scope.pcapng` has it), `null` when not recorded, as in every file the capture agent writes. It names the source even when `lb_ns` holds no value: none was typed in, as in that sample, the console log has none, or the value is out of range (warning `limits_implausible`). |
| `late_max_ns` | object | The board's own worst lateness per network, same form as `lb_ns`. |
| `drops` | array or `null` | Per capture interface: `{"iface", "net", "drops"}`; `net` is `"A"`, `"B"` or `null` when the interface has no network, `drops` the frames the capture dropped or `null` when unknown. The whole field is `null` for a `.pcap` (of a trio or of another program) and for every file made by `pack`: they have no capture statistics. A pcapng of another program, read directly, has the array with every count `null`. |
| `copy_skew` | object or `null` | The time between the two copies of a frame, one on each network, below. `null` when there are no copies to compare: no table, no VL on both networks, or only one network captured. |
| `channels` | array | One object per channel (network), below. |
| `warnings` | object | `{"total": count, "by_kind": {key: count}}`, below. |

`copy_skew`:

| Field | Type | Meaning |
|---|---|---|
| `measured` | boolean | Whether the times on A and B can be compared: `true` when the file holds the offset between the clocks of the capture ports (`file-format.md`) and the error of each port's offset is at most 10 us. When `false`, the other fields are `null`. |
| `error_ns` | integer or `null` | Error of every measured value that comes from the port clocks, either way, ns: the errors of the offsets of the two ports added. Each holds the error of reading the clock and half of the change of the offset during the capture (`file-format.md`); that of the capture's first port is 0. The delays of the PHYs and of the ports, which can differ between the two networks and with the link speed, are not in it. |
| `pairs` | integer or `null` | Frames with both copies, at most 100 ms apart. When a network has several channels, the one with the most frames that should have a copy is compared (the first of equal ones). |
| `over_limit` | integer or `null` | Pairs more than 0.5 ms apart, the limit of ARINC 664 P7-1, 3.2.6.1; each has a `copy_skew` warning. The measured value alone decides, without `error_ns`. |
| `max_ns` | integer or `null` | B − A of the pair farthest apart, ns: negative when the copy on B came first. `null` also without a pair. |

A channel:

| Field | Type | Meaning |
|---|---|---|
| `net` | string | `"A"` or `"B"`. |
| `iface` | string | Capture interface name. |
| `frames` | integer | Frames on the channel, of every kind. |
| `fit` | object or `null` | The clock fit, `null` when the channel has none (fewer than 2 matched frames, no table). When the End System restarted, `entry`, `offset_ns` and `drift_ppm` are those of the frames before the first restart, or of the first frames between two restarts that have a fit. |
| `fit.entry` | integer | Table entry of the channel's first matched frame. |
| `fit.offset_ns` | integer | Capture-clock stamp of the shown slot time of table time 0, ns, by the first reference of the channel (`guide.md`, "What lateness is counted from"); after the channel moved, the slots are later or earlier than it tells. It is on the channel's own port clock: the values of two channels cannot be compared, also when `copy_skew.measured` is `true`. |
| `fit.drift_ppm` | number or `null` | Clock drift of the capture against the schedule, ppm; `null` if the fit gave no finite value. |
| `fit.spread_ns` | integer | Largest minus smallest residual of the frames that count from one reference of the channel, ns; of several references the largest value, over all restarts. Late frames, and early ones before the reference, are left out, so it is never above the allowed jitter (500 us when that is not known). |
| `vls` | array | One object per VL row of the channel, below. |

A VL row:

| Field | Type | Meaning |
|---|---|---|
| `vl` | integer | VL number. |
| `frames` | integer | Frames of the VL on this channel. |
| `slots` | integer or `null` | Schedule slots shown for the VL (slots outside the captured traffic are not counted, nor those left out at its ends, `guide.md`, "The ends of a capture"); `null` for a VL not in the table. |
| `bag_ns` | integer or `null` | BAG of the VL, ns; `null` for a VL not in the table. |
| `lmax` | integer or `null` | Lmax of the VL as the table holds it, bytes; `null` for a VL not in the table. |

`warnings.total` counts every warning; `warnings.by_kind` lists only the kinds present, with their
counts, keyed as follows. A count is of warnings, not of frames: the third column says what one
warning stands for, so a kind raised once per channel counts 1 however many frames it covers.
The table checks (`frame_long`, `ip_destination`, `udp_ports`) run only with a table that can be
read, on the frames of the VLs it sends; the other frame checks run with and without a table.
`drops_unknown` and `copy_skew_unchecked` say that a check was not done, not that something is
wrong.

| Key | Warning | One warning per |
|---|---|---|
| `network_from_interface` | A source MAC named no network; the interface's network was used. | run (the first such frame) |
| `networks_mixed` | A port received frames of both networks; its channel is the network most of them name. | channel (its first frame of the other network; the count is in the text) |
| `port_network_differs` | The capture set a port as one network and its frames name the other (cables or ports swapped); the channel is the frames' network. | channel |
| `incomplete_message` | A message cut short, open at the end or without its first fragment; not when the beginning or the end of the channel's recording cut it (`guide.md`, "The ends of a capture"). | message |
| `speed_unknown` | No link speed. | run |
| `console_unusable` | Console log without a `run` line or with timer rate 0. | run |
| `no_fit` | Fewer than 2 matched frames on a channel: no clock fit. | channel |
| `phase_ambiguous` | A channel, or its frames before or after a restart of the End System, could not be phased with the other network: they are not compared with it. | channel |
| `copy_missing` | A slot filled on the other network and empty on this one; not before the first or after the last frame of this one, unless the period count is known or it has no VL frame (`guide.md`, "The ends of a capture"). | slot |
| `copy_skew` | The copies of a frame on A and B more than 0.5 ms apart; on the later copy. | pair of copies |
| `copy_sn_differs` | Copies of a frame on A and B paired by VL, IPv4 identification and fragment offset alone, whose SNs differ (`guide.md`, "Sequence numbers"); it names both copies, on the one without an SN warning of its own, else on the later copy (A when at the same time). | stretch of a VL's pairs whose SNs differ (its first pair) |
| `sn_rejected` | A frame whose SN is neither 0 nor one or two after that of the previous frame of its network and VL on its channel: a receiving End System's integrity checking discards it (ARINC 664 P7-1, 3.2.6.2.1). | frame |
| `sn_restart` | A frame with SN 0 that is not the first of its VL on its channel: the sender restarted, or wrapped from 255 to 0 instead of 1 (P7-1, 3.2.6.1 and 3.2.6.2.1). | frame |
| `frame_short` | A VL frame under 64 bytes with its FCS (P7-1, 4.1.1.2 and 4.2.1; `guide.md`, "Frame checks"). | frame |
| `frame_long` | Table check: a VL frame longer with its FCS than the Lmax of its VL in the table (P7-1, 3.3.3.1, 4.1.1.2 and 4.2.1). | frame |
| `source_mac` | A constant field of the source MAC is wrong: its first three bytes are not `02:00:00`, or one of the five low bits of its last byte is set (P7-1, 3.2.5.2). | frame |
| `ip_checksum` | The IPv4 header checksum is wrong (RFC 791, 3.1; P7-1, Attachment 2, Table 2-3). | frame |
| `ip_length` | The IPv4 total length is under 21, or not the bytes from the IPv4 header up to the SN; a smaller one is accepted only in a frame of 64 bytes, which may be padded (P7-1, 3.3.3.2.1). | frame |
| `ip_destination` | Table check: the IPv4 destination is that of no transmit port of the VL in the table, held against the ports whose UDP ports the frame has, or all of the VL's when it has those of none (P7-1, 3.4.1.4.2 and 3.4.1.5.1). | frame |
| `udp_ports` | Table check: the UDP source and destination ports, as a pair, are those of no transmit port of the VL in the table; of a SAP port only the source port is compared (P7-1, 3.4.1.5.1 and 3.4.1.5.2). | frame |
| `missing` | A slot without a frame; not while the End System restarted (`guide.md`, "A restart of the End System"), and not when the capture ended before the allowed jitter after it was over, unless the period count is known (`guide.md`, "The ends of a capture"). | slot |
| `unmatched` | A frame without a slot. | frame |
| `late` | A frame started later after its slot than the allowed jitter (`allowed_jitter_ns`). The slots count from the reference of the channel, which moves only when the whole channel has moved (`guide.md`, "What lateness is counted from"). | frame |
| `unparsed` | A frame that could not be parsed. | frame |
| `other` | A frame that is not VL traffic (ARP, TFTP, ...). | frame |
| `host_frame` | Frames sent by the capturing host on a channel. | channel (its first such frame; the frame count is not given) |
| `no_table` | No table: frames only, no slots. | run |
| `table_unusable` | The table cannot be read: frames only, no slots. | run |
| `no_console` | A trio or a capture of another program, read directly or packed, without a console log: the board's Lb and `late_max` unknown. | run |
| `periods_dropped` | The expected period count is more than the run can be given slots for. | run |
| `file_truncated` | The file ends inside a record or block. | file |
| `drops` | The capture dropped frames on a network. | capture interface with drops (the count of dropped frames is in `drops`) |
| `drops_unknown` | The file does not say how many frames the capture dropped: no check for lost frames was done. Always so for a `.pcap`, for a pcapng of another program, for every file made by `pack`, and for a capture that was never closed. | file without any count; when other ports have one, capture interface without (its network is in the text) |
| `stamps_dropped` | Frames with implausible stamps were left out. | run (however many frames) |
| `clock_offset_unusable` | The offset of a port clock has an error above 10 us: `copy_skew` is not measured. | run |
| `copy_skew_unchecked` | The time between the copies on A and B was not checked: both networks have received frames and the table sends a VL on both, but the file holds no offset between the port clocks. Not beside `clock_offset_unusable`. | run |
| `limits_implausible` | An Lb or `late_max` out of range, taken as unknown. | run |
| `no_frames` | No frame on any channel. | run |

## Example

`softes664-scope info --json tests/data/sabre_tx100.scope.pcapng`:

```json
{
  "schema": 1,
  "file": "tests/data/sabre_tx100.scope.pcapng",
  "board": "sabre",
  "speed_mbps": 100,
  "timer_ticks_per_ms": null,
  "periods": null,
  "allowed_jitter_ns": {
    "A": 196960,
    "B": 40000
  },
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
      "drops": 0
    }
  ],
  "copy_skew": null,
  "channels": [
    {
      "net": "A",
      "iface": "sabre",
      "frames": 2319,
      "fit": {
        "entry": 12,
        "offset_ns": 1796972394320014822,
        "drift_ppm": -1.1561394579473472,
        "spread_ns": 1633
      },
      "vls": [
        {
          "vl": 17,
          "frames": 640,
          "slots": 640,
          "bag_ns": 8000000,
          "lmax": 128
        },
        {
          "vl": 18,
          "frames": 320,
          "slots": 320,
          "bag_ns": 16000000,
          "lmax": 256
        },
        {
          "vl": 19,
          "frames": 1280,
          "slots": 1280,
          "bag_ns": 4000000,
          "lmax": 1518
        }
      ]
    }
  ],
  "warnings": {
    "total": 79,
    "by_kind": {
      "other": 79
    }
  }
}
```

## `info --find --json`

`softes664-scope info --find QUERY --json PATH` prints the matches of a search query (the query of
the viewer's search bar, `guide.md`, "Search") as one JSON object instead of the summary. The
conventions and the versioning above hold; `schema` is the same version as that of `info --json`,
today `1`, and changes with either layout.

| Field | Type | Meaning |
|---|---|---|
| `schema` | integer | Version of this layout (`1`). |
| `file` | string | The path as given on the command line. |
| `query` | string | The query in its normal form: keywords in lower case, one space between terms, the terms in a fixed order, times in ms (`vl 18 sn 5` for `VL 18  sn 5`). |
| `count` | integer | Number of matches; `0` when nothing matches. |
| `matches` | array | One object per match, in time order, below. |

A match is a frame or an empty slot (a slot found by `warn`, `warn missing` or
`warn copy_missing`):

| Field | Type | Meaning |
|---|---|---|
| `t_ns` | integer | Start of the frame (its preamble), or the time of the slot, ns on the viewer's time axis. |
| `net` | string | `"A"` or `"B"`: the network of the match's channel. |
| `channel` | integer | Index of the channel in the summary's `channels`. |
| `kind` | string | `"vl"` (a VL frame), `"other"` (other traffic), `"unparsed"` (a frame that could not be parsed) or `"slot"` (an empty slot). |
| `frame` | integer or `null` | Index of the frame in its channel, from 0, in time order; `null` for a slot. |
| `slot` | array or `null` | `[row, slot]`: the index of the VL row in the channel's `vls` and the index of the slot in that row. For a frame, the slot it was matched to, `null` when none; for a slot match, that slot. |
| `vl` | integer or `null` | The VL of a VL frame, or of the row of a slot; `null` otherwise. |
| `sn` | integer or `null` | Sequence number of a VL frame; `null` otherwise. |
| `len` | integer or `null` | Captured length of a frame in bytes (without FCS); `null` for a slot. |
| `proto` | string or `null` | Protocol of other traffic (`"ARP"`, `"ICMP"`, `"TCP"`, `"UDP"`, `"TFTP"`, `"IPv4 proto N"`, `"Ethertype 0x…"`); `null` otherwise. |
| `warnings` | array | Keys of the frame or slot warnings on the match (the keys of `warnings.by_kind` above), each once, in the order of that table; empty when none. |

A query that does not parse, or names a VL or network the run does not have, ends with exit code
2, the reason on stderr and nothing on stdout; a file that cannot be opened ends with exit code 1.
No match is not an error: `count` is `0` and the exit code 0. Without `--json`, `info --find`
prints one line per match: the time in ms (6 decimals), the network, what matched and its
warnings.

`softes664-scope info --find "vl 18 sn 5" --json tests/data/sabre_tx100.scope.pcapng`:

```json
{
  "schema": 1,
  "file": "tests/data/sabre_tx100.scope.pcapng",
  "query": "vl 18 sn 5",
  "count": 2,
  "matches": [
    {
      "t_ns": 91000367,
      "net": "A",
      "channel": 0,
      "kind": "vl",
      "frame": 49,
      "slot": [
        1,
        5
      ],
      "vl": 18,
      "sn": 5,
      "len": 143,
      "proto": null,
      "warnings": []
    },
    {
      "t_ns": 4170995487,
      "net": "A",
      "channel": 0,
      "kind": "vl",
      "frame": 1834,
      "slot": [
        1,
        260
      ],
      "vl": 18,
      "sn": 5,
      "len": 143,
      "proto": null,
      "warnings": []
    }
  ]
}
```
