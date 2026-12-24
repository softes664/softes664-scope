<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# Capture agent protocol

Protocol version 3. The capture agent is a service on the capture host: `softes664-scope agent`
listens on a unix socket and captures on the host's ports. Its clients, `softes664-scope capture`
and the viewer's capture dialog, connect to that socket, on the same machine or through ssh. The
types are in `crates/softes664-scope/src/remote/proto.rs`; this document follows them. How to install
the service is in [agent-service.md](agent-service.md).

The protocol is requests and answers only:

- The agent sends nothing unasked. A client that wants to follow a capture asks `status`.
- A capture started in a reservation belongs to it: only a `stop` with the reservation's id stops it, and
  it ends with the reservation. `softes664-scope capture` and the viewer's dialog start theirs so. A
  capture started without one belongs to the agent, not to the connection: it goes on when its client
  disconnects, and any client may stop it as long as nobody has reserved its End System.
- One capture per End System: captures of several End Systems run at once, each with its own
  file. A second `start` of an End System that is being captured is refused, from any client.
- A client may reserve End Systems ("Reservations"): until it lets go, or its connection ends, no
  other client starts or stops a capture of them. A reservation may be asked for that outlives its
  connection for up to 60 s, so that its client can come back.

## Addresses

| Address | Reaches |
|---|---|
| `unix:///path/agent.sock` | the socket at that absolute path on this machine |
| `ssh://[user@]host[:port]` | the default socket, `/run/softes664-scope/agent.sock`, on `host` |
| `ssh://[user@]host[:port]/path/agent.sock` | the socket at that absolute path on `host` |

An IPv6 host stands in brackets (`ssh://user@[fd00::1]:22`). `host` may be an alias of the user's
`~/.ssh/config`. Refused, each with its reason:

- another scheme;
- a host or a user that starts with `-` (ssh would take it for an option), an empty one, or one with
  a space;
- an IPv6 host without brackets, and a port that is not 1 to 65535;
- a socket path that is not absolute, that ends in `/` or that holds a control character;
- a socket path with a `:` (ssh splits its `-L` argument there);
- for `ssh://`, a socket path with a `%`, a `$` or a `\` (ssh changes them in its `-L` argument);
- a socket path too long for the system: it must be shorter than 104 bytes on macOS and 108 bytes
  on Linux, as its last byte in the socket address is a NUL. For `ssh://` the limit is the one of the
  client's machine, which its ssh applies to both ends.

The agent opens no network port: ssh gives the login and the encryption ("The client").

## Framing

- One JSON object per line, UTF-8, ended by `\n`; compact JSON (a value never holds a raw newline).
- Commands (client to agent) carry `"cmd"`; events (agent to client) carry `"ev"`.
- Binary data appears only inside the answers to `fetch` and `table` (see `fetch`).
- Every command gets one answer, its event or an `error`, on the connection that asked; the
  answers of a connection come in the order of its commands.
- Commands refuse fields they do not know. Blank lines are ignored, without an answer.
- A client sends `hello` first and closes the connection when the agent speaks another protocol.

## Limits

- **Line length:** a command line of 64 MiB or more is skipped and answered with an `error` (`cmd`
  `""`). The connection stays open, and other connections are not affected.
- **Connections:** at most 16. The next one gets one `error` (`cmd` `""`, `msg`
  `too many connections`) instead of any answer and is closed.
- **One request in flight per connection:** the agent reads the next command of a connection only
  after the answer to the previous one is written. Commands sent ahead wait in the socket, so a
  client that does not read holds at most one answer in the agent.
- **Write timeout:** a connection that takes no data for 60 s while an answer is written to it is
  closed. There is no limit on an idle connection.
- **One command at a time:** the agent runs the commands of all connections one after another,
  whatever End System they concern. Sending a file is not part of that: a `fetch` or a `table` that
  is read slowly, or not at all, delays no other connection, and neither is `hello`, which the
  connection's own reader answers. A `start` and a `stop` are answered when they are done, and
  commands sent meanwhile, on any connection, are answered after them; the frames of the other
  captures do not wait, each capture has its own threads. `start` takes up to about 5 s per port
  for the hardware stamp check plus 3.5 s for the headers (a refused `start` up to about 10 s more
  for stopping its tcpdumps), about 22 s in all when the disk stalls; `stop` about 10 s, up to
  about 24 s when the disk stalls (8 s for the streams, 2 s for each guard, 2 s for the port
  clocks, 8 s for the file, 2 s for setting it aside).
- **Waiting for an answer:** so a command may wait behind the starts and stops of other End
  Systems. The client waits 300 s for the answer to a command: with 4 End Systems and a stalled
  disk, one `start` and one `stop` of each take about 184 s. It waits 20 s for `hello`, and inside
  a `data` payload 30 s without progress. A client that gives up has lost its session; a holder of
  a reservation learns that the reservation is lost only from a closed connection or from a
  `status` that no longer lists it, never from a late answer.

## A closed connection

A connection that ends, for whatever reason, ends nothing but itself and its reservations:

- a running capture goes on, also when that connection started it, unless it was started in a
  reservation of that connection: the reservation ends, and the capture is stopped as `stop` does.
  A resumable reservation does not end then: it is lost, and its captures go on until it ends
  ("Reservations");
- a command the agent has already read is still carried out: a `start` still starts its capture;
- a `fetch` that is cut releases its file, which can then be deleted.

## Errors

```json
{"ev":"error","cmd":"start","msg":"port p9 unknown (not in the agent's configuration)"}
```

- Any failed command gives one `error` event; the agent and the connection stay up.
- `cmd` is the command the error answers; `""` when the line has no usable `cmd` (not JSON, not
  an object, `cmd` missing or not a string, the line too long) and for a refused connection; the
  unknown name for an unknown command.
- What goes wrong in a running capture (a port that fails, a failed write) answers no command. It
  is kept in `errors` of `status`, and the agent says it on stderr.

## Commands

### `hello`

```json
{"cmd":"hello"}
{"ev":"hello","version":"0.1.0","proto":3}
```

