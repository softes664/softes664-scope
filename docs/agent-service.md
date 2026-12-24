<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# The capture agent as a service

This page takes you from a Linux machine with capture ports to the first capture. It needs no
knowledge of the rest of the project.

The **agent** is the part of softes664-scope that records frames. It runs all the time on the
machine whose network ports are cabled to the End System, the **capture machine**. You ask it for a
capture from the viewer or from the command line, on the same machine or on your own computer
through ssh. It opens no network port of its own.

The commands below use these names:

| Name | What it is |
|---|---|
| `cap0`, `cap1` | the two capture ports, cabled to networks A and B of the End System |
| `es-1` | the name you give the End System |
| `alice` | a person who may use the agent, by the login name on the capture machine |
| `capture-host` | the capture machine, as ssh knows it |

## What you need

- A Linux machine with systemd and an ssh server (x86_64 for the ready-made program).
- One or two Ethernet ports that are used for nothing else. Their cards must stamp every received
  frame with their own clock: see "The cards" below.
- `tcpdump`, from the distribution. The agent runs it to record.
- The configuration table the End System runs, a file of format version 5. A capture runs at its
  speed. Without a table, give the speed instead (`capture --speed 100`): the viewer then shows the
  frames without their schedule.

If a network manager runs on the machine, tell it to leave the capture ports alone. Otherwise it may
send requests of its own to the End System, or change the settings of the card.

### The cards

The viewer judges each frame by the time the card gave it, so a capture is worth as much as the time
stamps of the card. To check a port, run `tcpdump -J -i cap0`: the list must hold `adapter_unsynced`.
The agent refuses to capture on a port without it.

That a card offers these stamps is not enough. This is how those of some cards were in captures:

| Card | Receive stamps |
|---|---|
| Intel I340 | good at 10 and 100 Mb/s |
| Intel I350, Intel I210 | good at 100 Mb/s |
| Intel I225-V (the one card tried) | unusable, although it reports them; the cause is not known |
| Intel 82574L | unusable: frames close together go without a stamp or get a wrong one |

The 82574L has one pair of registers for the receive time stamp, so it holds that of one frame at a
time (Intel 82574 datasheet, revision 3.4, sections 10.2.9.1 to 10.2.9.3).

Check any other card with a capture first: record an End System that keeps its schedule, with its
table, and look at the summary and the warnings. The residual spread should be far below the allowed
jitter (in the sample captures of `tests/data` it is below 2 us), and no frame should be late.

## Install

### 1. The program

