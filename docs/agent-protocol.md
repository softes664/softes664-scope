<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# Capture agent protocol

Protocol version 6. The capture agent, `softes664-scope agent`, is a service on the capture machine. It
listens on a unix socket, sets the network cards, runs a capture recorder for each port and hands out the
recordings. Its clients are `softes664-scope capture`, `reserve` and `status` and the viewer's capture dialog;
they connect to the socket on the same machine or through ssh. The types are in
`crates/softes664-scope/src/remote/proto.rs`. How to install the service is in
[agent-service.md](agent-service.md).

- The agent sends nothing unasked. A client that follows a capture asks `status`.
- A capture is one End System on one or two ports. Captures of several End Systems run at once, one for each.
- The agent knows no configuration table and writes no copy of the frames: the recorder's file of each port is
  the capture. The agent adds a note, `NAME.capture.json` ([file-format.md](file-format.md#the-agents-note-namecapturejson)).
- A capture is known by its **name**, `20261211T101500Z-es-1`: the time of its start (UTC) and the End System.
  Every file of it begins with that name.
- A capture has a maximum size. The agent stops one that reaches it by itself.
- A client can reserve End Systems, so that nobody else starts or stops a capture of them. A capture started in
  a reservation ends with it; one started without goes on when its client disconnects.

## Addresses

| Address | Reaches |
|---|---|
| `unix:///path/agent.sock` | the socket at that absolute path on this machine |
| `ssh://[user@]host[:port]` | the default socket, `/run/softes664-scope/agent.sock`, on `host` |
| `ssh://[user@]host[:port]/path/agent.sock` | the socket at that absolute path on `host` |

`host` may be an alias of the user's `~/.ssh/config`; an IPv6 host stands in brackets
(`ssh://user@[fd00::1]:22`). Refused are a host or a user that is empty, holds a space or starts with `-`, and a
socket path that is not absolute, ends in `/`, holds a control character or a `:`, or, for `ssh://`, a `%`, a `$`
or a `\`: ssh would change these. The path must be shorter than 104 bytes on macOS and 108 bytes on Linux; for
`ssh://` the limit is that of the client's machine.

## Lines

- One JSON object per line, UTF-8, ended by `\n`. Commands carry `"cmd"`, answers `"ev"`. Binary data comes only
  in the answer to `fetch`.
- Every command gets one answer, its event or an `error`, in the order of the commands. Blank lines are ignored.
- A command with a field that it does not have is refused.
- A command line of 64 KiB or more is skipped and answered with an `error`; the connection stays open.
- At most 16 connections. The next one gets the `error` `too many connections` and is closed.
- A connection that takes no data for 60 s while an answer is written to it is closed. An idle one stays open.
- The agent runs one command at a time, whatever connection it comes from. A `fetch` that is read slowly holds up
  nobody, and `hello` is answered at once, also while a `start` or a `stop` runs.

A command thus may wait behind those of others. `start` mostly takes 1 to 4 s, in which the recorders wait for
the link to settle; one that fails takes up to 43 s. A `stop` takes a second or two, and up to 35 s when a
recorder does not end or the disk stalls. The client waits 360 s for an answer, which is enough for a failed start
and a stop of each of 4 End Systems, 20 s for `hello`, and 30 s for the next part of a `fetch`. Calls into the
kernel that hang have no limit.

When a connection ends, a command that the agent has read is still carried out, and the reservations of the
connection end or are lost ("Reservations").

## Errors

```json
{"ev":"error","cmd":"start","msg":"port p9 unknown (not in the agent's configuration)"}
```

`cmd` is the command that was refused, `""` when the line has no usable one. `msg` is for people. The `error` of
a `start` has two more fields when they apply:

- `port`: a `start` without this port may work. The recorder refused it (`"port":"cap0"`), or it is not on the
  machine (`"port":"cap0","gone":true`).
- `cards`: a card that the failed start had set was not put back, in the form of the [result](#the-result).

What goes wrong in a running capture answers no command: it is in `errors` of `status`, then in the result.

## Commands

### `hello`

```json
{"cmd":"hello"}
{"ev":"hello","version":"0.3.0","proto":6}
```

A client sends it first and closes the connection when `proto` is not its own.

### `list`

```json
{"cmd":"list"}
{"ev":"ports","ports":[{"name":"cap0","end_system":"es-1","network":"A","link":true}]}
```

The ports of `agent.toml` in the order of that file. `link`: the interface is there and up now.

### `start`

```json
{"cmd":"start","ports":["cap0","cap1"],"speed_mbps":100,"reservation":"5f3a91c2-1"}
{"ev":"started","capture":"20261211T101500Z-es-1"}
```

| Field | Meaning |
|---|---|
| `ports` | the ports to record, of one End System, each once |
| `speed_mbps` | the speed to set them to, 10 or 100 |
| `reservation` | the id of the reservation the client holds; may be left out |
| `max_mb` | the maximum size of this capture in MB (10^6 bytes), a whole number from 1 on; without it that of `agent.toml` |

`started` says that the recorder of every port records, not that a link is there: a capture is normally started
before the End System is switched on. It is refused, among others, when

- the End System is reserved by somebody else or being captured
  (`End System es-1 is being captured (20261211T101500Z-es-1); stop it first`);
- a port is unknown, is not on the machine, or has a card that does not support the speed;
- the End System is in `owed` (see `status`), whichever of its ports are asked for
  (`es-1: its cards are not put back yet, as the recorder of port cap0 may still run; try again when it has ended`);
- a recorder may still run on a port;
- the traffic sender of this machine sends on a port, or has not put it back yet
  (`traffic is being sent on port cap0, or was and is not put back yet`);
- a card cannot be set;
- a recorder refuses the port, or does not record within 10 s.

After a refusal the cards are put back and no file is left. A card that could not be put back is in `cards`. When
a recorder outlived the failed start, the End System is in `owed` until it has ended; what goes wrong after that
is only in the agent's log.

The name gets `-2`, `-3` and so on at its end when a file of a capture with that name is there, or when this agent
has given the name before.

### `status`

```json
{"cmd":"status"}
{"ev":"status",
 "captures":[{"capture":"20261211T101500Z-es-1","end_system":"es-1","ports":["cap0","cap1"],"elapsed_ms":1200,
              "frames":{"cap0":10,"cap1":10},"size":5000,"max_mb":2000,"errors":[]}],
 "last":[],
 "reservations":[{"id":"5f3a91c2-1","end_systems":["es-1"],"who":"alice@laptop","why":"board test","held_ms":1500}],
 "max_capture_mb":2000}
```

(One line in truth, as every answer.)

- `captures`: the running ones. `frames` are counted by reading along in the recordings; `null` means that this is
  no longer possible. `size` is the sum of the recordings in bytes, `max_mb` the maximum size of the
  capture in MB. `errors` are texts for people: a recorder that ended (the other port goes on), or a recording that
  cannot be read along. Drops are known only at the end.
- `last`: the [result](#the-result) of the last capture of each End System that ended since the agent started.
- `reservations`: with `"lost":true` when the connection of the holder is gone and it may come back.
- `max_capture_mb`: the maximum size in MB of a capture whose `start` names none, from `agent.toml`; always there.
- `owed`: the End Systems whose cards are not put back yet, because a recorder may still run:
  `[{"end_system":"es-1","why":"its cards are not put back yet, as ..."}]`. Absent when there is none.

### `stop`

```json
{"cmd":"stop","capture":"20261211T101500Z-es-1","reservation":"5f3a91c2-1"}
```

The agent asks the recorders to end, reads the clocks, names the recordings, puts the cards back, writes the note,
and answers `stopped` with the result, whatever went wrong. An `error` means that nothing was done: the capture does
not run, or its End System is reserved and the `stop` does not carry the id.

### The maximum size

About once a second the agent compares `size` with the maximum of the capture. When it is reached, the agent stops the
capture as a `stop` does, whoever holds its End System, and a reservation stays as it is. Nothing is cut off, so the
recordings get larger than the maximum: by what comes until the look and until the recorders have ended, and, when
the agent is busy with a `start` or a `stop` of another End System, by what comes until that is over.

No client is told: the capture is no longer in `captures`, and its result in `last` has `reached_max_mb`, as has the
note. A `stop` that comes too late is refused, since the capture does not run any more. Any other end leaves
`reached_max_mb` out, also when the capture passes its maximum while it is being stopped.

### The result

It is the answer to `stop` and an entry of `last`, there also for a capture that the agent stopped by itself:

```json
{"ev":"stopped","capture":"20261211T101500Z-es-1","end_system":"es-1",
 "frames":{"cap0":5000,"cap1":4998},"drops":{"cap0":0,"cap1":null},
 "recordings":[{"name":"20261211T101500Z-es-1-A.pcapng","size":1300000},
               {"name":"20261211T101500Z-es-1-B.pcapng.failed","size":1290000}],
 "failed":{"cap1":"the recorder stopped: the carrier is absent at the end read"},
 "failed_at_stop":["cap1"]}
```

| Field | Meaning |
|---|---|
| `frames` | frames of each port; `null`: not all were counted |
| `drops` | frames that socket and card dropped; `null`: not known |
| `recordings` | name and size of each recording, in the order of the ports |

The other fields are there only when there is something to say:

| Field | Meaning |
|---|---|
| `failed` | why a port failed, by port |
| `failed_at_stop` | the ports of `failed` that recorded until the stop and failed only then |
| `missing` | why a port has no recording, by port, and under `note` why there is no note |
| `cards` | the cards that were not put back, joined by `; `: `port cap0: its former setting is not back: ERROR`, `port cap0: not switched off again: ERROR` or `port cap0: reading the setting of its card: ERROR` |
| `waits` | a recorder may still run. Until it has ended no recording has its name and no card is put back |
| `reached_max_mb` | the agent stopped the capture because its recordings together had reached this size in MB, its maximum |

The agent looks before every command whether the recorder of a capture with `waits` has ended. It then does the
rest, and the entry in `last` has the files and no `waits`.

A recorder that ended well with exit status 0 leaves `NAME-A.pcapng`; after any other end the name is
`NAME-A.pcapng.failed`. The text in `failed` says how it ended:

| Text | The recorder |
|---|---|
| `the recorder refused: CAUSE` | ended with status 2; in a `start` with the port before it |
| `the recorder stopped: CAUSE` | ended with status 1 |
| `the recorder ended with exit status 101: ...`, `... with signal 9: ...` | ended in another way, or with status 0 unasked; its last lines follow |
| `the recorder ended well, but its file has no end: ...` | ended with status 0, so the name is without `.failed`, but the last block of its file is missing |

[capture-recorder.md](capture-recorder.md#when-it-refuses-or-aborts) explains the causes.

### `files`, `fetch`, `delete`

```text
{"cmd":"files"}
{"ev":"files","files":[{"name":"20261211T101500Z-es-1-A.pcapng","size":1300000}]}
{"cmd":"fetch","file":"20261211T101500Z-es-1-A.pcapng"}
{"ev":"data","size":1300000}
<exactly size raw bytes>
{"ev":"done","sha256":"<64 lowercase hex digits>"}
{"cmd":"delete","file":"20261211T101500Z-es-1-A.pcapng"}
{"ev":"deleted","file":"20261211T101500Z-es-1-A.pcapng"}
```

- They know the files in `captures/` of these names alone: `NAME-A.pcapng`, `NAME-B.pcapng`, both also with
  `.failed` after it, and `NAME.capture.json`. A name has only `A-Z a-z 0-9 _ . -`, does not start with `.` and has
  at most 255 bytes. Any other file there is not listed and not touched.
- The files of a running capture have hidden names, so no command reaches them.
- A file that is not there is refused with exactly `FILE: no such file`, one that another connection fetches or
  deletes with a text that begins with `FILE is in use`. Several clients may fetch a file at once.
- When a file cannot be read to its `size`, the agent closes the connection.
- None of the three looks at reservations.

### Reservations

```json
{"cmd":"reserve","end_systems":["es-1"],"who":"alice@laptop","why":"board test","resumable":true}
{"ev":"reserved","id":"5f3a91c2-1"}
{"cmd":"resume","id":"5f3a91c2-1"}
{"ev":"reserved","id":"5f3a91c2-1"}
{"cmd":"release","id":"5f3a91c2-1"}
{"ev":"released","id":"5f3a91c2-1"}
```

- **`reserve`** takes all the End Systems or none, and never waits. It is refused when one of them is reserved
  (`es-1 is reserved by WHO: WHY`), being captured, in `owed`, or unknown. `who` and `why` have 1 to 200 characters
  and no control character.
- **The end.** A reservation ends with `release`, which any connection may send, with its connection, with the
  agent, and after 60 s without a command on its connection. When it ends, the agent stops the captures that were
  started in it, as `stop` does.
- **Signs of life.** Every command of the connection that holds it counts, `hello` too. A command of another
  connection does not, not even with the id. A holder that fetches a long file on the same connection is silent
  meanwhile.
- **`resumable`** (absent: `false`): such a reservation does not end with its connection. It is lost, and its
  captures go on, until 60 s after the last command. `resume` moves it to the connection that asks, also when
  the old one is still open.
- **`id`** is no secret. It keeps clients apart that do not mean to disturb each other.

What `start` and `stop` do with the `reservation` they carry:

| | End System free | reserved, right id | reserved, no id or another |
|---|---|---|---|
| `start` without id | starts | - | refused, names the holder |
| `start` with id | refused: `the reservation ID has ended`, or `... does not hold es-1` | starts | refused, names the holder |
| `stop` | stops | stops | refused, names the holder |

## The agent on the host

`softes664-scope agent --config PATH` serves with this configuration file, by default
`/etc/softes664-scope/agent.toml`, which it reads once. `--check` only checks the file; `--recorder PATH` and
`--recorder-config PATH` name others for the check than those in the file.

| Key of `agent.toml` | Default | Meaning |
|---|---|---|
| `socket` | `/run/softes664-scope/agent.sock` | the socket to listen on |
| `data_dir` | `/var/lib/softes664-scope` | holds `captures/` |
| `recorder` | `/usr/local/bin/softes664-capture-agent` | the capture recorder |
| `recorder_config` | `/etc/softes664-scope/capture-recorder.conf` | the recorder's configuration file |
| `max_capture_mb` | `2000` | the maximum size of a capture whose `start` names none, in MB (10^6 bytes), a whole number from 1 on |
| `sysfs` | `/sys` | the root of `class/net/<port>`; another one is for tests and stands for cards made of files |
| `sender_run` | `/run/softes664-traffic-sender` | the folder in which the traffic sender marks the ports it sends on; another one is for tests |
| `[[port]]` | at least one | a capture port: `name`, `end_system`, `network` (`"A"` or `"B"`) |

Every path is absolute. Refused are an unknown key, a maximum size of another form, a port listed twice, two ports of
one End System on the same network, a `name` that is no interface name, and an `end_system` that does not match
`[A-Za-z0-9_-][A-Za-z0-9_.-]{0,39}`.

**Start.** The agent first looks whether the recorder can record on every port whose card is there: driver, line in
the recorder's configuration, rights, clock, packet steering. While something is wrong it looks again for 20 s,
then ends with exit status 2, as with a mistake in the file. Then it locks the data folder and the path of the
socket, so that no second agent takes either, waits up to 20 s for the recorders of a former agent to end, and
names what they left ("Files"). A failure in these steps gives exit status 1. The folder of the socket and
`data_dir` must exist. Both have to be on a local disk, since the locks are `flock`.

**Who may connect.** The socket has the mode 0660: its owner and its group. There is no other check.

**End.** At SIGTERM, SIGINT or SIGHUP the agent gives up a start in progress, stops the running captures one after
another as `stop` does, removes its socket and exits with 0. An agent that is killed does none of this: its
recorders are ended by their guards, and the cards stay at the speed of the capture and switched on.

### Files

Everything of a capture is in `<data_dir>/captures/`:

| Name | What |
|---|---|
| `.NAME-A.rec`, `.NAME-B.rec` | the recording while its recorder may still write it |
| `NAME-A.pcapng`, `NAME-B.pcapng`, with `.failed` or not | the recording after that, unchanged |
| `.NAME.capture.json.new` | the note while it is written |
| `NAME.capture.json` | the note |

- A file never takes the place of another. When a name is taken, the recording keeps its hidden one and `missing`
  says so. An empty recording is removed.
- Naming the recordings and writing the note have 2 s together. What takes longer on a stalled disk may still be
  done later.
- An agent that was killed leaves hidden recordings. The next one gives them the names with `.failed`, since nobody
  saw how the recorders ended, and says each on stderr. There is no note then, and no entry in `last`.
- The agent does not watch the free space.

### The recorder and its guard

- The agent starts each recorder as `softes664-scope agent-guard -- softes664-capture-agent --interface PORT
  --config FILE --output FILE --mode adapter`. The guard ends the recorder when the agent asks for it or has died:
  SIGINT, and after 15 s SIGKILL. It exits with the recorder's status.
- Guard and recorder hold the lock `<data_dir>/recorder-<port>.lock` as long as either runs. So a free lock means
  that nothing records on the port, however they ended. Nothing is renamed and no card is set before.
- The group of the agent may read these lock files (mode 0640), so that the traffic sender can look whether a port is
  recorded. The sender marks a port with the file `<sender_run>/sending-<port>`, from before its first change until
  everything of it is put back, and then looks at the lock. The agent takes the lock and then looks for the mark, so of
  two that begin at once at least one refuses. Without the file nobody sends.
- The recorder decides by itself how long it can record. The agent does not watch the link.
- The agent's stderr is its log, with every line of the recorders in it.

### The cards

- For a capture the agent sets each card to the speed of the `start`, full duplex, without auto-negotiation, and
  switches on one that is off. It needs `CAP_NET_ADMIN` for it. During the capture it touches no card.
- After every capture, also a failed one, each card gets the setting it had before, also one that something else
  has changed meanwhile, and one that was off is switched off.
- A card with a fixed speed and no link before the capture does not tell that speed. It is not put back, and only
  the log says so.
- What a card supports is read once, when the agent starts. A port whose card could not be read then is refused
  by `start` until the agent is started again.

### The port clocks

Each port stamps its frames with the clock of its card. For a capture of two ports the agent reads how far the two
clocks are apart; it never sets one. It reads them once every port has had a frame, since a port may set its clock
anew when its link comes up, and again after the recorders have ended, before the cards are put back.

- One reading takes the offset of each clock to the system clock (`PTP_SYS_OFFSET_EXTENDED`, the best of 25
  samples) and the first one again at the end, by which a step of the system clock meanwhile is noticed. The error
  goes into the note with the offsets. Where the driver or the kernel does not offer this, the clocks are read in
  turn, with an error several times larger; the log then says `fallback`.
- A clock that cannot be read, or a port without a frame, fails no capture. The note has no `clocks` then, and the
  log says why.
- A link that is lost and comes back after the first reading is not covered: the clock may jump then.

## The client

### Connecting

- `unix://`: the client connects to the socket.
- `ssh://`: the client starts one ssh, which forwards a private local socket to that of the agent (`ssh -N -L`), and
  ends it with the session. `BatchMode=yes`: ssh can ask nothing. What the login needs comes from the user's
  configuration, such as `ProxyJump`, `IdentityFile`, `Port` and `User`. `ssh -G` is asked first: a host with
  `localforward`, `remoteforward`, `dynamicforward` or `clearallforwardings yes` is refused.
- ssh asks a silent machine every 15 s whether it is there, for the dialog every 5 s, and ends after three questions
  without an answer. So a machine that falls silent is noticed after about 60 s, by the dialog after about 20 s.
  (Computed from the options of ssh; for the dialog a trial with a local ssh gave the same.)
- `SCOPE_SSH` names another program to run as ssh.

### A capture

`hello`, `list`, `reserve`, `start`, `status` once a second, `stop`, `release`, `fetch` of the note and of each
recording, `delete` of them.

- **The table** stays with the client. It reads the speed of the `start` from it, and writes it, with what the user
  typed, beside the recordings as soon as `started` has come. The pcaps of `--pcap` are made here from the
  recordings.
- **The reservation** is for `USER@HOST`, with `a capture` as the reason, or `a capture in the viewer`. It is
  released as soon as the capture has ended, before the first `fetch`. In a reservation that `reserve` holds
  (`SCOPE_RESERVATION`), `capture` sends that id and takes and releases nothing.
- **The end.** When `status` no longer lists the capture, it has ended without this client: its entry in `last` says
  how.
- **Which files.** The recordings are those of the result. When the agent no longer knows the result, they are those
  of that name in `files`. With `waits` the client asks `status` once a second, for 10 s at most, and fetches nothing
  when the recorder still runs then.
- **The copy.** Each file is written as `FILE.part`, its sha256 is checked, and it is renamed; no file is ever
  replaced. The agent's copies are deleted only when all are here. When a `fetch` fails, the client removes what
  it has copied and deletes nothing. When only a recording is no longer there, it takes the others and deletes
  nothing. A note that is not there holds up nothing: the agent could not write one.

### The dialog

Its reservation is resumable, and the dialog remembers the id and the name of its capture as long as the viewer
runs. When it connects again it sends `resume`:

- The reservation is still held and the capture runs: the dialog follows it. A Stop whose answer was lost is carried
  out now.
- The capture has ended: the dialog finds it by its name in `last` or `files` and copies it.
- It remembers nothing, but `status` lists a lost reservation with its own `USER@HOST` and reason: a viewer that
  was quit has left it. The dialog takes it up; when no capture runs in it any more, as after one that reached
  its maximum size, it releases the reservation and copies nothing.

It counts the 60 s down from the moment it sent the last command that was answered, so it never shows more time than
is left.

### `reserve` and `status`

- `reserve` holds the connection while its COMMAND runs, sends `status` every 10 s and gives COMMAND the id in
  `SCOPE_RESERVATION`. It does not ask for a resumable reservation.
- `status` prints a line for each capture, reservation and entry of `owed`, or `free`.

Their options and exit statuses are in [agent-service.md](agent-service.md#sharing-a-capture-machine).