`version` is the agent's crate version. The client refuses another `proto`. The connection's own
reader answers `hello`, so it comes at once also while a `start` or a `stop` runs; a `hello` line
of more than 64 bytes (the client's has 15) waits its turn like any command. It counts as a sign of
life of the connection's reservations ("Reservations").

### `list`

```json
{"cmd":"list"}
{"ev":"ports","ports":[{"name":"cap0","end_system":"es-1","network":"A","link":true}]}
```

- One entry per `[[port]]` of `agent.toml`, in file order. `end_system` and `network` (`"A"` or
  `"B"`) come from there. The port of an End System on a network is its channel of that name.
- `link`: `<sysfs>/class/net/<port>/operstate` is `up`. A port that the host lacks is listed, too,
  without a link.

A client may ask often, to show the links: the answer takes only one look at sysfs per port.

### `tables`

```json
{"cmd":"tables"}
{"ev":"tables","tables":[{"path":"/var/lib/softes664-scope/tables/es-1.bin","size":1752,"mtime":1765448100}]}
```

The table files (starting with `ESCT` and format version 5) directly in a table root, resolved
(symlinks too) to a file under a root, sorted by path; `path` is the resolved path. `mtime` is
seconds since the Unix epoch. The table roots are `<data_dir>/tables` (when it exists) and the
directories matching the globs of `table_roots` in `agent.toml` (`*` and `?` within one path
component).

### `table`

```text
{"cmd":"table","path":"/var/lib/softes664-scope/tables/es-1.bin"}
{"ev":"data","size":1752}
<exactly size raw bytes>
{"ev":"done","sha256":"<64 lowercase hex digits>"}
```

- The bytes of a file under a table root, sent as `fetch` sends a capture file. The agent does not
  decode it: the client does, and takes the speed of the capture from it.
- Refused when `path` does not resolve (symlinks too) to a file under a table root, or the file is
  larger than 32 MiB: with base64 it would not fit into the line of a `start`.

### `start`

```json
{"cmd":"start","ports":["cap0","cap1"],"filter":"ether proto 0x0800","table_b64":"RVNDVAAF...","speed_mbps":100,"note":"first run"}
{"ev":"started","file":"20261211T101500Z-es-1.scope.pcapng"}
```

| Field | Required | Meaning |
|---|---|---|
| `ports` | yes | capture ports of one End System, names in `agent.toml` |
| `filter` | no | BPF filter given to tcpdump as one argument after `--`; absent or empty = none |
| `table_b64` | no | the bytes of the configuration table, standard base64 with padding. They are stored in the file as they are. Absent (or `null`): a capture without a table; the file then has no `table` block |
| `speed_mbps` | yes | the speed of the capture on all its ports, 10 or 100: the one in the table, when there is one |
| `note` | no | free text written to the file |
| `periods` | no | expected periods of the run, at least 1, written to the file (meta tag 12); absent = unknown |
| `reservation` | no | the id of the reservation the client holds ("Reservations") |
| `pcap` | no | `true`: tcpdump's own pcap of each port is kept beside the file ("tcpdump's own pcap"); absent or `false` = none |

Refused with `error` when (the first two are looked at before the cards):

- its End System is reserved and the `start` does not carry that id, or the `reservation` is wrong
  (the table in "Reservations"): `es-1 is reserved by WHO: WHY`, `the reservation ID has ended`,
  `the reservation ID does not hold es-1`;
- its End System is being captured, whoever started that capture:
  `End System es-1 is being captured (FILE); stop it first`;
- `ports` is empty or names a port twice, or a port is unknown;
- the ports are of more than one End System: `the ports belong to two End Systems: es-1 and es-2`;
- `speed_mbps` is not 10 or 100, or a port's card does not support it in full duplex;
- a port's card could not be read when the agent started (see "Speed of the ports");
- a port is not present, or is without hardware stamps: `tcpdump -J -i <port>` does not list
  `adapter_unsynced` (any error, an empty listing, "Time stamp type cannot be set" and no answer
  within 5 s count so);
- `periods` is 0;
- a table is given and does not parse as a table of format version 5, or `table_b64` is not
  base64;
- the line does not have this shape (e.g. no `speed_mbps`, or an unknown key): ``bad `start`: ...``;
- a port's card cannot be set or switched on, for want of the right to it (`CAP_NET_ADMIN`) or for
  another reason;
- `captures/` cannot be created or the files cannot be written there.

The last item, and a tcpdump that does not start (below), come after the cards were set. When a
card then cannot be put back, the refusal names it too: `...; port cap0: its former setting is not
back: ...`.

A port without link does not refuse the start: a capture is normally started before the board is
powered.

After these checks the agent sets the cards and switches on those that are off ("Speed of the
ports"), then starts the ports at once. It does not wait for a link: `started` says that the ports
capture, not that they have one. Setting a card drops its link for a moment, so the first frames in
the file are those after the link is back.

Start: each port runs `tcpdump -i <port> -j adapter_unsynced --time-stamp-precision=nano -B 16384
-U -w -`, with a filter also `-- <filter>`, under the agent's guard. A port has started when its 24-byte pcap global header
has been read with the ns magic and link type 1 (the bits above 16 masked off) and its
stderr up to then holds no time stamp warning: a line containing `warning` and `time stamp`,
`timestamp` or `tstamp` (case-insensitive; libpcap falls back to host stamps with only a
warning). Other warnings (e.g. no IPv4 address on the port) do not refuse the start. As the header
(stdout) and the warning (stderr) come on different pipes, the agent waits after the header for
tcpdump's `listening on` line (printed after any warning), at most 500 ms, also beyond the 3 s.
`started` is sent when every port has started. If a tcpdump exits before its header (for example
because it refuses the `-j` it was given), sends another magic or link type, or no header comes
within 3 s, the start is refused, the other tcpdumps are stopped, the cards are put back and the
partial files are removed (a stream still open 8 s after its tcpdump
was stopped is given up, not waited for, so the refusal always comes). A tcpdump that exits after
its header while another port is still starting does not refuse the start: it is reported like a
port ending during the capture (`errors` of `status`).

File: `<data_dir>/captures/<UTC start, 20261211T101500Z>-<End System>.scope.pcapng`, created new; on
a name collision `-2`, `-3`, ... go before the suffix. An existing file is never opened for writing.
Taken is the name of a file that is there, also of one set aside as `.failed`, and every name that
this run of the agent has given in a `started`: a client that still asks for a capture which another
one has deleted never meets a later one. The names need not outlive the agent, because its end
closes every connection. A refused start has given no name. With `"pcap":true` the capture's
pcaps belong to its name ("tcpdump's own pcap"): a name is free only when neither the file nor any
of its pcaps, nor any of them set aside as `.failed`, is there.
The file format is `file-format.md`; the agent writes meta tags 1 (format version), 2 (start time,
host clock), 3 (the End System), 4 (note), 6 (network per interface, from `agent.toml`), 12
(periods, when given), 13 (the speed of the `start`), the `table` block when a table is given, and one interface per port with `if_name` = the port name and,
when the port's `address` under sysfs is six hex octets, `if_MACaddr`. Tags 5, 7 to 11 and 14 are
absent (no console). When the capture ends it writes the `stats` block: tag 1 frames per interface,
tag 2 drops per interface (omitted when any port's drops are unknown), tag 3 stop time, tags 4 to 6
the offsets of the port clocks (omitted when they were not read, see "Port clocks").

While it is written the file holds an exclusive `flock`: `files` does not list it, and `fetch` and
`delete` refuse it. The file is created and locked under a hidden temporary name
(`.<stamp>-<End System>.<pid>-<n>.new`) and then hard-linked to its capture name, so it never appears
unlocked. Its pcaps are made, locked and linked the same way, together with it.

#### Time stamps

Each port stamps the frames with the clock of its card, and the agent reads the offsets between these
clocks ("Port clocks"). A port that has no such stamps refuses the start, as above: nothing falls
back to the clock of the computer, and a `start` cannot ask for it.

The agent does not watch the link or the speed of a port during a capture: a capture goes on as long
as its tcpdump does, and tcpdump goes on while the interface stays on, also when somebody changes the
setting of the card from outside meanwhile. At the end every card gets back the setting found at the
start ("Speed of the ports").

#### tcpdump's own pcap

With `"pcap":true` the agent writes, for each port, every byte that tcpdump puts out, unchanged and in
order, to `<stamp>-<End System>-A.pcap` or `-B.pcap` beside `<stamp>-<End System>.scope.pcapng`, `A`
and `B` being the network of the port: the file `tcpdump -w FILE` would have written, classic pcap
with ns stamps. No header is made and no record is put together.

- The capture's one writer thread writes and syncs these files with its own, within the same limits:
  a failed or stalled write of a pcap fails the `stop` as one of the file does, and the whole set is
  set aside as `.failed`. A refused start removes the set.
- A record that the end of the stream cut is kept in the pcap as it came; the `.scope.pcapng` has
  whole records only, and the port is failed (`failed` of `stopped`).
- A stream that breaks inside, at a record header that cannot be read, is read no further: its pcap
  ends with the bytes read up to there, and what tcpdump wrote after it is not in it.
- `stopped` and `last` list them in `pcap`; `files`, `fetch` and `delete` take their names ("File
  names").

### `status`

```json
{"cmd":"status"}
{"ev":"status","captures":[{"file":"20261211T101500Z-es-1.scope.pcapng","end_system":"es-1","ports":["cap0","cap1"],"elapsed_ms":1200,"frames":{"cap0":10,"cap1":10},"bytes":5000,"errors":[]}],"last":[],"reservations":[]}
```

`captures` are the running captures, one per End System, in the order of the End System names; `[]`
when none runs. Each has:

| Field | Meaning |
|---|---|
| `file` | its file name in `captures/`; a client knows its capture by this name |
| `end_system` | its End System |
| `ports` | its ports, in the order of its `start` |
| `elapsed_ms` | time since the capture started, measured by the agent |
| `frames` | frames per port written so far |
| `bytes` | bytes written to the file so far |
| `errors` | what failed so far, in order; `[]` when nothing did |

An entry of `errors` is a text for people:

- a port whose tcpdump exited during the capture: it names the port and quotes the tail of its
  stderr. The other ports go on, and the capture runs until it is stopped even when no port is left;
- the first failed write of a frame to the file (`writing <file>: ...; later frames are lost`). The
  capture then runs on without writing, and its `stop` fails (see `stop`).

There are no drops while a capture runs: tcpdump reports them only when it exits.

`last` holds, for each End System, the last capture of it that ended since the agent started, in the
order of the End System names; `[]` when none did. So the client of one End System still learns how
its capture ended when a capture of another one has ended since. A refused `start` is not a capture.
An entry has one of two forms:

```json
{"file":"20261211T101500Z-es-1.scope.pcapng","end_system":"es-1","frames":{"cap0":5000,"cap1":4998},"drops":{"cap0":0,"cap1":null},"size":1300000}
{"file":"20261211T101500Z-es-1.scope.pcapng","end_system":"es-1","error":"finishing 20261211T101500Z-es-1.scope.pcapng: ..."}
{"file":"20261211T101500Z-es-1.scope.pcapng","end_system":"es-1","error":"20261211T101500Z-es-1.scope.pcapng is finished and kept, but port cap0: ...","kept":true}
```

The first is a finished file, with the fields of `stopped`. The second is a capture whose `stop`
failed, with the message of that `error`. There is then no capture file to fetch, except when
`kept` is `true` (absent = `false`): the file was finished in full, and only a card could not be put
back ("Speed of the ports"). The file can then be fetched and deleted as after a good stop.

`reservations` are the reservations held, the oldest first ("Reservations"):

```json
{"id":"5f3a91c2-1","end_systems":["es-1"],"who":"alice@laptop","why":"board test","held_ms":61000}
```

`held_ms` is the time since it was given. A resumable reservation whose connection has closed has
`"lost":true` as well; otherwise the field is absent (= `false`).

### `stop`

```json
{"cmd":"stop","file":"20261211T101500Z-es-1.scope.pcapng"}
{"ev":"stopped","file":"20261211T101500Z-es-1.scope.pcapng","frames":{"cap0":5000,"cap1":4998},"drops":{"cap0":0,"cap1":null},"size":1300000}
```

- `file` is required: the capture the client means, by the name `started` or `status` gave. The
  client that stops a capture need not be the one that started it. `reservation` (optional) is the id
  of the reservation the client holds.
- Refused with `no capture runs` when none does, and with `<file> is not a running capture` when
  others run. So a late `stop` never ends a capture that someone started since. Refused as well when
  a reservation whose id the `stop` does not carry holds the End System, also one of the same
  client: `es-1 is reserved by WHO: WHY` ("Reservations").
- SIGINT to each tcpdump, SIGKILL after 5 s; the frames still in the pipes are written; each
  tcpdump's summary is parsed. Then the port clocks are read a second time and the cards put back
  ("Speed of the ports").
- `drops` per port = dropped by kernel + dropped by interface (absent line = 0); `null` when the
  port's summary is missing (killed). The file's drops (`stats` tag 2) are omitted when any port's
  drops are unknown.
- `size`: the finished file in bytes.
- `pcap`: with `"pcap":true` at the start, tcpdump's own pcaps, `[{"name","size"}]`, one per port;
  absent without.
- `failed`: the ports that did not end well, `{"<port>":"<reason>"}`, absent when none: a stream
  that ended with an error or before the stop, and a tcpdump whose exit status is not 0, also when
  that shows only during the stop (a tcpdump killed at the stop counts). The file and the `stop`
  are not affected; `capture --pcap` ends with status 1 for it.
- A capture whose file was not written in full fails its `stop` with an `error`: when any frame
  write failed during the capture (even if the disk works again by the stop), or when writing the
  `stats` block or syncing the file fails. The file is then renamed to `<file>.failed` (removed
  when the rename fails), which is not a capture file name: `files` does not list it and `fetch`
  and `delete` refuse it, so a client never fetches it as a good capture (and never deletes it).
  It stays in `captures/` for a look by hand; the `msg` says what happened to it. No `stats` block
  is written after a frame write failed. The same holds for the stop at a signal ("Signals").
- The `stats` block is written only after every port's stream has ended, i.e. its last frame is
  in the queue to the file. A stream still open 8 s after the stop (a stalled disk holding the
  port's reader, or a process other than tcpdump holding its pipe) fails the `stop` the same way:
  its last frames could not be written, so the file is set aside as `<file>.failed`.
- The `stats` block must be written and the file synced within 8 s once every stream has ended;
  a writer stuck longer (a stalled disk) is given up and the `stop` fails the same way (file set
  aside). The stop at a signal uses the same bounds.
- The agent keeps the file's exclusive lock until it is set aside, so no other client can
  `fetch` a failed file in between. The rename (or unlink) waits at most 2 s: one stuck longer
  (a stalled disk) goes on in its own thread, still holding the lock, and the `stop` fails at once
  saying so. A refused `start` removes its file with the same bound.
- The cards are put back after the file ("Speed of the ports"). A card that cannot be put back fails
  the `stop` with `<file> is finished and kept, but port cap0: ...`: the file is whole, stays under
  its name and can be fetched and deleted as usual; its entry in `last` of `status` has
  `"kept":true`.
- Frames go from the port readers to the file through a queue of 1024 frames. When the disk is
  slower than the ports, the full queue stops the readers, tcpdump's pipe fills, and tcpdump
  drops in the kernel (counted in its drops); the agent's memory does not grow.

### `files`

```json
{"cmd":"files"}
{"ev":"files","files":[{"name":"20261211T101500Z-es-1.scope.pcapng","size":1300000}]}
```

The capture files in `captures/` and the pcaps beside them ("tcpdump's own pcap"), sorted by name,
without those of a capture that is being written. A file that the agent cannot open now is left out too:
only the refusal of a `fetch` or a `delete` says whether a file is gone.

### `fetch`

```text
{"cmd":"fetch","file":"20261211T101500Z-es-1.scope.pcapng"}
{"ev":"data","size":1300000}
<exactly size raw bytes>
{"ev":"done","sha256":"<64 lowercase hex digits>"}
```

- After the `data` line come exactly `size` bytes of the file, then the `done` line with the
  sha256 of those bytes. The agent hashes while it sends, so `data` comes at once whatever the
  size. The client reads exactly `size` bytes; fewer (end of stream) is an error; it checks the
  sha256 against its own hash of the bytes.
- Refused for a file of a running capture (its pcaps too), for a file being deleted, and for a name
  that is not a regular file in `captures/` (a symlink, a directory, a missing file). Any other file
  can be fetched while captures run.
- A file that is not there is refused with the fixed text `<file>: no such file`, so that a client can
  tell it from other refusals.
- While it is sent the file holds a shared `flock`: several clients may fetch it at once, and a
  `delete` is refused until the last of them has it. Once locked, the name must still name the
  opened file (same device and inode); otherwise (set aside as `.failed`, or deleted and the name
  reused between the open and the lock) the fetch is refused.
- When the file cannot be read to its `size`, the agent closes the connection: the answer has begun,
  so no `error` can follow.

### `delete`

```json
{"cmd":"delete","file":"20261211T101500Z-es-1.scope.pcapng"}
{"ev":"deleted","file":"20261211T101500Z-es-1.scope.pcapng"}
```

Refused for a file of a running capture, for a file being sent by a `fetch` (on any
connection), for a name that is not a regular file in `captures/`, and when the name
no longer names the file it opened once that is locked (the same check as `fetch`): a new file
under a reused name is never deleted. Two refusals have a fixed text, so that a client can tell them
from others: a file that is not there gives `<file>: no such file`, as by `fetch`, and a file that
another connection fetches or deletes gives a text that begins with `<file> is in use`.

### Reservations

```json
{"cmd":"reserve","end_systems":["es-1"],"who":"alice@laptop","why":"board test"}
{"ev":"reserved","id":"5f3a91c2-1"}
{"cmd":"release","id":"5f3a91c2-1"}
{"ev":"released","id":"5f3a91c2-1"}
```

A resumable one, taken up again by another connection:

```json
{"cmd":"reserve","end_systems":["es-1"],"who":"alice@laptop","why":"board test","resumable":true}
{"ev":"reserved","id":"5f3a91c2-2"}
{"cmd":"resume","id":"5f3a91c2-2"}
{"ev":"reserved","id":"5f3a91c2-2"}
```

A client reserves End Systems so that nobody else starts or stops a capture of them, for example
between its own captures. The refusals name the holder.

- **Held by the connection** that asked. It ends with `release`, with the end of that connection,
  with the agent, and when its holder falls silent. So a killed client or a lost link leaves an
  End System locked for about 60 s at most, and an agent that starts holds no reservation.
- **`resumable`** (optional, absent = `false`): with `true` the reservation does not end with its
  connection. It is then lost (`"lost":true` in `status`): its captures go on and it still refuses
  the others, until it is resumed or released, or 60 s have passed without a command heard. They
  count from the last command, not from the end of the connection.
- **`resume`** moves the resumable reservation `id` to the connection that asks and counts as a command
  heard. The old connection may still be open, as the agent can be late to learn that a link is dead:
  its commands and its end then no longer touch the reservation. Refused with
  `the reservation ID is not held`, or with `the reservation ID is not resumable`.
- **A silent holder loses it.** A holder sends a command at least every 10 s (`softes664-scope reserve`
  sends `status`); after 60 s without a command on its connection the agent ends the reservation, also
  when nobody asks the agent anything. A command of the holder that waits in the agent counts, and so does
  `hello`. What counts is when the agent's end of the connection read the command: one that came after the
  60 s keeps nothing, also when a `start` or a `stop` held the agent up and the reservation has not ended
  yet. A long `fetch` on the holder's connection would keep it silent, so a holder releases before it
  fetches, as `capture` does, or keeps a connection for the reservation alone, as `reserve` does.
- **What counts as heard** is any command of the connection that holds the reservation, and a `resume` of
  it, also one that came in time and still waits in the agent. A command of another connection does not
  count, not even a `start` or a `stop` that carries the `id`: it is carried out by the table below, but
  it does not take the reservation over. So a lost reservation ends after its 60 s unless a `resume`
  comes.
- **All or nothing.** Refused when one of the End Systems is reserved (`es-1 is reserved by WHO:
  WHY`, also when it is being captured in that reservation) or being captured (`End System es-1 is
  being captured (FILE); stop it first`), is unknown (`End System es-9 unknown (not in the agent's
  configuration)`) or is named twice (`End System es-1 given twice`), and when `end_systems` is
  empty (`no End System given`). `who` and `why` have 1 to 200 characters and no control character.
  The agent never waits: a reservation it cannot give is refused at once.
- **`id`**: 8 hex digits that the agent draws from `/dev/urandom` when it starts, `-` and a counter,
  so an id of an earlier agent matches none of a later one. It is no secret: whoever may open the
  socket may do everything ("Who may connect"). It keeps apart two clients that do not mean to
  disturb each other, it is no protection against one that does.
- **`release`** ends the reservation `id`, a lost one too, from any connection that names it. Refused
  with `the reservation ID is not held` when it is not.
- **A capture started in a reservation ends with it.** However the reservation ends, the agent stops
  the captures started with its `id` as `stop` does: the files are finished and kept, the cards are
  put back. So a killed client leaves no capture behind that blocks the next one for longer than the
  60 s of a resumable reservation. Their client sees that its capture has ended and fetches the file.
  A capture without a reservation outlives its client.

`resumable`, `resume` and `lost` came without a new protocol version. An agent that does not know them
refuses the `reserve` (``bad `reserve`: unknown field `resumable`...``) and the `resume`
(``unknown command `resume` ``), and takes nothing.

`start` and `stop` take the optional `reservation`:

| | End System free | reserved, right `id` | reserved, no or another `id` |
|---|---|---|---|
| `start` without `id` | starts | - | refused: `es-1 is reserved by WHO: WHY` |
| `start` with `id` | refused: `the reservation ID has ended`, or `the reservation ID does not hold es-1` when it is held for other End Systems | starts | refused, names the holder |
| `stop` | stops, whatever `id` | stops | refused, names the holder |

A `start` whose reservation has ended is refused although the End System is free: its client
believes it is protected and is not. A `stop` in the same case goes through: nobody is left with a
capture they cannot stop. `fetch` and `delete` do not look at reservations.

### File names

`file` of `stop`, `fetch` and `delete` is a bare file name: only `[A-Za-z0-9_.-]`, not starting
with `.`, ending in `.scope.pcapng` with a non-empty part before it, at most 255 bytes. `fetch` and
`delete` (and `files`) also take the name of a pcap, which ends in `-A.pcap` or `-B.pcap` instead,
by the same rule. Anything else (`/`, `..`, empty, another suffix) is refused; a `stop` refuses it as
a name that is not a running capture. `started`, `status` and `stop` name `.scope.pcapng` files only.

## The agent on the host

`softes664-scope agent --config PATH` serves with the configuration file `PATH`, by default
`/etc/softes664-scope/agent.toml`, read once at the start: a changed file counts from the next start.
With `--check` it only checks the file. A file that is refused ends the agent with exit code 2 and
the reason on stderr. Once it serves it says so on stderr (`agent: serving on <socket>`).

| Key of `agent.toml` | Default | Meaning |
|---|---|---|
| `socket` | `/run/softes664-scope/agent.sock` | the socket to listen on. The agent accepts paths that no address can name: use no `:`, and no `%`, `$` or `\` when clients come through ssh ("Addresses") |
| `data_dir` | `/var/lib/softes664-scope` | holds `captures/` and the table root `tables/` |
| `table_roots` | none | globs of more table roots (`tables`) |
| `tcpdump` | `/usr/bin/tcpdump` | the tcpdump to run |
| `sysfs` | `/sys` | the root of `class/net/<port>`; another root is for tests and stands for cards made of files, never real ones |
| `[[port]]` | at least one | a capture port and what it is cabled to: `name`, `end_system`, `network` (`"A"` or `"B"`) |

Every path is absolute; `~` is not expanded. An unknown key is refused, and so are

- a file without a `[[port]]`;
- a port `name` that is no interface name (1 to 15 of `A-Z a-z 0-9 _ . -`, not `.` or `..`);
- a port name listed twice, and two ports of one End System on the same network;
- an `end_system` that does not match `[A-Za-z0-9_-][A-Za-z0-9_.-]{0,39}` (it is part of the file
  name);
- an empty entry of `table_roots`;
- a socket path too long for the system ("Addresses").

### Start

The agent takes its place in this order. A step that fails refuses the start: the reason goes to
stderr and the exit code is 1. The data folder and the socket's folder must exist; the agent does not
make them.

1. It locks `<data_dir>/agent.lock` (exclusive `flock`). When the lock is held, another agent serves
   this data folder.
2. It locks `<socket>.lock`, beside the socket, the same way. So two agents with different data
   folders never both take one socket path.
3. It looks at the socket path:
   - nothing is there: it goes on;
   - a socket that accepts a connection: another agent listens there, so the start is refused;
   - a socket that refuses the connection (`ECONNREFUSED`): an earlier agent left it, so it is
     removed;
   - a socket where the connect fails in any other way (`EACCES`, for example): refused with that
     error, as an agent may be listening there;
   - anything else, a regular file for example: refused, never removed.
4. It binds the socket and sets its mode to 0660.
5. It remembers the inode of the socket, to remove only its own one at the end.

The lock files stay; a lock ends with the process that holds it. The locks rely on `flock`, and so
do those of the capture files: the data folder and the socket's folder are assumed to be on a local
disk (on NFS, Linux emulates `flock` with POSIX locks, which are weaker).

### Who may connect

Everyone who may open the socket: its owner and its group, which is the group the agent runs in.
There is no other check: every client may reserve End Systems, fetch and delete every finished capture,
and stop a running one whose End System no other client has reserved. Over ssh the user who logs in must be in that
group.

### Signals

On SIGTERM, SIGINT or SIGHUP (a closed terminal) the agent:

1. finishes a `start` or `stop` it is carrying out;
2. stops the running captures one after another as `stop` does, so the files are finished and kept
   and the cards are put back; what happened meanwhile in a capture not yet stopped (a port that
   ended) is taken in before its stop, so it is not waited for. One stop takes up to about 24 s when
   the disk stalls ("Limits");
3. removes its socket, unless the path by now holds another one;
4. exits with code 0.

A SIGHUP that was ignored when the agent started (`nohup`) stays ignored, by the guards and their
tcpdumps too: a running capture goes on.

Commands that still wait are not carried out. Answers already given are written for up to 1 s more;
then every connection is closed, also one whose `fetch` is not through. An agent that is killed
(SIGKILL) or crashes does none of this: its tcpdumps are ended by their guards (below), the file of
its captures have no `stats` block, the cards stay at the speed of the capture and switched on, and
the socket is left behind for the next start to remove.

### tcpdump and its guard

- Each tcpdump runs under `softes664-scope agent-guard -- <tcpdump argv>` (hidden subcommand): the
  guard forwards tcpdump's stdout unchanged and, when signalled by the agent (SIGTERM, SIGINT or
  SIGHUP) or when the agent dies (Linux: parent death signal; every Unix: its parent pid changes),
  sends SIGINT to tcpdump, SIGKILL after 5 s, and exits with tcpdump's status. Linux clears the
  parent death signal of a program with file capabilities, so tcpdump itself cannot carry it.
  Right after the spawn the guard writes `agent-guard: tcpdump pid <pid>` to stderr: when the
  agent has to SIGKILL a guard that does not end (its stream still open 8 s after the stop, or
  the guard not exiting 2 s after its stream ended), it SIGKILLs tcpdump by that pid first.
- tcpdump's stderr goes to the agent: it is checked for the time stamp warning at start, parsed
  for the summary (`N packets captured`, `received by filter`, `dropped by kernel`, optional
  `dropped by interface`) at stop, and its tail is quoted in errors.
- The agent's own stderr is its log, tcpdump's lines included; it is not part of the protocol. A
  failed write there is ignored, so it never ends a capture.

### Speed of the ports

An End System runs at the fixed speed of its configuration table, without auto-negotiation, and a
port that negotiates finds no such partner. So a capture sets the cards of its ports to the speed of
its `start`, and puts them back afterwards. A card that is switched off (its interface is
administratively down) is switched on for the capture. The way to the cards is the ethtool ioctl
(`ETHTOOL_GLINKSETTINGS`, `ETHTOOL_SLINKSETTINGS`) and, for the switch, the interface flags
(`SIOCGIFFLAGS`, `SIOCSIFFLAGS`); for both the agent needs `CAP_NET_ADMIN`.

- **Supported speeds.** The agent reads once, when it starts, which modes the card of each
  configured port supports, and judges every `start` by that. A port that is missing then, or whose
  card cannot be read, does not keep the agent from starting: it says so on stderr, serves the other
  ports and refuses a `start` on this one. A restart of the agent reads the card again.
- **Before the capture.** The agent reads the present setting of each card and whether it is on. One
  that is set to the speed already (fixed, full duplex, no auto-negotiation) is not set, one that is
  on not switched. Every other one is set so, then switched on. If that fails for one, the start is
  refused and all are put back. The first tcpdump runs after the last card.
- **The switch** changes the flag `IFF_UP` alone: the other flags are read again just before each
  change and written back as they are.
- **During the capture** no card is touched, and the speed is not read, compared or watched. Another
  speed on the other side means no link. A change of the card from outside (another speed and back,
  for a cut of the link) does not end the capture: tcpdump goes on while the interface stays on.
- **After the capture,** once the port clocks are read the second time, every card of the capture
  gets the setting found at the start: one that the start changed its former setting,
  auto-negotiation with the modes it advertised; one that the start left as it was is read again and
  set only when its setting (auto-negotiation, speed, duplex, port, MDI control, advertised modes)
  differs, so a change from outside is undone. A card that was off is switched off again. So it is
  after a stop, a failed start, a failed port, a failed write, the end of a reservation and at a
  signal that ends the agent ("Signals").
- A card that cannot be put back (or switched off again) fails the `stop`:
  `<file> is finished and kept, but port cap0: ...`. The other cards are still put back, and the file
  is whole and kept under its name. At a signal the agent says it on stderr. A card that had a fixed
  speed and no link at the start does not tell that speed: it is not put back, and stderr says so. A
  SIGKILL leaves the cards at the speed of the capture and switched on.

### Port clocks

Each port stamps its frames with its own hardware clock (PHC). For a capture of two or more ports
the agent reads how far each clock is from the clock of the first port of `ports`; it never sets or
adjusts a clock.

- The clock of a port is `/dev/ptpN`, `ptpN` being the single entry of that form in
  `<sysfs>/class/net/<port>/device/ptp/`. The agent opens it read-only, so its user needs the right
  to read the device ([agent-service.md](agent-service.md#6-the-clocks-of-the-ports), "The clocks of the ports"). Linux only.
- One reading of a port: the request `PTP_SYS_OFFSET_EXTENDED` gives 25 samples of the system time,
  the port's clock and the system time again. The sample with the shortest time between its two
  system times counts: the port's clock minus the middle of the two is its offset to the system
  clock. The offset between two ports is the difference of these offsets, its error the sum of half
  the time between the system times of each, rounded up.
- The first port is read again after the others. When its two offsets to the system clock differ by
  more than their errors allow, the system clock was stepped in between and all ports are read again,
  3 times at most. A smaller difference adds to the error: the error of the first port reaches from
  its first offset to the far end of the second one's. So the error holds also when the system clock
  was stepped once during the reading and that was not noticed, for example inside a sample, whose
  two system times are then too close. Several steps during one reading are not covered.
- Fallback, when the driver or the kernel refuses the request (`EOPNOTSUPP`, `ENOTTY`, `EINVAL`) for
  a port or the system clock was stepped each time: the clocks are read in turn with
  `clock_gettime`, for each port 32 times the first port's clock, the port's clock and the first
  port's clock again. The round with the shortest time between its two outer readings counts: the
  offset is the port's clock minus the middle of the two, the error half the time between them,
  rounded up. This error is several times larger.
- The clocks are read twice: during the capture, as soon as every port has had its first frame, and
  when the capture ends, after every port's stream has ended and before the cards are put back. They
  become `stats` tags 4 and 5, and the largest error of all of them tag 6 (`file-format.md`).
- The first reading waits for the frames because a port may set its clock anew when its link comes
  up, which a `start` often causes ("Speed of the ports"). A reading before that would compare a
  clock that is gone. A frame, one that passes the filter of the `start`, shows that the link is up.
- A thread of its own makes the first reading: neither the frames nor the answers wait for it. A
  capture that ends meanwhile waits for it 2 s at most.
- What the two readings do not cover: a link that is lost and comes back during the capture, after
  the first reading. The port's clock may jump then, and neither reading says when.
- Each reading is one line on stderr, which names the method only when it was the fallback:

  ```text
  agent: port clocks after the first frames: cap1 2000000 ns from cap0, ± 810 ns
  agent: port clocks after the stop: cap1 2000400 ns from cap0, ± 4295 ns (fallback: clock_gettime)
  ```

- A port that has no frame until the capture ends, or a clock that cannot be read at either time,
  never fails the `start` or the `stop`: the file gets none of the three tags, and stderr says why
  once (`agent: the offsets of the port clocks are not recorded: port cap1: <reason>`). A capture of
  one port reads no clock and logs nothing.
- For tests, `SCOPE_FAKE_PHC` holds made-up readings, `<port>=<first>,<second>` joined by `;`, each
  in ns, or `-` for a clock that cannot be read then; a port that is not listed cannot be read at
  all. The further item `wait:PATH` makes the first reading last until the file PATH exists. With a
  value that does not have this form no offsets are recorded, and stderr says so.

## The client

`softes664-scope capture`, `reserve` and `status`, and the capture dialog of `view`
(`crates/softes664-scope/src/remote/`).

### Connecting

- `unix://`: the client connects to the socket.
- `ssh://`: ssh forwards a private local socket to the agent's socket.
  1. `ssh -G -N -o ... [-p PORT] [user@]host`, with the options of step 2 up to
     `ServerAliveInterval`, gives the user's ssh configuration for the host as the tunnel will see
     it, without connecting; it gets 15 s. The client refuses the host, by name, when that shows a `localforward`, `remoteforward` or
     `dynamicforward`: the tunnel would open those ports too. It also refuses
     `clearallforwardings yes`, which would remove the tunnel's own forward.
  2. The client makes a private folder (mode 0700) under the temp folder, whose path must suit
     `-L` as a socket path does ("Addresses"), and starts, in its own process group (a Ctrl-C
     in the terminal then leaves the tunnel up for the `stop`):

     ```text
     ssh -N -o ExitOnForwardFailure=yes -o BatchMode=yes -o ConnectTimeout=10
         -o ServerAliveCountMax=3 -o ControlMaster=no -o ControlPath=none
         -o Tunnel=no -o PermitLocalCommand=no -o ForwardAgent=no -o ForwardX11=no
         -o ServerAliveInterval=SECONDS [-o ForkAfterAuthentication=no] [-p PORT]
         -L <folder>/s.sock:<remote socket> [user@]host
     ```

     The options win over the user's configuration, so the tunnel stays one foreground process that
     forwards one socket and runs no command after the login. `ForkAfterAuthentication` is given when
     the answer of step 1 shows that setting: an ssh before OpenSSH 8.7 refuses it as unknown, and
     cannot have it in its configuration. What the login needs is the user's: `ProxyJump`,
     `ProxyCommand`, `IdentityFile`, `Port`, `User` and the like. The connection to a jump host
     follows that host's own entry.

     `SECONDS` is 15 for the commands and 5 for the capture dialog. A capture machine that falls
     silent, because its network fails or it is switched off, is thus noticed after about 20 s by the
     dialog and after about 60 s by the commands: ssh ends when the pause after the third unanswered
     question is over too, `(ServerAliveCountMax + 1) x ServerAliveInterval`. Both times are computed
     from the options of ssh; for the dialog a trial with a local ssh gave the same. The agent counts
     its 60 s from the last command it heard ("Reservations"), so about 40 s of them are left to the
     dialog, while the commands notice the loss at about the time the agent ends their capture.
  3. It waits up to 15 s for `<folder>/s.sock`, which ssh makes after the login, and connects to it.
     When ssh ends first, that is the failure.
- A failure before the answer to `hello` carries the tail of ssh's stderr. When the agent's socket
  is missing or the ssh user may not open it, ssh says so there (`open failed: ...`).
- At the end the client closes the connection, kills ssh and waits for its exit, and removes the
  folder. A client that crashes leaves both behind.
- A connection that ends later ends the session: the client says so, with the tail of ssh's stderr. An
  end in the middle of an answer or of a file's bytes is the same.
- `SCOPE_SSH` names another program to run as ssh.

### A capture

`hello` → `list`, `tables` → `table` (for a table of the capture machine) → `reserve` → `start` →
`status` once a second → `stop` → `release` → `fetch` → `delete` (and with `--pcap` a `fetch` and a
`delete` for each pcap).

- One capture is one End System. `capture` takes it and its channels by name (`--end-system`,
  `--channel`) and finds their ports in `list`, network A first. Without `--end-system` the agent must
  have a single End System, and without `--channel` every channel it has is captured.
- With a table, the client reads it, a file of its own or one of the capture machine through
  `table`, decodes it and takes the speed of the `start` from it. A table that does not decode, or
  whose speed is not 10 or 100 Mb/s, is an error before anything starts:
  `This table is for 1000 Mb/s. Capture supports 10 and 100 Mb/s.` The bytes it read are the ones it
  sends and the agent stores. With `capture --speed 10|100` it sends no table and that speed.
- `capture` reserves its End System once it has read the table, for `USER@HOST` and with `a capture` as
  the reason, and sends the id with its `start` and its `stop`. A refused `reserve` ends it with status
  1 before anything starts. It sends `release` as soon as the capture has ended, however that came
  about, and before the `fetch`, so the End System is free while a long file is copied; and after a
  refused `start`. A `release` refused because the reservation has ended already is no failure. The
  `status` of every second is the sign of life. The reservation is not resumable: a `capture` that is
  gone cannot come back.
- In a reservation that is there already (`SCOPE_RESERVATION` holds its id, as `reserve` sets it; an
  empty value counts as none) `capture` sends that id with its `start` and its `stop`, and neither
  `reserve` nor `release`.
- The client knows its capture by the file name in `started`. Its capture has ended when `status`
  no longer lists that file among `captures`: the reservation it was started in ended, or another
  client stopped it, which for a reserved End System takes the id. The client then fetches its own
  file by that name. A refused `stop` is followed by a `status`, whose `last` entry of the End System
  says how the capture ended; when the capture still runs, the refusal is the failure.
- The dialog does the same with a resumable reservation, for `USER@HOST` and with `a capture in the
  viewer` as the reason. It never follows or stops a capture that is not its own, one of the command line
  included. It remembers the id and the file of its capture for each address, only as long as the program
  runs, until the file is fetched or gone, the copy is cancelled, or the capture failed without a file. A
  copy that a lost connection ended is tried again at each Connect. One that failed for another reason (no
  room on the disk, a wrong sha256, a refusal of the agent) is tried again at the next Connect only; when
  that fails too, the dialog says that the file stays on the capture machine and forgets the capture, so
  that a new one can be started. After `hello`, Connect asks in this order:
  1. An id is remembered for the address: `resume`. When it is held and the capture runs, the dialog
     follows it; if the connection was lost before the answer to a Stop, it carries that Stop out at once,
     with the `stop`, `release` and `fetch` of any other. A `stop` that the agent refuses is no longer
     asked for, and one that has no answer again is left to the next Connect. When the capture has ended,
     it releases an id that is still held. Then, or when the id is no longer held, it looks the file up in
     `last` and `files`, fetches it and says that the capture ended, and that it did so without a
     connection unless a Stop was sent or its end was known before. A file that `files` does not list is
     asked for with `fetch` all the same, and so is the file when `files` is refused. Only one whose
     `fetch` is refused with `<file>: no such file` is said to be gone; any other refusal is a failed
     copy. When the `start` had no answer, the name of the file is not known: once the id is not held any
     more, the dialog says that a capture may have been recorded.
  2. No id is remembered, but `status` lists a `lost` reservation with this `USER@HOST` and the dialog's
     reason: a former run of the viewer left it. `resume`, and the dialog follows the capture of its
     End System. (It may also be the dialog's own, under another spelling of the address: a Stop
     without an answer goes with the id and is carried out here too. A new run knows of none.) Without a
     capture it is released. One that is not `lost` is left alone: another viewer
     of the same user may hold it, or the agent has not yet noticed that the connection of the former
     run is gone. A viewer that still runs but has no connection cannot be told from a former run: a
     second viewer of the same user takes its capture up, and when both connect to it, only the last
     one to `resume` holds the reservation.
  3. Otherwise the form.
- While the form shows, the dialog asks `list` and `status` once a second. An End System in a
  reservation, or in `captures` without one, is in use: its Start is off.
- Closing the dialog's window during a capture hides it; the connection stays. When it is lost during
  the capture or the copy, the window opens again by itself, once for each loss. The dialog's
  Disconnect and the end of the viewer close the connection without `stop` and `release`, so the
  capture has the 60 s of the lost reservation. The dialog counts them down from the moment it sent the
  last command whose answer shows that the reservation is held: `reserve`, `start`, `resume`, or a
  `status` with its capture. The agent counts from when it heard it, which is later: the dialog may
  show less time than is left, not more. It counts by a clock that goes on while the computer sleeps. A
  `resume` that is refused ends the count at once. The dialog cannot know that the agent itself has
  ended, or that another viewer of the same user has taken the reservation: then the capture may end
  before the count does.
- An agent without `resumable` refuses the dialog's `reserve`; the dialog then says that the capture
  machine runs another version.
- A capture that failed (the `error` form of `last`) is not fetched, except one with `"kept":true`,
  whose file was kept whole while a card could not be put back: `capture` prints why, fetches the
  file (and with `--pcap` its pcaps) as usual and ends with status 1. The dialog fetches and opens the
  file too, takes its size from `files`, and says `The capture was saved to this computer.` and what
  became of the cards. For that it reads the message after `but`, one or more of these joined by `; `:

  | In the message | In the dialog |
  |---|---|
  | `port cap0: its former setting is not back: ERROR` | `The capture machine could not restore network card cap0.` |
  | `port cap0: not switched off again: ERROR` | `The capture machine could not switch off network card cap0.` |
  | `port cap0: reading the setting of its card: ERROR` | `The capture machine could not check network card cap0.` |

  ERROR stands in a line of its own below. Any other message is shown as it came, below
  `A card of the capture machine was not put back.` The dialog says the same of the cards when the
  copy fails or is cancelled, and when the capture ended while nobody was connected.
- `capture --pcap` fetches the pcaps after the file, each verified by its sha256, to
  `<stem>-A.pcap` and `<stem>-B.pcap` beside the local file (the stem: the name without
  `.scope.pcapng`, or the whole name of an `-o` that does not end so), then deletes the agent's
  copies. With `-o` it refuses to start when one of these names, or its `.part`, exists; without
  `-o` it takes the first number at which none of them does (below). When somebody has taken one of
  the files meanwhile, the capture file or a pcap, it fetches the others and names the missing one.
  Once every file is fetched it ends with status 1 when a port failed (`failed`), a port's drops are
  unknown, or how the capture ended is unknown; without `--pcap` these do not change its status. A
  file that was missing gives status 1 with and without `--pcap`.
- Two clients may fetch the same file, and both get it. Each deletes the agent's copy after its
  verified fetch. A `delete` refused because the file is already gone counts as done, and so does one
  refused because the file is in use: the client that still fetches it deletes it.
- A `fetch` refused because the file is not there says that another client fetched it.
- `capture` ends its connection at a Ctrl-C before the capture has started, and with it the reservation,
  also while it waits for the answer to its `start`: a capture that the agent starts all the same ends
  with the reservation, its file stays, and `capture` says so. In the reservation of `SCOPE_RESERVATION`
  such a capture would go on, so there `capture` waits for the answer, then stops the capture and fetches
  the file as usual; a second Ctrl-C ends that wait. When the connection is lost during the capture, its
  own reservation ends, so the agent ends the capture and keeps the file: at once when it sees the
  connection close, otherwise after 60 s without a command. `capture` says so and names the file. In the
  reservation of `SCOPE_RESERVATION` the capture lasts as long as that one, and `capture` says that. When
  the `start` gets no answer, it says the same of a capture that may have started.
- SIGTERM and SIGHUP (a closed terminal) count in `capture` as a Ctrl-C does, also when its output
  can no longer be written; otherwise the file would not be fetched and the tunnel would stay.
  Any two of the three signals are a first and a second one, but a SIGTERM or SIGHUP that comes again
  within 2 s of the first counts once: some shells and `timeout` send theirs twice. A SIGTERM after a
  first SIGINT is the same stop, never an abort: a script that ends its `capture` with SIGTERM after
  the terminal's Ctrl-C still gets its file. A SIGHUP ignored
  at the start (`nohup`) stays ignored. SIGKILL leaves the tunnel behind, and
  the agent ends the capture as after a lost connection.
- `hello` is waited for 20 s, every other answer 300 s ("Limits"); a fetch may take any time but not
  30 s without progress. An `error` in place of `hello` (`too many connections`) is shown as it is.
- A fetch writes `<dest>.part`, checks the sha256 and renames it to `<dest>`. The `.part` is created
  new: a fetch refuses to start when it exists (another fetch to the same name writes it, or one was
  killed; remove it by hand). The rename does not replace a file (`renamex_np` `RENAME_EXCL` on
  macOS, `renameat2` `RENAME_NOREPLACE` on Linux; a check before a plain rename on a file system
  without it): a destination that appeared meanwhile fails the fetch, and the agent's copy stays.
- A failed or aborted fetch removes the `.part` and keeps the agent's copy. An abort (the dialog's
  Cancel, a second Ctrl-C) counts from the request until the file is published, also while waiting
  for `data` and for `done`; one that comes after that keeps the agent's copy too (no `delete`).
- Cancel while connecting, and a Ctrl-C before the capture has started, end the wait for `list`,
  `tables`, `status` and `table` in the same way; the dialog's Cancel also ends that for `resume` and
  `files`. A `start`, a `stop` and a `delete` are not cancelled: the agent carries them out, whether or
  not somebody waits for the answer.
- The dialog closes the connection at once at Disconnect, whatever it waits for. When the viewer
  quits, a `start`, a `stop` or a `delete` under way has 2 s for its answer, then the connection is
  closed too. Either way its ssh and the private folder are gone before the viewer has ended.
- A file name in `started`, `status`, `stopped` or `files` that is not a bare capture file name
  ("File names"; in `files` and in `pcap` of `stopped` and `last`, a pcap name) is a protocol error:
  it becomes a local path.
- Local names: `-o`, or `~/Documents/softes664-scope/captures/<name>`; when that file (or its
  `.part`) already exists, e.g. an earlier copy whose `delete` failed, the dialog and `capture`
  without `-o` use `<stem>-2.scope.pcapng`, `-3`, ...; with `--pcap` the first at which neither the
  file nor any of its pcaps (or `.part`) exists. An existing `-o` is refused.

### `reserve` and `status`

- `reserve` opens one connection, sends `reserve` (with `--all`: every End System of `list`), and
  runs COMMAND with `SCOPE_RESERVATION=<id>`. A thread of its own holds the connection: it sends
  `status` every 10 s as the sign of life and says once on stderr when the reservation is lost (the
  connection closed, or `status` no longer lists the id); COMMAND goes on. When COMMAND has ended it
  sends `release` and waits for `released` as long as for any answer. Without `released` it says so
  on stderr; its exit status stays that of COMMAND. Its own failures, wrong options among them, exit
  125.
- Inside another reservation (`SCOPE_RESERVATION` set) `reserve` asks `status`: when that
  reservation is listed and covers the End Systems, it runs COMMAND in it and takes nothing;
  otherwise it fails before COMMAND.
- `reserve` does not ask for a resumable reservation: it cannot come back, so the End Systems are free
  as soon as it is gone.
- `status` asks `status` once and prints a line per capture and per reservation, or `free`. The line of
  a lost reservation says so at its end: `(5f3a91c2-2, 12 s, connection lost)`. It is held all the
  same, so the exit status is 3.
