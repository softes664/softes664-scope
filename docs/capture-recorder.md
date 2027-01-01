<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# The capture recorder

`softes664-capture-agent` is a small Linux program without a window. It records the frames that
arrive on **one** network interface into one pcapng file, for the capture analyzer, `scope-analyze`
([analyzer.md](analyzer.md)). Beside the frames the file says which card stamped them and how exactly,
how many frames were lost on the way, and where the link was lost. When the program cannot vouch for
one of these, it gives no whole file and says why.

It is a program of its own, but you seldom start it by hand: the capture agent of the viewer
(`softes664-scope agent`, [agent-service.md](agent-service.md)) runs it for every capture, and
`softes664-scope capture` and the viewer bring you its file. This page tells what the recorder does,
what its configuration file and its messages mean, and how to run it without the agent.

**What is shown so far.** On real cards, in mode adapter and on Linux 7.0, the recorder recorded known
frames from an Intel I350, an I340 and an I210, at 10 and at 100 Mb/s: 59 recordings with 8.5 million
frames, the longest of 30 minutes. Every frame that was sent is in the files, byte for byte and in order.
On the I350 it also marked a lost link at the right frame, recorded beside a second recorder on another
port, and gave up or refused with the right cause in the cases tried on purpose. The rule by which a lost link gets its
mark has changed since then ([Limits](#limits)): on an I350 at 10 and at 100 Mb/s, on Linux 7.0, the present one put the mark
at the right place in 53 cuts by a relay, and in two more, under a load made on processors and disk, the recorder gave up.
Under the capture agent it was tried on two ports of an I350 at a time: known frames at 10 and at 100 Mb/s, every one in the
files, and a link cut before the stop. The agent also made captures of an End System with it, on an
I340. Not tried on a real card: other models, other kernels, 1 Gb/s, mode host. That the
recorder switches packet steering off, or refuses when it may not, was tested only against a simulated card.
Version 0.2.0 writes its [readings of the card's clock](#what-is-in-the-file) into the file. That was tried
on two ports of an I350, at 100 and at 10 Mb/s: every frame is in the files, and `scope-analyze` compared the
recordings of the two ports. On other cards the readings have not been tried.

The wait for the link at the start is newer than these recordings. It was tried on one I340 at 100 Mb/s: ten
captures, each begun just after the End System had been switched on and was sending. All ten files are
whole, without a dropped frame or a loss of the link. The trial on two ports of an I350 was made again
with it, at 100 and at 10 Mb/s, and every frame is in the files. There the link was still down in the wait
and came up after the recording had begun, seconds before the first frame. So no I350 has been tried with
an End System that sends while the recorder waits. Not tried with the wait: the I210, an I340 at 10 Mb/s.

- [Run by the capture agent](#run-by-the-capture-agent)
- [A recording for the capture analyzer](#a-recording-for-the-capture-analyzer)
- [What you need](#what-you-need)
- [Before a recording](#before-a-recording)
- [The configuration file](#the-configuration-file)
- [Record](#record)
- [How a run ends](#how-a-run-ends)
- [What it changes on the card](#what-it-changes-on-the-card)
- [What is in the file](#what-is-in-the-file)
- [Limits](#limits)
- [When it refuses or aborts](#when-it-refuses-or-aborts)

## Run by the capture agent

The agent starts one recorder for each port of a capture:

```
softes664-capture-agent --interface cap0 --config /etc/softes664-scope/capture-recorder.conf \
    --output /var/lib/softes664-scope/captures/.NAME-A.rec --mode adapter
```

- Before the first recorder starts, the agent sets the speed of the cards and switches them on. After the
  last one has ended, it puts both back. The settings that [the recorder changes](#what-it-changes-on-the-card)
  stay.
- It asks the recorder to end with SIGINT and gives it 15 s; then it kills it.
- While the recorder writes, the agent reads along in the file. It never writes to it.
- After the stop it gives the file its name, by the exit status alone: `NAME-A.pcapng` for 0,
  `NAME-A.pcapng.failed` for any other end. Should the last block of a file be missing although its
  recorder ended with 0, the name has no `.failed`, but `capture` says so and does not end
  with status 0. The file is copied to your computer unchanged, with a note of the agent beside it
  ([file-format.md](file-format.md#the-files-of-a-capture)).
- The user of the service needs the [rights below](#what-you-need); the example unit gives the two
  capabilities, a udev rule the clock ([agent-service.md](agent-service.md#4-the-clocks-of-the-ports)).
- The agent checks driver, configuration file and rights when it starts, and does not start when one of
  them would make the recorder refuse. What only the recorder can see, it refuses at the start of a capture.

## A recording for the capture analyzer

The analyzer, `scope-analyze`, judges a recording of network A or B against the configuration table;
[analyzer.md](analyzer.md) tells how to run it. With `--capture-a` and `--capture-b` it compares the recordings
of both networks from one `capture` with each other. For this both need the
[readings of the card's clock](#what-is-in-the-file), so a recorder of version 0.2.0 or later in mode adapter.
The analyzer is an aid for development. It is not a qualified tool, and its verdict is no evidence for a
certification.

It takes the stamps, the losses and the drops in the file as true. So the conditions of
[Before a recording](#before-a-recording) have to hold from the start of the recorder to its end. With the agent
that is:

- Reserve the whole machine, not only your End System, and run the script of your test in it:
  `softes664-scope reserve --all --why "recording" -- ./my-test.sh`. The script calls
  `softes664-scope capture ...`.
- Record networks A and B with one `capture`. Each has its own recorder and its own file, and the End
  System may send at any time, also at the start and at the stop.
- The script changes no setting of a port. The agent alone sets the cards and puts them back.
- `started` does not say that the link is up. If the script has to know from when on frames can arrive, it
  waits on the capture machine until `/sys/class/net/cap0/carrier` holds 1.
- Stop the capture first, and switch the End System off, or take its link away, only when `capture` has ended.
- Take an analyzer that knows the readings of the clock in the file of recorder 0.2.0: `scope-analyze` up to
  version 0.2.0 refuses such a file.
- Take only a file whose name does not end in `.failed`, from a `capture` that ended with status 0.
- Keep the files of the capture together, and what `capture` prints on stdout with them: it has the SHA-256
  of each file that it wrote; a table that lay there already has no line. The agent's note `NAME.capture.json` has that of the agent's configuration, and when the
  cards were set, each recorder started and ended, and the cards were put back. To show the rights the recorder had, read `/proc/PID/status` while it records; the process is
  named `softes664-captu`, since the system cuts the name.

How far the verdict can be trusted depends on the line of the card, too: see
[the figures that come with the program](#the-figures-that-come-with-the-program).

## What you need

- Linux on x86-64. Mode adapter needs Linux 6.12 or later, by what we know; with real cards it was tried
  on Linux 7.0 only. An older one cannot read the clock of the card in the way the recorder asks for.
- A PCI network card with the driver `igb` (Intel). Any other driver is refused, in both modes; for the
  reason see [Limits](#limits). `ethtool -i eth1` names the driver. The older cards 82575 and 82576
  cannot stamp every frame, so with them only mode host works.
- The program and its [configuration file](#the-configuration-file). Both are in the release archive for
  the capture machine, whose name ends in `linux-x86_64-musl.tar.gz`, as `softes664-capture-agent` and
  `capture-recorder.conf`; [agent-service.md](agent-service.md#1-the-programs) tells how to get and
  install them. You can also [build the program from source](../CONTRIBUTING.md#build-from-source).
- Rights. An ordinary user is enough when the program has two capabilities and the user may read the
  clock of the card:

  | Right | For |
  |---|---|
  | `CAP_NET_RAW` | to receive the frames |
  | `CAP_NET_ADMIN` | to change the settings of the card and to read its registers, in both modes |
  | read `/dev/ptpN` | to watch the clock of the card, in mode adapter only; `ethtool -T eth1` gives the number N |

  The capabilities can be given to the program file. A new build or a copy of the file needs them
  again:

  ```
  sudo setcap cap_net_raw,cap_net_admin+ep softes664-capture-agent
  ```

  Besides these, the recorder reads files that every user may read unless the system hides them, among
  them `/proc/sys/kernel/random/boot_id` when it may record in mode adapter.

  By default only root may read `/dev/ptpN`. [agent-service.md](agent-service.md#4-the-clocks-of-the-ports)
  shows a rule that gives a group the right to do so.

## Before a recording

When the agent runs the recorder, it does the first point itself. The others are yours in either case.

- **Switch the interface on**: `sudo ip link set eth1 up`. The recorder does not do this, and it does
  not set the speed of the link. The link itself may still be down at the start: the other side can
  be powered later.
- **Switch packet steering off**, if it is on. Only root can do that, so the recorder refuses when it
  finds a value other than 0 and has only the rights above. These files must hold 0 (a mask may have
  more zeros, as `00`):

  ```
  cat /sys/class/net/eth1/queues/rx-*/rps_cpus /sys/class/net/eth1/queues/rx-*/rps_flow_cnt
  echo 0 | sudo tee /sys/class/net/eth1/queues/rx-*/rps_cpus /sys/class/net/eth1/queues/rx-*/rps_flow_cnt
  ```

- **Keep the port quiet.** From the start to the end of the recorder:
  - no program of this computer sends on the interface: no IPv6, no LLDP;
  - nobody changes a setting of any network port of this computer (speed, ring, MTU, features), except
    what each recorder [changes on its own port](#what-it-changes-on-the-card). Do everything else before
    the first recorder starts: switch both interfaces on, switch packet steering off, set the link speed.
    What you want back as it was, put back after the last has ended;
  - nothing sets the clock of the card (`ptp4l`, `phc2sys`, `ts2phc`);
  - no other capture is started or stopped, one of the viewer's agent included. The one exception is a
    recorder on another port that records the other network of the same capture: each of the two may start
    and end at any moment. Where the viewer's agent runs,
    `softes664-scope reserve --all --why "recording" -- COMMAND` keeps others from it while COMMAND, the
    script with the recorder, runs. Start both recorders inside one such COMMAND: a second
    `reserve --all` is refused while the first one holds. If `reserve` says that the reservation is lost,
    COMMAND goes on, but others can start a capture again;
  - the port does not go to sleep: `/sys/class/net/eth1/device/power/control` holds `on`.

  Why: when the link is lost while a frame of this computer waits to be sent, or when a setting of the
  port is changed, the driver restarts the port and sets its clock anew. In mode adapter the recorder
  looks for this and aborts. It does not see everything: a small step of the clock after a changed setting
  stays unseen. In mode host it does not look for a restart at all. A change on another port does not
  restart this one, but the recorder may have to wait until it is made; if the link is lost during such a
  wait, the recording can abort.

## The configuration file

The file holds what was measured beforehand about each card model: how exact its time stamps are.
One line is for one card model and one mode; [lines for sending](#lines-for-sending) stand in the same
file. An example with **made-up values**; do not use them:

```
card=8086:1521 mode=adapter stamp_acc_ns=1234 timebase_ppb=12345 evidence=EXAMPLE/not-measured
card=8086:1521 mode=host stamp_acc_ns=56789 timebase_ppb=12345 evidence=EXAMPLE/not-measured
```

| Field | Value |
|---|---|
| `card` | the PCI vendor and device id of the card, 4 lower case hex digits each |
| `mode` | `adapter`: the card stamps the frames; `host`: the kernel of this computer does |
| `stamp_acc_ns` | the accuracy of a stamp in ns, 0 to 1000000 |
| `timebase_ppb` | the largest rate error of the clock in parts per billion, 0 to 100000 |
| `evidence` | where the measurement is written down: 1 to 64 characters of `A-Z a-z 0-9 . _ : / -` |

The id of a card is in two files; `0x8086` and `0x1521` make `card=8086:1521`:

```
cat /sys/class/net/eth1/device/vendor /sys/class/net/eth1/device/device
```

The form is strict. The five fields stand in this order with exactly one space between them. Numbers
have no leading zero. Every line ends with a line feed, the last one too, and not with the line end
of Windows. There are no comments and no empty lines, and no card and mode come twice. The whole file
is checked, also the lines that the recording does not need.

The recorder copies the line of its card and mode into the capture, with the SHA-256 of the whole
file. It cannot tell whether the values are right. It uses only `timebase_ppb` itself, for the check
of the card's clock.

### Lines for sending

A line of another form says whether a card model can send a frame at a time given to it beforehand, by its
own clock. Also with made-up values:

```
card=8086:1533 send=launchtime evidence=EXAMPLE/not-tried
card=8086:1521 send=none evidence=EXAMPLE/not-tried
```

`send` is `launchtime` for a card that can and `none` for one that cannot; `card` and `evidence` have the
forms above. A card model has one such line at most. The recorder checks their form and does not use them:
to record with a card it needs a line with its `mode`.

A recorder before version 0.3.0 refuses a file with such a line. So install the new recorder before the
file; `tools/deploy-agent.sh` installs both.

### The figures that come with the program

[`packaging/capture-recorder.conf`](../packaging/capture-recorder.conf) has a line of mode adapter for each
of three models: Intel I350 (`8086:1521`), I340 (`8086:150e`) and I210 (`8086:1533`), and a line for sending
for the I210. The values were measured on one machine, on one day:

- `stamp_acc_ns` is the largest difference found between the stamp of a frame and the time at which it was
  sent. The errors of the sender, the cable and the readings of both clocks are in it; an error
  that the sending and the receiving card share cannot be seen. For the I350 and the
  I340 the largest one came at 10 Mb/s, about 24 us; at 100 Mb/s it was 3.3 us at most. For the I210 it
  was 1139 ns, less than the readings themselves may be off (up to 3957 ns): it shows that no larger
  error was found, not that the stamps are as exact as that.
- `timebase_ppb` is the largest difference in rate, over one hour, between the clock of the card and the
  system clock, which was kept by NTP.

The line for sending of the I210 rests on a trial with two such ports at 100 Mb/s: 100 frames back to back
and 5 minutes of regular traffic arrived whole and in order, the regular traffic at its times.

**They are the largest values measured, not bounds.** Nothing was added for safety, and another run, card or
temperature can give a larger one. `evidence=engineering/...` says so. An analyzer verdict that rests on
them is an aid for development, not a proof.

Another model needs a check of its own and a line of its own, also one with the same chip and another id.
[CONTRIBUTING.md](../CONTRIBUTING.md#checking-a-card-for-the-capture-recorder) tells how to make them.

## Record

```
softes664-capture-agent --interface IF --config FILE --output FILE [--mode adapter|host]
```

| Option | Meaning |
|---|---|
| `--interface` | the interface to record |
| `--config` | the configuration file |
| `--output` | the file to make. Its folder must be there, and nothing may exist at the path: the recorder never replaces a file |
| `--mode` | `adapter` or `host`; may be left out |

The options come in any order, each once, the value as the next argument (`--mode=host` is refused).
There are no others: no filter, no duration, no `--help` and no `--version`. Every line the program
prints begins with its name and version.

**The mode.** With `--mode adapter` the recorder refuses when the card grants no stamps. With
`--mode host` it leaves the stamps of the card alone. **Without `--mode`** it asks for the stamps of
the card, and when they are not granted it goes on in mode host, provided the configuration file has a
line for host. It prints nothing about that; the file says `mode=host` in its set-up line. So name the
mode when it matters.

**Start and stop.** Nothing is printed when the recording begins. The sign is the output file: it is
made empty, and it is no longer empty once the recording has begun. This holds only when nothing was at
the path before, so look first. It does not say that the link is up: before you send anything, wait until
`/sys/class/net/eth1/carrier` holds 1 ([why](#what-it-changes-on-the-card)). The recorder then runs until it
gets SIGTERM or SIGINT (Ctrl-C). It writes the frames that still wait, looks at the counters of the
card once more, at least a second later, and ends. In mode adapter it goes on recording after the stop until
its last reading of the card's clock is 100 ms old, so the end comes up to about 0.1 s later. A frame that
arrives at the moment of the stop or in this time may be in the file or not; what sends to the port need not stop for it. For a stop that comes while the recorder
is still starting, see [How a run ends](#how-a-run-ends).

**The recording begins 1 to 4 seconds after the start.** The recorder first checks, then makes its
settings, then waits for the link to settle, and only then makes the output file and begins to record:

- With the link up it waits 1 second. When the link comes later, it waits until the link has been up for
  1 second. A link that goes away in this second begins it anew.
- Without a link it goes on after 3 seconds, and it never waits longer than 4 seconds in all. A link that is
  not there is no error: the recording begins without it.
- A frame that arrives in this time is not recorded, and what the card counts in it is not in the numbers of
  the file.

Why: the setting of the card before a capture takes the link away for up to about 2 seconds. When it comes
back, a card can give the first frame no time stamp, which would end the recording, and count disturbances
that have nothing to do with the recording.

**Leave the link up until the program has ended.** Without the link the card does not give its
counters, and the recording ends as an abort.

A run from a bash script:

```
[ ! -e run1.pcapng ] || { echo "run1.pcapng exists already" >&2; exit 2; }
softes664-capture-agent --interface eth1 --config recorder.conf --output run1.pcapng --mode adapter &
recorder=$!
# The recording has begun when the file is no longer empty.
until [ -s run1.pcapng ]; do
    kill -0 "$recorder" 2>/dev/null || { wait "$recorder"; exit; }
    sleep 0.1
done
# If this script sends something itself, wait here until /sys/class/net/eth1/carrier holds 1.
sleep 60                         # or whatever is to be recorded
kill -TERM "$recorder"
wait "$recorder"                 # 0: the file is whole
```

## How a run ends

| End | Exit status | Standard error | Output file |
|---|---|---|---|
| Recorded: the stop came and everything was written | 0 | nothing | whole |
| Aborted: something went wrong during the recording | 1 | one line, `...: aborted: CAUSE` | the frames so far; not whole |
| Refused: nothing was recorded | 2 | one line, `...: refused: CAUSE` | none (if the empty file cannot be removed, the line says so); a file that was there before is unchanged |

**Exit status 0 alone says that the file is whole.** Do not judge by the file itself. After an abort it
normally lacks its last block, the statistics with the counts, and it may end inside a block or with a reading
of the clock, which is a statistics block without counts; other tools can often still read the frames before
that.

**A stop while the recorder starts** is a refusal. One that comes in the last moment before the recording
ends the recording at once instead. With the link up that gives a whole file, mostly without a frame, and
exit status 0. Without the link it is an abort, and the recorder's own change of a setting can take the
link away for some seconds. A signal in the very first moment of the process, before it watches for one,
may end it without a line and without a file.

Any other signal ends the program at once, without its line and without the statistics. Closing the
terminal sends one (SIGHUP); `kill -9` is another. The file then stays as far as it was written.

The recorder never removes or replaces the file of an earlier run, also not an aborted one: the next
recording needs another path.

Standard output stays empty.

## What it changes on the card

The recorder reads these settings and changes only those that differ. Only the stamps are set each time:

| Setting | Made | To see it |
|---|---|---|
| Receive queues | 1 | `ethtool -l eth1` |
| GRO, LRO | off | `ethtool -k eth1`: `generic-receive-offload`, `large-receive-offload` |
| VLAN stripping | off; the driver switches VLAN insertion off with it | `ethtool -k eth1`: `rx-vlan-offload`, `tx-vlan-offload` |
| Delivery of the FCS and of damaged frames | off | `ethtool -k eth1`: `rx-fcs`, `rx-all` |
| Packet steering | 0 in every receive queue | the files `rps_cpus` and `rps_flow_cnt` above; only root can change them |
| Hardware stamps of received frames | for all frames; not with `--mode host` | `hwstamp_ctl -i eth1` |

**These changes stay after the recording.** The recorder puts nothing back, whichever way it ends. A
refusal can leave them too: they are made before the last checks. If the old values matter, note them
before the first recorder starts and set them again after the last has ended.

A change of the number of queues or of `rx-all` restarts the port: the driver sets the clock of the card
anew, and the link goes away. The recorder [waits up to 4 seconds for it](#record), but it may still be away
when the recording begins. Before you send anything, wait until `/sys/class/net/eth1/carrier` holds 1.

Promiscuous mode is different: it lasts only as long as the program runs.

## What is in the file

A standard pcapng file with one interface and stamps in ns. It gives the snap length as 0, "no limit";
some programs do not take that, among them those with Apple's libpcap 1.10.1, which reject every frame.
`softes664-scope capture --pcap` gives a file for those. The recorder's file holds:

- **The program, system and card** (`shb_userappl`, `shb_os`, `if_name`, `if_hardware`): name and version
  of the recorder, the operating system, the kernel, the driver with its firmware, the interface and
  the PCI ids.
- **The set-up line**, the comment of the interface: `softes664-capture/1`, the line of the
  configuration file, `agent=` with the version of the recorder, `config_sha256=` with the SHA-256 of
  the configuration file.
- **Every frame** as it was on the wire, without its FCS and with its VLAN tag. Frames that this
  computer sends are not recorded. In mode adapter the stamps are those of the card's own clock, which
  need not show the time of day.
- **A mark at a lost link**: the first frame after it has the comment `softes664-link/1 losses=N`, N being
  the losses since the frame before. A lost link does not end the recording.
- **The readings of the card's clock**, in mode adapter: one when the recording begins, then one about every
  250 ms, each a statistics block between the frames without a count. Its time is what the clock of the card
  showed. Its comment is
  `softes664-clock/1 before_ns=P after_ns=Q link=up boot=XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX`: the card's clock
  showed that time when the computer's own clock (`CLOCK_MONOTONIC_RAW`) was between P and Q, at most
  10000 ns apart. `link=down` says that the recorder found the link away at least once since the reading before.
  `boot` is the boot id of the computer. With them the stamps of two cards of one computer can be compared,
  though each card has a clock of its own. No frame that was stamped before a reading lies behind it, but for the
  error of the stamp ([why](#limits)).
- **The statistics**, the last block: `isb_ifdrop`, the frames the card dropped and the damaged ones it
  counted away from a loss of the link; `isb_osdrop`, frames dropped because the recorder was too slow; and
  the comment `softes664-link/1 losses=K damaged=D`: all losses of the link, and the damage the card counted
  around them. One damaged frame can count more than once, in `isb_ifdrop` as in D.

Dropped frames are no error of the run: the exit status is 0, and `isb_ifdrop`, `isb_osdrop` or both are
above 0.

The viewer opens such a file, with the other files of the capture that lie beside it, and shows the frames,
the lost links and the counts ([guide.md](guide.md#lost-links)). It does not show the set-up line.

## Limits

| What | Limit |
|---|---|
| Cards | in this version only those with the driver `igb`. The recorder has to know which counters of a driver hold the dropped and the damaged frames, when they are up to date, and what sets the clock of the card anew. It knows this of `igb` alone; with another driver it could miss lost frames without a word |
| Interfaces | one for each run. Two networks take two recorders, each with its own port and its own file |
| Frame | up to 1518 bytes without the FCS are recorded whole, a VLAN tag included; a frame that is cut aborts the recording |
| Buffer (B) | 67108864 bytes (64 MiB), 32768 frames of any size. At 100 Mb/s that covers a pause of the program of about 0.2 s with the smallest frames and 4 s with the largest; frames beyond it are dropped and counted. It cannot be changed |
| Pauses | the drops of the buffer have to be read at least every 60 s. When the computer holds the program up for longer, the recording aborts |
| Lost links | a loss gets its mark only where its place among the frames is certain, otherwise the recording aborts. When the recorder finds a loss, it looks a second time, first for waiting frames and then at the link. The place is certain when the link was lost exactly once, was away at both looks, and at most 200 ms passed from the look before the loss to the end of the second look at the count of losses. So a cut made on purpose has to last 1 s or more: a link that is back sooner can end the recording. A change of a setting of **another** port of the machine at the moment of a loss can hold the recorder up; within the 200 ms that does no harm. No recording on a real card has shown this rule yet |
| Short losses | two things are taken for granted, not measured: that a frame from before a loss can be taken by the second look, and that no frame from after the return comes within the 200 ms. A link that comes back sooner than that can break the second: its first frames can then lie before the mark, when they come before the driver shows the link, or when the link is lost again at the end of the second look |
| Output path | from the start of the recorder until it has ended, nobody may move, remove or replace its file (a rename to its name counts) or rename a folder above it. Other files in the folder do not matter. Exit status 0 speaks of the file the recorder made, not of another one put at its name since. The reasons: during the recording it writes on into its open file, wherever that is now, and does not look at the name; at a refusal it checks that the file at the name is its own and then removes it by the name, so a file put there between the two would be removed in its place; after a failed close it opens its file again by the name to take the statistics off |
| Length and size | none: the recorder does not stop by itself and does not watch the free space; a full disk aborts the recording |
| Clock of the card | in mode adapter, a step of more than 10 us plus the rate errors allowed (`timebase_ppb`, and 50000 ppb for the computer's own clock), rounded up to a whole ns, between two reads aborts; it is read every 250 ms |
| Place of a reading in the file | the recorder writes a reading behind all frames that it took up to 100 ms after it, and takes for granted that a frame can be taken at most 100 ms after its stamp. This is an assumption, not a measured bound. A frame that comes later can lie behind a reading that is younger than its stamp. When its stamp is more than `stamp_acc_ns` below the time of that reading, an analyzer that knows the readings refuses the file |
| Reading that clock | in mode adapter, one read in 500 ms has to take at most 10 us, which makes it exact to 5 us, or the recording aborts. After a pause of the program of more than 100 ms the 500 ms begin again. At the start and at the end up to 101 reads are tried for one |

## When it refuses or aborts

The line on standard error names the cause, for example:

```
softes664-capture-agent 0.3.0: refused: interface eth1 is not up
softes664-capture-agent 0.3.0: aborted: the carrier is absent at the end read
```

Some causes and what to do:

| Cause | What to do |
|---|---|
| `configuration file, line N: ...` | Correct that line; the form is above. A recorder before 0.3.0 says this of a [line for sending](#lines-for-sending) |
| `configuration file: no line of card C and mode M` | Measure this card in this mode and add its line. When it goes on with `(mode adapter is not granted: ...)`, the card granted no stamps |
| `mode adapter is requested, but the system grants mode host: ...` | The text after it says why; `Operation not permitted` is the missing `CAP_NET_ADMIN` |
| `set-up failed: packet socket: Operation not permitted ...` | The program lacks `CAP_NET_RAW` |
| `setting ... failed: ...` | The setting named could not be read or changed; for `rps_cpus` and `rps_flow_cnt` see [Before a recording](#before-a-recording) |
| `start read failed: open of the clock of the card "/dev/ptpN": Permission denied ...` | Give the user the right to read the clock |
| `start read failed: read of the clock of the card "/dev/ptpN": Invalid argument ...` | The kernel is probably too old for mode adapter; see [What you need](#what-you-need) |
| `... no sample within 10000 ns`, `the clock of the card could not be read closely for N ns` | The clock is read too slowly. A likely cause is the power saving of PCI Express; the end of [this section](agent-service.md#4-the-clocks-of-the-ports) says what to do |
| `reading the boot id of the system failed: ...` | The system hides `/proc/sys/kernel/random/boot_id` from the recorder, as `ProcSubset=pid` in a systemd unit does, or it gives no boot id. Mode adapter needs it |
| `another interface has its name`, `no interface has its name any more` | Nobody may rename or remove the port during a recording: record again |
| `interface ... has virtual functions (N)`, `an XDP program is attached to interface ...` | Remove them; the recorder does not |
| `output path ... exists already` | Name another file |
| `making the output file failed: ... Permission denied ...`, `... Read-only file system ...` | The user of the recorder may not make files in that folder, or its storage is read-only. This is found before any setting is changed; on a network storage it can also show only at the making of the file, after the changes |
| `making the output file failed: ... the path names a folder` | The path ends in `/`: add the name of the file |
| `the carrier is absent at the end read` | The link was down at the stop: keep it up until the program has ended |
| `the driver restarted the port (tx_timeout_count rose ...)`, `the clock of the card moved by ...` | Mode adapter only. The port was not quiet; see [Before a recording](#before-a-recording) |
| `a loss of the link was found ... too late to mark it` | More than 200 ms had passed since the look before. The computer held the program up when the link was lost: record again, with less load. Or other recorders or programs were changing their ports at that moment, as the start and the end of another capture do: record again, inside `softes664-scope reserve --all`. On a machine whose disk is kept busy by other programs a recorder can give up a recording at a cut; let nothing else run during a test |
| `N losses of the link were found at once, ...`, `the link was lost again while a loss was looked at, ...` | The link was lost more than once in a short time. Look at the cable and at the other end; a cut made on purpose has to last 1 s or more and must not be repeated sooner |
| `the link was back when its loss was found, ...` | The link was away for a moment only. Look at the cable and at the other end; a cut made on purpose has to last 1 s or more |
| `frame N has no time stamp of mode adapter` | Another program changed the stamps of the card during the recording, or the card itself gave this frame none, as an I340 can do with the first frame after its link came up: record again |
| `writing the output file failed: ...` | The disk is full or gave an error |