Take the static Linux build, the archive that ends with `linux-x86_64-musl.tar.gz`, from the Releases page
(<https://github.com/softes664/softes664-scope/releases>; it has no viewer and needs no libraries) or
build it ([CONTRIBUTING.md](../CONTRIBUTING.md#build-from-source)). Then, on the capture machine:

```
sudo install -m 755 softes664-scope /usr/local/bin/
softes664-scope --version
```

### 2. The user and the group

The agent runs as a user of its own, not as root. The group of the same name decides who may use
the agent.

```
sudo useradd --system --user-group --no-create-home --home-dir /var/lib/softes664-scope \
    --shell /usr/sbin/nologin softes664-scope
sudo usermod -aG softes664-scope alice
```

Run the second command for each person. A new group counts from the next login, so log out and in
again; `id` then lists `softes664-scope`.

The agent lets everybody in this group start captures, reserve End Systems, and copy or delete any
finished capture. A capture made with `softes664-scope capture` or in the viewer can be stopped only by
whoever started it ("Sharing a capture machine"). This keeps people from disturbing each other by
accident; it is no protection against somebody who means harm, as the agent does not ask who it is.
Nobody outside the group, apart from root, can reach it.

The program in `/usr/local/bin` is on the PATH of every user. So on the capture machine itself every
member of the group can run `softes664-scope capture`, `reserve` and `status`; the last two find the
agent at `unix:///run/softes664-scope/agent.sock` without an address.

### 3. The configuration

Copy the example [`packaging/agent.toml`](../packaging/agent.toml) of this repository (the release
archives do not hold it) and edit the copy:

```
sudo install -d -m 755 /etc/softes664-scope
sudo install -m 644 agent.toml /etc/softes664-scope/
```

It says which port is cabled to what, one `[[port]]` for each:

```toml
[[port]]
name = "cap0"
end_system = "es-1"
network = "A"

[[port]]
name = "cap1"
end_system = "es-1"
network = "B"
```

- `name`: the network interface, as `ip link` shows it.
- `end_system`: a name of your choice. It becomes part of the file names, so it holds only letters,
  digits, `_`, `.` and `-`, at most 40 of them, and does not begin with a `.`.
- `network`: `"A"` or `"B"`.

An End System has one or two ports, at most one for each network. One agent can serve several End
Systems and captures them at the same time, one capture for each.

The other keys may be left out:

| Key | Without it | What it is |
|---|---|---|
| `socket` | `/run/softes664-scope/agent.sock` | where the agent listens. Use no `:` in this path, and no `%`, `$` or `\` if the agent is reached through ssh: `--check` accepts them, but no address can name such a path |
| `data_dir` | `/var/lib/softes664-scope` | the folder of the captures and of its own tables |
| `table_roots` | none | more folders with configuration tables (see "Configuration tables") |
| `tcpdump` | `/usr/bin/tcpdump` | the tcpdump to run. `command -v tcpdump` shows where yours is |

Every path is absolute. The file names no speed: a capture runs at the speed in the configuration
table, or at the one given with `--speed`.

Check the file. This starts nothing:

```
softes664-scope agent --check
```

It prints one line for each port, here `cap0  es-1  A` and `cap1  es-1  B`. A file with a mistake
gives the reason and exit code 2. To check a file that is somewhere else, add `--config FILE`.

The agent reads the file only when it starts. After a change, restart it:
`sudo systemctl restart softes664-scope-agent`.

### 4. The service

Copy the example unit
[`packaging/softes664-scope-agent.service`](../packaging/softes664-scope-agent.service), then
enable and start it:

```
sudo install -m 644 softes664-scope-agent.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now softes664-scope-agent
systemctl status softes664-scope-agent
```

The status shows `active (running)`, and the log ends with
`agent: serving on /run/softes664-scope/agent.sock`. If not, see "When it does not start".

What the unit gives the agent, and why:

| Line of the unit | Why |
|---|---|
| `User=`, `Group=` | the agent is not root, and its socket belongs to the group |
| `CAP_NET_RAW` | to record the frames of a port |
| `CAP_NET_ADMIN` | to set the speed of a card, to switch it on and off, and to turn on its hardware time stamps |
| `RuntimeDirectory=`, `RuntimeDirectoryMode=` | makes `/run/softes664-scope` for the socket, closed to everybody outside the group |
| `StateDirectory=` | makes `/var/lib/softes664-scope` for the captures |
| `KillMode=mixed`, `TimeoutStopSec=180` | at a stop, the agent itself ends its tcpdumps, finishes the files and puts the cards back, one End System after another, up to about 24 s each when the disk stalls; 180 s are enough for 6 End Systems, raise it for more |
| `Restart=on-failure`, `RestartPreventExitStatus=2` | starts the agent again after a failure, but not with a configuration file that is refused |

If you change `socket` or `data_dir`, the unit has to give the agent those folders instead. The
agent does not make them.

### 5. Configuration tables

The table of a capture can come from the computer you work on. Then there is nothing to do here.

It can also lie on the capture machine, and the agent offers those it finds. It looks in
`/var/lib/softes664-scope/tables`. Make that folder once, after the first start of the service, so
that the members of the group can put files there:

```
sudo install -d -o softes664-scope -g softes664-scope -m 2775 /var/lib/softes664-scope/tables
```

To offer tables from other folders, name those in `table_roots`:

```toml
table_roots = ["/srv/builds/*/tables"]
```

`*` and `?` stand for characters within one folder name. The agent looks at the files directly in
such a folder, not in folders below it.

The agent reads the files as the user `softes664-scope`. So that user must be able to read each
file and to enter **every** folder on the way to it. A home folder is often closed to others; then
the agent finds nothing there and says nothing about it. This shows whether a file can be read:

```
sudo -u softes664-scope head -c 4 /srv/builds/one/tables/es-1.bin
```

It prints `ESCT`, the first four characters of every table.

### 6. The clocks of the ports

This step is for captures of both networks. You can skip it: captures then work, but the time
between the two copies of a frame is not checked.

Each port stamps frames with its own clock. To compare the copies of a frame on networks A and B,
the agent reads how far the two clocks are apart. It never sets them. The clocks are the devices
`/dev/ptp0`, `/dev/ptp1` and so on, which by default only root may read. Give the group the right to
read them with the file `/etc/udev/rules.d/90-ptp-read.rules`:

```
SUBSYSTEM=="ptp", GROUP="softes664-scope", MODE="0640"
```

Then apply it:

```
sudo udevadm control --reload
sudo udevadm trigger --subsystem-match=ptp
ls -l /dev/ptp*
```

Each device now shows the group `softes664-scope` and `crw-r-----`.

To see whether it works, make a capture of both networks (next section). It needs a table that sends a
VL on both, and frames on both ports. Then run `softes664-scope info FILE`. It prints
`A/B skew: max ...`. Without the right it prints `A/B skew: not measured (port clock offset unknown)`,
and the viewer has the grey warning `A/B skew not checked: no offset between the port clocks`. The log
of the agent then has the reason: the missing right, or another one, such as a port that had no frame.
With a table that sends no VL on both networks, `info` prints no `A/B skew` line.

If `info` and the viewer say `port clock offset not usable (error ... us)` instead, the clocks were
read, but too slowly: above an error of 10 us the copies are not compared. A likely cause is the power
saving of PCI Express (ASPM), which lets the connection to the card sleep between two readings. Switch
ASPM off in the BIOS for the slot of the card, start the machine again and make a new capture.

## The first capture

The agent is reached by an address:

| Address | The agent |
|---|---|
| `unix:///run/softes664-scope/agent.sock` | on this machine |
| `ssh://alice@capture-host` | on another machine, through ssh |

Through ssh nobody can answer a question, so ssh must log in without one: with a key, and with the
host key already accepted. Check it first. This must print the group and ask nothing:

```
ssh -o BatchMode=yes alice@capture-host id -nG
```

`ssh://alice@capture-host:2222` names another ssh port. A host name of your own `~/.ssh/config`
works too, with its user, port, key and jump host. The connection carries only the agent's socket: it
ignores `ForkAfterAuthentication`, `RemoteCommand`, `LocalCommand`, `Tunnel`, `ForwardAgent`,
`ForwardX11` and the `Control...` settings of that entry, and refuses one with port forwards.

If `socket` in `agent.toml` is another path, add it: `ssh://alice@capture-host/path/agent.sock`.

The End System may be switched off when you start. Its frames are in the file from the moment the
link is there.

### From the command line

This records for ten seconds, with a table of your own computer:

```
softes664-scope capture --host ssh://alice@capture-host --table es-1.bin --seconds 10
```

It prints what it does. Its last line begins with `wrote` and names the file, which is in
`Documents/softes664-scope/captures/` of your home folder: `20261220T101500Z-es-1.scope.pcapng` is a
capture of `es-1` that was started at 10:15 UTC.

Without `--seconds` it records until you press Ctrl-C. `--newest-host-table` in place of `--table`
takes the newest table on the capture machine, and `--speed 100` captures without a table. When the
agent serves several End Systems, name one: `--end-system es-1`. `--pcap` also fetches the pcap that
tcpdump wrote for each port. "[The options of `capture`](#the-options-of-capture)" below has these
and the others.

Look at the result with `softes664-scope info FILE`, or open it in the viewer with
`softes664-scope view FILE`.

### From the viewer

1. Start `softes664-scope` on your computer and click "Capture…".
2. Type the address under "Capture machine" and click "Connect". "Connected" appears, and below it
   the End System and its channels, each with `cable connected` or `no link`. `no link` need not be
   a fault: a card that is switched off or set to another speed has none either, and the agent sets
   it when the capture starts. Untick a channel to leave it out. With several End Systems, choose
   one.
3. Under "Configuration table of es-1" choose a table of the capture machine, or click
   "From this computer…". In the open list type a part of the table's name or folder, or several
   parts with spaces between them. The table whose name you typed, with or without its ending, comes
   first, then the others with all of it in the name, and the first row is marked. Up and Down move the
   mark, Enter takes the marked table and Esc closes the list. The closed field shows the table and
   where it comes from: `capture machine` or `this computer`. The viewer needs a table to start;
   without one, capture from the command line with `--speed`.
4. "More options" may stay closed. "Record only" takes a tcpdump filter, "Note" a text that is saved
   in the file.
5. Click "Start capture". The window shows the time, the size and the number of frames of each
   channel. There is no live view: you see the frames themselves after the stop.
6. Click "Stop capture". The file is copied to `Documents/softes664-scope/captures/` in the home
   folder of your computer and opens. The dialog stores nothing else on your computer.

You may close the window during a capture. The capture goes on, and the button in the main window reads
"Capture (running)…". Click it to see the capture again. When the connection is lost while the window is
closed, the window opens by itself.

Keep your computer awake during a capture. When it sleeps for a minute, the capture ends, as after a lost
connection. The viewer copies the file when the computer is awake again, or at the next Connect.

After "Disconnect", when the connection is lost and when you quit the viewer, the capture goes on for one
minute. Connect again within this minute to keep it. The dialog of a viewer that still runs counts the
time down: `Capture stops in 0:52. Connect to keep it.` After a lost connection it starts below one
minute, because the capture machine counts from the last command it got. When the network fails without a
word, the viewer notices it after about 20 seconds, and about 40 seconds of the minute are left (computed
from the options it gives ssh; a trial with a local ssh gave the same). Until then the time in the dialog
stands still; you may click "Disconnect" and "Connect" without waiting. The capture ends earlier than the
dialog shows when the service or the capture machine itself was stopped or restarted.

When the connection is lost before the answer to "Stop capture" comes, the dialog says
`If running, capture stops in 0:52. Connect to get its file.` The next Connect does what you asked for: it
stops the capture if it still runs, copies the file and opens it. Only a viewer that you started again in
between does not know of the stop: it shows the running capture, and you click "Stop capture" again.

After the minute the capture ends and its file stays on the capture machine. If the viewer still runs, its
dialog then says `Capture stopped. Connect to get its file.`, and the next Connect says
`The capture ended while this program was not connected.`, copies the file and opens it. A viewer started
after the minute does not know the capture: copy the file by hand ("Where things are").

When the copy fails, the dialog says `The file was not copied.` and why, and the next Connect copies the
file again. If it fails once more for a reason other than the connection, for example a full disk, the
dialog says `The file was not copied. It stays on the capture machine.` and forgets the capture: copy the
file by hand. After a Cancel it does not copy the file again either.

A viewer that you started again within the minute takes the capture up too, for the same user on the same
computer. It can do so once the capture machine has noticed that the old connection is gone: right away
when you quit the viewer, but later or not at all when the network failed or the computer crashed. Until
then the dialog shows the End System in use under your own name:
`es-1 is in use by alice@laptop: a capture in the viewer.` Click "Disconnect" and connect again. If the
minute ends first, copy the file by hand. Do not connect with a second viewer of yours in this minute
while the first one still runs: it takes the capture of the first one.

The dialog shows and stops only its own capture. When somebody else uses the chosen End System, the dialog
says so under its name, for example `es-1 is in use by alice@laptop: board test.`, and "Start capture" is
off. The line goes away by itself when the End System is free. `softes664-scope status` lists every
capture.

## What happens to the cards

An End System runs at a fixed speed, without negotiating it with the other side, and the card at the
other end of the cable must be set the same way. So for each capture the agent

1. sets the cards of the ports to the speed in the configuration table (or of `--speed`), 10 or
   100 Mb/s, full duplex, and switches on a card that was off. Captures at other speeds are refused;
2. records. It does not touch the cards meanwhile. If something else changes a card during the
   capture, for example to another speed and back to cut the link, the capture goes on;
3. gives every card the setting it had before the capture, also one that something else changed
   meanwhile, and switches off again what was off.

It does step 3 after every capture, also after one that failed, and when the service is stopped. An
agent started by hand does it also at Ctrl-C and when its terminal is closed.
Setting a card interrupts its link for a moment.

If a card cannot be put back, the stop fails, but the file is whole and kept. `capture` then prints
`stopped: FILE is finished and kept, but port cap0: ...`, fetches the file as usual and ends with
exit status 1. The viewer copies the file and opens it as usual too, and its dialog stays open and says
`The capture was saved to this computer.` and which card is concerned, for example
`The capture machine could not restore network card cap0.`, with the reason below it: `Input/output error.`
Put the card back yourself with `ethtool`.

Two cases are not put back:

- **The agent was killed (`SIGKILL`) or crashed.** The cards stay as the capture had set them. To let
  a card negotiate again: `sudo ethtool -s cap0 autoneg on`. To switch it off:
  `sudo ip link set cap0 down`.
- **The card had a fixed speed and no link before the capture.** Such a card does not tell its speed,
  so the agent cannot know it. Only the log says so:
  `agent: port cap0: its former setting is not put back: ...`. Set the speed yourself with
  `ethtool`.

## Sharing a capture machine

Several people and scripts may use one capture machine. Each End System is captured by one capture at
a time, and captures of different End Systems run side by side.

Whoever starts a capture owns it. `softes664-scope capture` and the viewer's dialog reserve the End System
while they record. With this program nobody else can then stop the capture or start another one: they are
refused with `es-1 is reserved by alice@laptop: a capture`, or with `a capture in the viewer` as the
reason. The End System is free again when the recording has ended, before the file is copied.

When the connection to the agent is lost while it records,

- a capture of the viewer goes on for one minute, so that you can connect again ("From the viewer");
- a capture of `softes664-scope capture` cannot be taken up again. The agent ends it at once when it
  sees that the connection is gone, otherwise after 60 s. When the network fails without a word,
  `capture` itself notices it after about 60 s (computed from the options it gives ssh). The same
  happens when `capture` is killed. Inside `reserve` (below) it lasts as long as that reservation
  instead. When the start itself got no answer, a capture may have started, and `capture` says what
  becomes of it.

The file is then finished and stays on the capture machine ("Where things are").

To keep an End System to yourself for longer, for example for several captures in a row, reserve it:

```
softes664-scope reserve --end-system es-1 --why "board test" -- ./my-test.sh
```

- `reserve` runs the command after `--` while it holds the End Systems, and ends with the command's
  exit status (128 + n when a signal n ended it). `--all` reserves every End System of the agent:
  for a power-off, a reboot or a new agent version. `--who NAME` names the holder, by default
  `USER@HOST`. Without `--host` it reaches the agent of this machine at
  `/run/softes664-scope/agent.sock`; when `socket` in `agent.toml` is another path, give
  `--host unix://PATH`. From another computer, give `--host ssh://alice@capture-host`; the command
  still runs on the computer where you typed it.
- Nobody else can then start or stop a capture of these End Systems. They are refused with the
  holder's name and reason: `es-1 is reserved by alice@laptop: board test`.
- A `softes664-scope capture` inside the command uses this reservation and takes none of its own:
  `reserve` gives the command its id in the variable `SCOPE_RESERVATION`. A `reserve` inside the
  command checks that the outer reservation covers its End Systems and then just runs its command, so
  a script works alone and inside a longer series alike.
- The reservation ends when the command ends, when `reserve` is killed, when its connection is lost,
  or when the agent stops. Through ssh, a computer that sleeps loses its reservation after 60 s. A
  capture started in a reservation ends with it: its file is finished and kept, and the cards are put
  back. When the reservation is lost while the command runs, `reserve` says so once
  (`the reservation ... is lost`) and lets the command go on; a capture it starts after that is
  refused.
- A Ctrl-C in the terminal reaches the command; SIGTERM and SIGHUP are passed on to it.
- Exit status of `reserve` itself: 125 when it could not reserve or its options are wrong (the last
  line on stderr says why, for example who holds the End System), 126 when the command cannot be
  run, 127 when it is not there. The agent never makes you wait: an End System that is not free is
  refused at once.

`softes664-scope status` says whether anything is going on, also from another computer with
`--host ssh://alice@capture-host`:

```
$ softes664-scope status
es-1: capture 20261220T101500Z-es-1.scope.pcapng, 12 s
es-2: reserved by alice@laptop: board test (5f3a91c2-1, 61 s)
```

`connection lost` at the end of a reservation, as in `(5f3a91c2-2, 12 s, connection lost)`, means that
the viewer which holds it is gone. The reservation ends within a minute unless that viewer connects again.

It prints `free` when nothing is captured or reserved. Exit status: 0 free, 3 something is captured
or reserved, 1 the agent was not reached. Only 0 means free. Before you switch the capture machine
off or reboot it, ask `status`, or better run the command inside `reserve --all`, which closes the
gap between asking and switching off:

```
softes664-scope reserve --all --why "power-off" -- sudo poweroff
```

A file that is being copied to a computer does not count: copying it again works, as the file on the
capture machine stays whole.

## The options of `capture`

```
softes664-scope capture --host ssh://alice@capture-host --newest-host-table --seconds 10
softes664-scope capture --host ssh://alice@capture-host --end-system es-1 --channel A --table es-1.bin
softes664-scope capture --host unix:///run/softes664-scope/agent.sock --table es-1.bin
softes664-scope capture --host ssh://alice@capture-host --speed 100 --pcap -o run.scope.pcapng
```

`--host` and exactly one of the four options for the table are needed; the others may be left out.

| Option | What it does |
|---|---|
| `--host ADDR` | the address of the agent ("The first capture") |
| `--end-system NAME` | the End System to capture. Needed only when the agent has several |
| `--channel A`, `--channel B` | captures this network only. Without it, every channel the End System has is captured, all into one file. A channel without link is not refused |
| `--table FILE` | a configuration table on this computer |
| `--host-table PATH` | a table in one of the agent's table folders on the capture machine |
| `--newest-host-table` | the table with the latest modification time among those the agent lists. `capture` prints which one it took |
| `--speed 10`, `--speed 100` | no table: the speed of the link in Mb/s. The file shows its frames without the schedule |
| `--seconds N` | stops after N seconds. Without it the capture runs until Ctrl-C |
| `--filter BPF` | records only the frames that this tcpdump filter lets pass |
| `--periods N` | the number of table periods you expect, at least 1. It is written to the file, so that frames missing up to the end of the run are found too |
| `--pcap` | also fetches the pcap that tcpdump wrote for each port, byte for byte (classic pcap, time stamps in ns) |
| `-o OUT` | the output file. It must not exist, and with `--pcap` neither may one of its pcaps |

Without `-o` the file goes to `Documents/softes664-scope/captures/` of your home folder, under the
name the agent gave it. When that file, or with `--pcap` one of its pcaps, exists, `-2`, `-3` and so
on is added before `.scope.pcapng`.

While a file is copied, `.part` stands after its name. A `.part` file that a broken copy left behind
counts like the file itself: `-o` is refused, and without `-o` the next number is taken. Delete it.

The pcaps lie beside the output file: `run-A.pcap` and `run-B.pcap` for `run.scope.pcapng`. For an
output file whose name does not end in `.scope.pcapng` its whole name is kept: `-o run.bin` gives
`run.bin-A.pcap`.

There is no option for a note; only the dialog of the viewer writes one into the file.

**Stopping.** At the first Ctrl-C, or after `--seconds`, `capture` stops the capture, fetches the
file, checks it and deletes the copy on the capture machine. A second Ctrl-C aborts the fetch and
keeps that copy. SIGTERM and SIGHUP (a closed terminal) count as a Ctrl-C, but a SIGTERM after a
Ctrl-C is the same stop, not a second one. Under `nohup` SIGHUP stays ignored.

A Ctrl-C before the capture has started ends `capture` at once, with exit status 1 and without a
file. When the agent was starting the capture at that moment, a short one may be left on the capture
machine, and `capture` says so. Inside `reserve` it stops that capture and fetches it instead.

**What it prints.** Progress goes to stderr. The result goes to stdout, one line for the file and
one for each pcap: `wrote <path>: <n> frames, <n> bytes, sha256 <hex>` (without the frames for a
pcap, and for the file when the agent could not tell their number).

**Exit status.** 0 when the file was fetched and every card was put back. Without `--pcap` that is so
also when a port failed during the capture or its lost frames are not known: read stderr, or look at
the file with `info`. 2 when the command line is wrong (an unknown option, a missing one, a value that
is not allowed). Else 1 with the reason on stderr, among others when

- somebody else holds the End System: nothing has started then, and `capture` says who holds it and
  why;
- a card could not be put back: the file is fetched all the same ("What happens to the cards");
- somebody else copied the file and deleted it first. With `--pcap` the other files are fetched all
  the same;
- with `--pcap`, after every file was fetched: a port failed during the capture, the lost frames of
  a port are not known, or how the capture ended is no longer known (another capture of the End
  System has ended since).

## Where things are

| Path on the capture machine | What |
|---|---|
| `/usr/local/bin/softes664-scope` | the program |
| `/etc/softes664-scope/agent.toml` | the configuration |
| `/run/softes664-scope/agent.sock` | the socket; it is there while the service runs |
| `/var/lib/softes664-scope/captures/` | captures that are not copied yet, with the pcaps of `--pcap` |
| `/var/lib/softes664-scope/tables/` | configuration tables, if you made the folder |

A capture is written on the capture machine. After the stop it is copied to your computer, the copy
is checked, and only then the file on the capture machine is deleted. When that does not happen, the file
stays in `captures/`, for example when

- the copying fails or you cancel it (the viewer tries a failed copy again, see "From the viewer");
- `softes664-scope capture` is killed or loses its connection while it records, or you press Ctrl-C while
  it waits for the start;
- you quit the viewer during a capture and do not connect again within a minute;
- you quit the viewer after "Stop capture", before the file was copied;
- the connection was lost while the viewer started the capture, before it knew the name of the file, and
  you did not connect again within a minute.

The name of the file begins with the time of the start (UTC) and has the name of the End System. Find it
in the list, copy it by hand, and delete it when you have it:

```
ssh alice@capture-host ls -l /var/lib/softes664-scope/captures/
scp alice@capture-host:/var/lib/softes664-scope/captures/20261220T101500Z-es-1.scope.pcapng .
ssh -t alice@capture-host \
    sudo rm /var/lib/softes664-scope/captures/20261220T101500Z-es-1.scope.pcapng
```

The pcaps of `capture --pcap` (`...-A.pcap`, `...-B.pcap`) stay in `captures/` as well when that
`capture` ended before it fetched them. Copy and remove them by hand as above. The viewer makes no
pcaps.

A name that ends in `.failed` is a capture that could not be written in full, for example because
the disk was full. The agent does not watch the free space, so look at `captures/` now and then.

With this unit every user of the capture machine can read the captures and tables, not only the
group. If that is too much, add `StateDirectoryMode=0750` to the unit: then only the group can.

The log of the agent, with what tcpdump says, is in the journal:

```
sudo journalctl -u softes664-scope-agent
```

## Stop, restart, update

- `sudo systemctl stop softes664-scope-agent` and `restart` end a capture that runs. Its file is
  finished and stays in `captures/`, and the cards are put back.
- For a new version, install the program over the old one as in step 1 and restart the service.
  So as not to cut a capture of somebody else, do it inside a reservation of every End System, with
  the program that is installed (a capture or a reservation of somebody stops it before anything is
  changed):

  ```
  softes664-scope reserve --all --who "$USER" --why "new agent version" -- \
      sh -c 'sudo install -m 755 softes664-scope /usr/local/bin/ && sudo systemctl restart softes664-scope-agent'
  ```

  The restart ends the agent and with it the reservation, so the line that the reservation is lost
  is expected there. When the running agent listens on another socket than the default one, add
  `--host unix://PATH` with its path. The first install, and one over an agent that speaks another
  version of the protocol, cannot take a reservation.
- Install the same version of softes664-scope on your computer and on the capture machine. With
  different ones the viewer may not connect, or not start a capture, and then says that the capture
  machine runs another version of softes664-scope.

## When it does not start

Read the reason in the log: `sudo journalctl -u softes664-scope-agent -n 20`.

| The log says | What to do |
|---|---|
| `agent: /etc/softes664-scope/agent.toml: ...` | The configuration is missing, cannot be read or has a mistake; the rest of the line says which. Check it with `softes664-scope agent --check` |
| `agent: lock file ...: No such file or directory` | The folder of the socket or `data_dir` does not exist. The unit makes the two default ones; others are yours to make |
| `agent: lock file ...: Permission denied` | That folder does not belong to the user `softes664-scope` |
| `agent: another agent serves the data folder ...` or `... the socket ...` | An agent runs already, perhaps one started by hand |
| `agent: socket ...: the path is taken, not a socket` | Another file lies where the socket should be. Look at it, then remove it |

After a fix: `sudo systemctl restart softes664-scope-agent`.

## When a capture does not work

| What you see | What to do |
|---|---|
| `open failed` from ssh when connecting | ssh logged in but did not reach the agent. Either the service does not run, or you are not in the group `softes664-scope` (`id -nG` on the capture machine), or the ssh server forbids forwarding (`AllowStreamLocalForwarding` or `DisableForwarding` in its `sshd_config`). ssh does not say which |
| ssh says `Permission denied` or `Host key verification failed` | ssh cannot log in without a question. Log in once by hand: `ssh alice@capture-host` |
| `the ssh configuration of this host has ...` | Your `~/.ssh/config` has a `LocalForward`, `RemoteForward` or `DynamicForward` for this host, or `ClearAllForwardings yes`. Make a second `Host` entry without it and use that name |
| in the viewer `Cannot connect: the capture machine does not answer.` or `Cannot connect.` with `No answer from ... within 20 s.` below it | The connection is there, but the agent says nothing. Look at `systemctl status softes664-scope-agent` on the capture machine and at the network, then connect again |
| on the capture machine itself: `Permission denied` for the socket | You are not in the group, or you did not log in again since |
| on the capture machine itself: `No such file or directory` or `Connection refused` for the socket; in the viewer `nothing is running at this address` | The service does not run, or `socket` in `agent.toml` is another path than the one in the address. Look at `systemctl status softes664-scope-agent` |
| `port cap0: its card could not be read when the agent started` | No network interface has that name: compare `ip link` with `agent.toml`. Or the card was not there yet: restart the service, and if it happens at every boot, see below. Or the card is of a kind that does not tell its speeds |
| `port cap0 is not present on the host` | The card was there when the agent started and is gone now |
| `port cap0: its card does not support 100 Mb/s full duplex` | The card cannot run at the speed in the table. Use another card |
| `port cap0: the agent has no right to set its card` | The unit lacks `CAP_NET_ADMIN` |
| `port cap0 has no hardware time stamps` | The card has none, or the agent cannot run tcpdump: look at `tcpdump` in `agent.toml`. A port without them cannot be captured on: use another card ("The cards") |
| `This table is for 1000 Mb/s. Capture supports 10 and 100 Mb/s.` | The End System runs at a speed that cannot be captured |
| `End System es-1 is being captured (...); stop it first`; in the viewer `es-1 is being captured by another program.` | A capture of this End System runs that nobody has reserved. `softes664-scope status` shows it. It does not end by itself, and `softes664-scope` has no command to stop it: that is up to the program that started it. If that program is gone, restart the service: this ends every capture that runs and keeps the files ("Stop, restart, update") |
| `es-1 is reserved by WHO: WHY`; in the viewer `es-1 is in use by WHO: WHY.` | Somebody has reserved the End System. With `a capture` as the reason they record with `softes664-scope capture`, with `a capture in the viewer` in the viewer's dialog ("Sharing a capture machine"). `softes664-scope status` shows since when they hold it; ask them, or wait. When it is your own name after you started the viewer again, see "From the viewer" |
| in the viewer `Capture stops in 0:52. Connect to keep it.` | You disconnected or the connection was lost during your capture (then `The connection was lost.` stands above it). Connect again before the time is over to keep it. When the line names an address (`Connect to ssh://alice@capture-host to keep it.`), type that one: the capture is there |
| in the viewer `Capture stopped. Connect to get its file.` | The minute is over, or the copy after "Stop capture" did not come to its end (then `The file was not copied.` stands above it). Connect again before you quit the viewer: it copies the file |
| in the viewer `If started, capture stops in 0:52. Connect to keep it.` | The connection was lost before the answer to "Start capture" came. Connect again before the time is over: a capture that has started goes on in the dialog. Later the line reads `If started, capture stopped. Its file is on the capture machine.` |
| in the viewer `If running, capture stops in 0:52. Connect to get its file.` | The connection was lost before the answer to "Stop capture" came. Connect again before you quit the viewer, also after the minute: it stops the capture if it still runs, and copies the file |
| in the viewer `The capture was not stopped.` | The agent refused the stop, for the reason in the line below, and the capture goes on. Click "Stop capture" again. If that does not help, click "Disconnect", wait until the dialog says `Capture stopped. Connect to get its file.`, and connect again: this copies the file |
| in the viewer `The capture was not started.` | The agent refused it, for the reason in the line below or under the End System |
| in the viewer `The capture failed.` | The file could not be written in full, for example because the disk of the capture machine was full. The line below says why and what became of the file. A name that ends in `.failed` is what was written ("Where things are") |
| in the viewer `The file was not copied. It stays on the capture machine.` or `Cancelled. The file stays on the capture machine.` | The viewer does not try again: the copy failed twice, or you cancelled it. The line below a failure says why. Copy the file by hand ("Where things are") |
| in the viewer `The capture ended while this program was not connected.` | You connected again after the minute. The file holds what was recorded until the end and is copied as usual. With `Its file is no longer on the capture machine.` somebody has copied or deleted it meanwhile |
| in the viewer `A capture may have been recorded.` and `If so, its file is on the capture machine.` | The connection was lost while the capture was being started, and the viewer does not know the name of its file. Look in `captures/` for a file of that time ("Where things are") |
| in the viewer `The capture machine runs another version of softes664-scope.` | The agent is older than the viewer or newer. Install the same version on both ("Stop, restart, update") |
| `...; the agent ends the capture FILE within about a minute and keeps the file` | `capture` lost its connection while it recorded. What was recorded until then is in FILE on the capture machine: copy it by hand ("Where things are") |
| `FILE was stopped elsewhere (...)` | The reservation ended before your `capture` stopped by itself, for example because your computer slept for more than 60 s. The file holds what was recorded until then and is copied as usual |
| `the reservation ... has ended` | The reservation your command ran in is lost: the `reserve` around it was killed, lost its connection, or the agent restarted. Run it again |
| `the reservation ... does not hold es-1` | Your command runs in a reservation of other End Systems (`SCOPE_RESERVATION`). Reserve es-1 as well in the outer `reserve` |
| `the reservation ... of SCOPE_RESERVATION is not held (it has ended)` | A `reserve` inside a command found the outer reservation gone: see `the reservation ... has ended` |
| `the reservation ... of SCOPE_RESERVATION holds es-1, not es-2` | A `reserve` inside a command asks for an End System that the outer `reserve` does not hold. Add it there |
| `stopped: ... is finished and kept, but port cap0: ...` and exit status 1; in the viewer `The capture was saved to this computer.` and `The capture machine could not restore network card cap0.`, `... could not switch off network card cap0.` or `... could not check network card cap0.` | The file is whole and copied, but a card could not be put back: see "What happens to the cards" |
| the capture works and has no frames | The channel has no link: look at the cable, at the power of the End System, and at the speed in the table |

**The card is missing at every boot.** The service may start before the card is ready. Make it wait
for the port: run `sudo systemctl edit softes664-scope-agent`, write the lines below, and repeat the
two names for each port.

```
[Unit]
Wants=sys-subsystem-net-devices-cap0.device
After=sys-subsystem-net-devices-cap0.device
```

What the viewer and the agent say to each other is described in
[agent-protocol.md](agent-protocol.md).
