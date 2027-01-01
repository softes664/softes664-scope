<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# The traffic sender

The **traffic sender** sends prepared traffic out of one or two network ports of the capture machine, each
frame at its time by the clock of the network card. With it you test how an End System receives: the files
hold what another End System would send on networks A and B, right or with faults put in on purpose.

You give it the files with `softes664-scope send`, on the capture machine itself. The work is done by a small
program of its own, `softes664-traffic-sender`, which runs only while somebody sends. It sets the ports, says
`ready`, sends when you tell it to, and puts everything back at the end, also when you or your script are gone.

**What is shown so far.** This version ran on one machine, on Linux 7.0 with two Intel I210 ports for A and B, at 10 and at
100 Mb/s. In 46 sendings, 29 of them with a link cut on purpose, another card (I350) recorded both networks, and the
[analyzer](analyzer.md) passed A, B and the two together every time:

- Every frame was recorded but those that a cut took, and each left within 2.5 us of its time. A fixed delay from the
  launch time to the time stamp of the recording card is taken off here, measured before: about 4.4 us at 100 Mb/s and
  43 us at 10 Mb/s.
- Each frame was with its card at least 396 ms before its time ([how](#how-it-sends-and-what-it-checks)).
- A link was cut for about 1.05 to 1.15 s. The other network lacked nothing. On the cut one the frames were missing from the
  loss until at most 0.6 s after the link was back, and none from before the cut came late.
- In a sending of 5 min the system time was made 50 ppm faster for a minute and then set 1 s ahead. The frames kept their times.
- After the sender or its caller was killed, all settings were as before.

Nothing else ran on the machine. A build shortly before this one was also tried beside a heavy load on processors and disk, in 13
cuts: the sender made no mistake that was seen, but in two of them the recorder gave up. Not tried: other cards and
kernels, a cut shorter than 1 s, more than 5 min. Only the version before it, which handed a frame to the card 2 ms before its
time, was tried with 256 of the shortest frames in a row, with pause frames from the other end and with a cut of 5 s.

The other times and numbers on this page are those of the design.

- [What you need](#what-you-need)
- [Install](#install)
- [The first sending](#the-first-sending)
- [In a script](#in-a-script)
- [How it sends, and what it checks](#how-it-sends-and-what-it-checks)
- [What `send` says](#what-send-says)
- [How it ends](#how-it-ends)
- [The record](#the-record)
- [What comes back when](#what-comes-back-when)
- [Limits](#limits)
- [When it does not work](#when-it-does-not-work)

The examples use `snd0` and `snd1` for the two ports you send on, for networks A and B.

## What you need

- The capture agent and its recorder on this machine, of the same version as the sender
  ([agent-service.md](agent-service.md)). The agent has run at least once.
- One or two ports on a card that can send a frame at a given time by its own clock. The recorder's
  configuration file says so with a line `card=... send=launchtime`
  ([its form](capture-recorder.md#lines-for-sending)); a card without one is refused. The file that comes with
  the program has such a line for the Intel I210 (`8086:1533`). This shows the lines:

  ```
  grep send= /etc/softes664-scope/capture-recorder.conf
  ```
- Ports that are used for nothing else, not for recording either, as [the capture ports](agent-service.md#6-quiet-ports): no network
  manager, and the card kept awake.
- Linux 6.12 or later, as for the agent: an older one cannot read the clock of a card beside the clock that the sender
  goes by. The program `tc`, and the kernel's queues `mqprio` and `etf` (modules `sch_mqprio` and `sch_etf`; some
  distributions have them in a package of extra modules).
- Traffic files, `*.traffic.pcapng`: one for each network, made for the speed of the links. The program `scope-traffic`
  makes them from a configuration table ([traffic-generator.md](traffic-generator.md)); the static archive holds it too.

## Install

The static archive for the capture machine holds the program, its two systemd units and the script that
installs them; [agent-service.md](agent-service.md#1-the-programs) tells how to get and unpack it. Install the
agent, the recorder and `capture-recorder.conf` of this archive first. Then, in the unpacked folder, name the
ports that may be sent on:

```
sudo ./install-traffic-sender.sh snd0 snd1
```

The script says what it installs and with which rights, and asks once before it changes anything (`--yes`: it
does not ask). It refuses a port whose card has no line `send=launchtime`, and one that has an address or a
route or belongs to a bridge, because that is a network of the machine itself.

**A port is either for sending or for the agent.** The script refuses a port that the agent's `agent.toml` names,
because the agent changes the settings of its ports too and puts them back only at the end of a capture. Do not add a
port of the sender to `agent.toml` later either.

- **A new version, or other ports**: run it again. It refuses while a sending runs, and when something of an earlier
  sending is still changed and cannot be put back. Install `softes664-scope` and the sender from the same archive: two
  that do not fit together refuse to send, and say so.
- **Remove it**: `sudo ./install-traffic-sender.sh --remove`. This ends a sending that runs, puts everything back
  and takes away all that was installed.

### What it may do

Every member of the group `softes664-scope`, who may also record, may send on these ports. Nobody else but root
can. The program runs as root, with few of the rights of root:

| Right | What for |
|---|---|
| root | the clock of a port, `/dev/ptpN`, belongs to root |
| `CAP_NET_ADMIN` | the settings and queues of the ports |
| `CAP_NET_RAW` | to send whole frames |
| `CAP_SYS_NICE`, `CAP_IPC_LOCK` | real-time priority, and memory that is not paged out |
| the group `softes664-scope` | to see from the agent's lock files whether a port is being recorded |

It has no right to touch the system time and leaves the time service alone. It sees no home folder, and writes files
only in `/run/softes664-traffic-sender` beside those of the kernel. `send` passes it the content of your files, never a
path. The agent and the recorder get none of these rights.

## The first sending

```
softes664-scope send --speed 100 \
    --file snd0 T-A.traffic.pcapng T-A.sent.txt \
    --file snd1 T-B.traffic.pcapng T-B.sent.txt
```

| Option | Meaning |
|---|---|
| `--speed` | the speed of the links in Mb/s, 10 or 100; that of the files |
| `--file PORT FILE RECORD` | sends FILE out of PORT and writes what was sent to the new file RECORD; once or twice, a network each |
| `--socket` | another socket than `/run/softes664-traffic-sender.socket` |

Then it goes so; you type `begin` and `end`:

```
ready
begin
begun
sent A frames=2240 sent=2240 least_ahead_us=398912
sent B frames=2240 sent=2240 least_ahead_us=399004
end
ended
```

1. `ready` comes when the ports are set, their links are there and their clocks run evenly, after about a minute at
   most.
2. Start your recordings now. A recording that sets the port at the other end of the cable cuts the link for some
   seconds. That is no fault: `begin` waits for links and clocks once more, 30 s at most.
3. `begin`. The first frame is due 0.4 s after `begun`, plus its time in the file.
4. The lines `sent` come 0.1 to 0.2 s after the last frame of both networks. It takes up to about 0.4 s when the sender has
   to look again at the count or the clock of a card, and about 2 s when one of them cannot be read.
5. End your recordings, and only then give `end`: putting the ports back cuts their links.

From another computer, with the files on the capture machine: `ssh capture-host softes664-scope send ...`.

## In a script

This script sends two files between two steps of your own. Its exit status is that of `send`.

```bash
#!/usr/bin/env bash
set -u

start_recording() { echo "start your recordings here, and wait until they run"; }
stop_recording() { echo "end your recordings here"; }

dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
mkfifo "$dir/in" "$dir/out"
softes664-scope send --speed 100 \
    --file snd0 T-A.traffic.pcapng T-A.sent.txt \
    --file snd1 T-B.traffic.pcapng T-B.sent.txt <"$dir/in" >"$dir/out" &
send=$!
exec 3>"$dir/in" 4<"$dir/out"

# say WORD: gives it to `send`. In a shell of its own, which alone ends when `send` is gone.
say() { (echo "$1" >&3) 2>/dev/null; }
# heard START: shows what `send` says, up to the line that begins with START. Fails when it ends before.
heard() {
    local line
    while read -r line <&4; do
        echo "$line"
        [[ $line != "$1"* ]] || return 0
    done
    return 1
}

if heard ready; then
    # 3>&- 4<&-: a recorder that kept the input open would keep the sending alive without this script.
    start_recording 3>&- 4<&-
    say begin
    heard "sent A" && heard "sent B"
    stop_recording 3>&- 4<&-
    say end
fi
exec 3>&-
cat <&4
wait "$send"
```

When the script ends early or is killed, the input of `send` ends, and with it the sending.

## How it sends, and what it checks

A card such as the I210 waits for the time of a frame by itself, by its own clock. The sender hands each frame to the
card **0.4 s before its time**, or as soon as the card has room for it: 1900 frames of a network wait there at most. So
the program, or whatever else runs on the machine, can be held up for some tenths of a second before a frame is late.

On a machine that sends and records, the thread that sends runs on the last processor core alone, and the capture agent
starts its recorders on the others. There is nothing to set. On a machine with one core both run anywhere.

The times of the files count by the raw clock of the machine (`CLOCK_MONOTONIC_RAW`), for both networks from one moment
on. Nobody sets this clock and nothing corrects it: what the system time does, and whoever sets it, does not matter.
The sender reads the clock of each card against it ten times a second, and tells the card the time of a frame in the
card's own time.

Without a look at the End System it checks three things in every sending:

| What | How | When it is not right |
|---|---|---|
| Each frame was with its card in time | the clock is read after each hand-over: at least 1 ms has to be left | `late` |
| As many frames have left the card as were handed over | the count of the card is read ten times a second, and once more after the last frame | `count` |
| The times given to the card were right | the clock of the card is within 20 us of what was reckoned, at every look, the last one after the last frame | `clock` |

**What these checks do not see**: a card that holds a frame back that it had in time. It would send it late without a
word. The [analyzer](analyzer.md) finds it in a recording. More of this is in [Limits](#limits).

## What `send` says

On its standard output:

| Line | Meaning |
|---|---|
| `ready` | the ports are set; it waits for `begin` |
| `begun` | the frames go out from now on |
| `sent A ...` | network A is through, see below |
| `ended` | the sending is over and everything is put back |
| `ended not put back: ...` | the same, but this was not put back |

What went wrong stands in words on standard error. On its input `send` takes `begin` and `end`; another line is said
to be ignored, and so is a `begin` before `ready` or a second one.

A line `sent` for each network, here right, then after a lost link, and with a count that could not be read:

```
sent A frames=2240 sent=2240 least_ahead_us=398912
sent B frames=2240 sent=1693 least_ahead_us=398847 fault=link first=1120 again=1467
sent B frames=2240 sent=unknown least_ahead_us=398847 fault=count
```

The fields always stand in this order:

| Field | Meaning |
|---|---|
| `frames` | the frames of the file |
| `sent` | how many the card has counted; `unknown` when its count could not be read within 2 s after the last frame. After a lost link it is not exact, see below |
| `least_ahead_us` | the least time in us, rounded down, by which a frame was with the card before its time. Below 0 when one was handed over after its time, and `none` when none was handed over. A frame that was not handed over does not count |
| `fault` | all causes, separated by commas; missing when all was right |
| `first` | the number in the file, from 1, of the first frame that was not handed over, or too late; missing without one |
| `again` | the number of the first frame that was handed over after a lost link was back; missing when there is not just this one gap, see below |

The causes:

| `fault=` | Cause | Networks |
|---|---|---|
| `link` | the link was lost, however briefly | the one |
| `late` | a frame was not with the card 1 ms before its time. Either it was handed over too late, and the card may have sent it at a wrong time, or it was not sent at all | the one |
| `count` | the card counted another number of frames than it was given, or its count could not be read | the one |
| `clock` | the clock of the port was more than 20 us off what was reckoned, or could not be read for 1 s while the link was there, or within 2 s after the last frame | the one |
| `stopped` | the sending was ended before its last frame | both |

### A lost link

A lost link does not end the sending. The other network goes on. The port gets no frame until its link is back and its
clock was read again after that; the frames in between are left out. After a cut of 1 s or more the first frame is one that
is due 0.5 to 0.7 s after the return of the link; after a shorter cut it can take up to about 1.5 s. Each look at which a
busy machine cannot read the clock closely enough adds 0.1 s.

When you cut a link on purpose, expect `fault=link` on this network, no other word, and exit status 1. `late`, `count` or
`clock` beside `link` means that something else was wrong, outside the time of the cut (`count` also when the count had
not been read for 0.5 s before the loss, see `sent=` below). When the time of a frame came while the sender was held up,
and the link was lost at about the same time, nobody can tell which of the two it was: then `late` is told, and `again=` is
missing. A frame that the driver dropped in the last 0.3 s before the loss has no word of its own: only the recording
shows it.

What the fields say then:

- **`first=F` does not say that all frames before F were sent.** It is the first one that was not handed over. The
  frames that waited in the card when the link went are thrown away with it, by the driver and once more by the sender,
  so that none of them goes out after the cut. These are frames of up to 0.5 s before F.
- **`again=R`** is there only in the plain case: one lost link, the frames F to R-1 left out for it, and all others handed
  over in time. When it is missing, look at the recording. Both `first` and `again` are missing when no frame was left
  out: the link was lost in a pause of the traffic, or in the last 0.4 s.
- **`sent=` is too low** by the frames that went out between the last look at the count and the loss, 0.1 s of them as
  a rule. When that look is more than 0.5 s before the loss, `count` is told too. It can also be a few
  frames too high, mostly at 10 Mb/s: until the loss is noticed, the card sends and counts frames that no longer
  arrive. How many frames arrived is in the recording.

## How it ends

| Exit status | Meaning |
|---|---|
| 0 | every frame was with its card at least 1 ms before its time, the card counted as many as it was given, its clock was right within 20 us, everything is put back |
| 1 | frames were sent, or may have been, and something was not right: a `fault=`, a record that could not be written, or a connection to the sender that was lost after `begin` |
| 2 | no frame was sent; the reason stands on standard error |
| 3 | all was sent and right, but something was not put back; the line `ended` names it |

With 1 and 2 something may not have been put back either: then the line `ended`, or the reason on standard error, says
`not put back:` and what. A connection that was lost tells nothing of it. [What comes back when](#what-comes-back-when)
has what to do.

You can end the sending at any time: with `end`, by ending the input (Ctrl-D), with Ctrl-C or by killing `send`. After
`end` or Ctrl-D you get the lines `sent` and `ended`; after Ctrl-C `send` is gone at once, and the sender puts
everything back without it. An `end` given before `ready`, while the sender waits for the link of a port, is heeded when
that wait is over: some tens of seconds at most.

An end in the middle is quick, but not at once: what the card has already goes out, up to 0.4 s of traffic, and is
counted. The lines `sent` come right after that. Only when the sender itself is killed are the ports switched off at
once, and what waits in the cards is gone.

When nothing comes from you for 10 minutes after `ready` or after `sent`, the sending ends by itself, so that a
forgotten one does not keep the ports from the others. After `sent` its result stands.

## The record

`send` writes RECORD as soon as the lines `sent` are there. It is one line:

```
softes664-sent/2 network=A file_sha256=<64 hex digits> frames=2240 sent=2240 least_ahead_us=398912 begin_raw_ns=86407100000000 fault=none
```

and for a network whose link was lost:

```
softes664-sent/2 network=B file_sha256=<64 hex digits> frames=2240 sent=1693 least_ahead_us=398847 begin_raw_ns=86407100000000 fault=link first=1120 again=1467
```

The fields always stand in this order. `file_sha256` is the SHA-256 of the traffic file. `begin_raw_ns` is the time 0 of
the files by the raw clock of the machine, in ns, the same for both networks. The others are those of
[the line `sent`](#what-send-says), but `fault` is always there: `none` when all was right on this network. The number
behind `softes664-sent/` is that of the form; form 1, of an earlier version, had neither the faults nor the begin.

A recording that the capture agent makes on the same machine holds readings of the same raw clock beside the clock of
the recording card. So each recorded frame can be compared with its own time: `begin_raw_ns` plus its time in the file.

The record is written after a fault too, so look at `fault`. A file that is there already is never replaced: `send`
refuses at the start.

There is no record after status 2, after a connection that was lost before the result, and for a network with
`sent=unknown`; `send` says the last on standard error and still writes the record of the other network. An `end` right
after `begun` gives one with few frames behind `sent=`, or 0, and `fault=stopped`.

## What comes back when

A sending fixes the speed of the ports, switches pause frames and energy saving (EEE) off, gives their cards all the
room they have for waiting frames (a transmit ring of 4096 on the I210), and gives the ports queues that let nothing
out: the frames of the files go past them. A port with a single transmit queue gets all that its card has. Each change
is noted in `/run/softes664-traffic-sender` before it is made.

| What happens | What puts everything back |
|---|---|
| `end`, a refusal, a fault, the end of `send` or of its ssh connection, a stop of the service | the sender itself |
| the sender is killed | systemd, which then runs `softes664-traffic-sender put-back` |
| that does not succeed | the next `send` tries again first; or you do: `sudo softes664-traffic-sender put-back` |
| the machine is restarted or loses its power | the restart itself: none of the changes outlives it |

The system time and the time service are not touched. The clocks of the ports are read and not set by the sender. But
the driver sets the clock of a card to the system time, and forgets its rate, whenever it restarts the card, which
happens a few times in a sending. The rate is put back.

The agent and the sender have ports of their own ([Install](#install)). If a port of the sender gets into `agent.toml`
all the same, the agent does not record on it while it is sent on or not put back yet, and the sender refuses it while a
recorder may run on it. That does not cover the time in which the agent has still to put its settings back. The agent may
be restarted during a sending.
The reservations of the agent do not know the sender: agree with the others who use the End System.

## Limits

- One sending at a time, 10 and 100 Mb/s, one or two ports.
- Both files are held in memory: 2 GiB together at most. At a full 100 Mb/s that is 12.6 MB for each second and network.
- Frames of 60 to 1514 bytes, without their checksum (FCS).
- The times of the files go by the oscillator of the machine, which is usually right to some 10 ppm. One that is more
  than about 100 ppm off, which is what an End System is allowed, sends everything too fast or too slowly, and the
  sender cannot see that. The [analyzer](analyzer.md) finds it in the recording.
- **The densest traffic.** At most 1900 frames of a network wait in its card. So in dense traffic a frame gets there
  later than 0.4 s before its time: when the one 1900 places before it has left. A file in which this leaves less than
  62 ms for a frame is refused before anything is changed. That is more than about 30 600 frames a second on one
  network. A short row may be denser, such as 256 of the shortest frames without a gap.
- Whatever holds the program up for longer than a frame is ahead makes it late: 0.4 s, down to 62 ms in the densest
  traffic. `send` says `fault=late`. `least_ahead_us` tells how much was left at the worst moment.
- When a link is back within about 0.3 s, a frame from before the cut can still go out after it, late by the length of
  the cut, and the first frames after it can go at a wrong time. `fault=link` is told, nothing more. Cut a link for a
  second or longer when you count frames.
- **A listener on the sending port does not see the frames**: `tcpdump` and the like are shown nothing of them, because
  the frames go past the queues of the kernel. Record at the other end of the cable.
- Beside a card that holds a frame back, the checks do not see: a clock of a card that somebody moves and moves back
  within 0.1 s; and a frame that the driver has dropped without a word, when another program puts one of its own into
  the same card on purpose, past the queues.
- A recorder that you start by hand, not through the agent, is seen when it runs before `send`. One that starts later
  is not kept out.
- The ports go by their names: do not rename one, or give its name to another, while a sending runs.
- Some ports are shared with the management controller of the mainboard (BMC). Frames that it sends there do not pass the
  kernel and go out between those of the file. They too are seen only in the recording.

## When it does not work

`send` says what it is on standard error. With status 2 the line begins with `no frame was sent:`. The log of the
sender has more: `journalctl -u 'softes664-traffic-sender@*'`. After `late` or `count` it names the first frame that
was not in time and why, or the count that was found and the one that would have been right.

| Message | What to do |
|---|---|
| `there is no traffic sender on this machine: ...` | [Install](#install) it. If it is, `systemctl status softes664-traffic-sender.socket` tells why it does not listen |
| `you may not use the traffic sender: ...` | Become a member of the group `softes664-scope` ([how](agent-service.md#2-the-user-and-the-group)), then log in again |
| `another sending is under way ...` | Wait for its end. A `send` right after another one may hear this too, while the former one is still being ended: try again after a moment. When it stays, look at the log |
| `the traffic sender said nothing for 20 s` | Look at the log |
| `the traffic sender, version ..., speaks protocol ..., and this program ...: install both of one version` | One of the two is older than the other. Install `softes664-scope` and the sender from one archive |
| `...: exists` | The record is there already. Give another name, or move it away |
| `port snd0: the sender is not installed for it, only for ...` | Name another port, or run the install script again with this one |
| `port snd0: the configuration file has no line for sending with the card ...` | See "[What you need](#what-you-need)". `... cannot send at given times` says the same of a card that was found unable |
| `port snd0: its card may be put to sleep: ...` | `echo on \| sudo tee /sys/class/net/snd0/device/power/control` |
| `port snd0: the capture agent may be recording on it` | Wait for the end of the capture |
| `port snd0: look at the lock ...` or `look into ...` | The sender cannot see whether the agent records there. Restart the agent, once it is of the same version: `sudo systemctl restart softes664-scope-agent`. After a change of `data_dir` run the install script again |
| `port snd0: another program takes every frame on it` | End the program that records on this port or on all ports, for example `tcpdump` |
| `port snd0: somebody has set a qdisc on it: ...` | Remove it, if it is yours: `sudo tc qdisc del dev snd0 root` |
| `port snd0: its speed is fixed and cannot be read without a link ...` | Connect the cable and switch the other end on |
| `port snd0: it is switched off, and its fixed speed ...` | Switch it on: `sudo ip link set snd0 up` |
| `port snd0: it has no link at 100 Mb/s, full duplex` | The same. The other end has to be set to this speed too |
| `port snd0: tc qdisc ...` | The queues of a port could not be read or set. `no /usr/sbin/tc and no /usr/bin/tc` at the end: install `tc` (package `iproute2` on Debian and its like). Else the kernel may lack the queues: `sudo modprobe -a sch_mqprio sch_etf` says nothing when they are there. When it fails, install the package with the extra modules of your kernel |
| `port snd0: its card has ... transmit queues at most, and 2 are needed` | The card cannot be used |
| `port snd0: it did not take a setting: ...` | The driver of the card has left out this setting without an error. The card cannot be used so |
| `configuration file, line ...: ...` | Put this line of `/etc/softes664-scope/capture-recorder.conf` right ([its form](capture-recorder.md#the-configuration-file)) |
| `the clocks of the ports did not run evenly within 30 s` | Something else sets or steers the clocks of the ports: end `ptp4l` or `phc2sys`. Or the machine is so busy that they could not be read closely enough: try again |
| `... the kernel does not read it beside CLOCK_MONOTONIC_RAW ...` | The kernel is too old: Linux 6.12 or later is needed |
| `port snd0: names of the statistics: ...` | The driver of this card does not tell how many frames it has sent, so nobody could say whether a sending was right. The card cannot be used |
| `the file for port snd0 is too dense: ...` | Its frames follow each other too closely around the one that is named ([Limits](#limits)). Make a file with more time between them |
| `the file for port snd0 is no traffic file: ...`, `the file for port snd0 is for ... Mb/s ...`, `the two files do not belong together: ...` | Take the two files of one run, made for the speed that you give |
| `the settings of an earlier sending cannot be put back: ...` | Put right what it names, then `sudo softes664-traffic-sender put-back`; or restart the machine |
| `nothing was said for 10 min after ready` | Give `begin` within this time |

When the agent refuses a capture with `traffic is being sent on port snd0, or was and is not put back yet` and nobody
sends, run `sudo softes664-traffic-sender put-back`. It says what is in the way.
