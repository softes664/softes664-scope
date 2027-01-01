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

- A Linux machine (x86-64) with systemd and an ssh server, and with Linux 6.12 or later: an older one
  cannot read the clock of a card in the way the recorder asks for. That is known from the kernel, not
  tried; the agent and the recorder have run with real cards on Linux 7.0 only.
- One or two Ethernet ports that are used for nothing else, on a card that the recorder can record
  with: see "The cards" below.
- The **capture recorder**, `softes664-capture-agent`, and its configuration file,
  `capture-recorder.conf`. The agent starts this small program for each port to record its frames
  ([capture-recorder.md](capture-recorder.md)). "Install" below puts both in their place.
- The configuration table the End System runs, a file of format version 6, the one that the
  analyzer judges. A capture runs at its speed. Without a table, give the speed instead
  (`capture --speed 100`): the viewer then shows the frames without their schedule.

If a network manager runs on the machine, tell it to leave the capture ports alone. Otherwise it may
send requests of its own to the End System, or change the settings of the card.

### The cards

The analyzer judges each frame by the time the card gave it, so a capture is worth as much as the time
stamps of the card. The agent therefore records only with a model of card whose stamps were checked.
Two things decide:

- the card has the Linux driver `igb` (Intel). No other driver is supported in this version;
- `capture-recorder.conf` has a line for the model, which says how exact its stamps are.

The file that comes with the program has these three. Each recorded known frames at 10 and at
100 Mb/s, and none was lost:

| Card | PCI id |
|---|---|
| Intel I350 | `8086:1521` |
| Intel I340 | `8086:150e` |
| Intel I210 | `8086:1533` |

To see what a port has, here `cap0`:

```
basename "$(readlink /sys/class/net/cap0/device/driver)"
cat /sys/class/net/cap0/device/vendor /sys/class/net/cap0/device/device
```

`igb`, `0x8086` and `0x1521` are the driver and the id of an I350. The same name on the box is not
enough: the I350 is also sold with other ids, for example for fibre, and those were not checked.
`softes664-scope agent --check` says the same of every port that you have configured (step 3).

**A card with `igb` and another id** needs a line of its own, and the values in it have to be measured.
Do not copy the line of another model. The check needs an Intel I210 in the same machine, as the sender,
and a cable between the two; [CONTRIBUTING.md](../CONTRIBUTING.md#checking-a-card-for-the-capture-recorder)
tells how. It writes the line. Add it to `/etc/softes664-scope/capture-recorder.conf`, then the port to
`agent.toml`, and restart the service. The file takes no comments and no empty lines
([its form](capture-recorder.md#the-configuration-file)).

**A card with another driver** cannot be used, whatever stamps it offers. Two such cards were tried
before, with another program, and gave unusable ones: the I225-V (one card; the cause is not known) and
the 82574L.

**One such card stops the agent for every End System.** When a port in `agent.toml` has a card that
the recorder cannot record with, the agent does not start, and its log names each such port with the
reason. Take the port out of `agent.toml`, or put right what the line says ("When it does not start").
A port whose card is not in the machine does not stop it.

## Install

### 1. The programs

These steps are for a machine that has no agent yet. On a machine with an agent they would replace its
configuration: go to "[A new version](#a-new-version)" instead.

One archive holds all that the capture machine needs: the static Linux build. Download two files from
[Releases](https://github.com/softes664/softes664-scope/releases/latest) into one folder of the capture
machine, or download them on your own computer and copy them there with `scp`:

- `softes664-scope-0.3.0-linux-x86_64-musl.tar.gz`, the archive. `0.3.0` is the version;
- `SHA256SUMS-linux-x86_64-musl`, its checksum.

In that folder, check the archive, unpack it and go into the folder it makes:

```
sha256sum -c SHA256SUMS-linux-x86_64-musl
tar -xzf softes664-scope-0.3.0-linux-x86_64-musl.tar.gz
cd softes664-scope-0.3.0-linux-x86_64-musl
```

The first command prints the name of the archive and `OK`. Now install the program, the recorder and the
recorder's configuration file. They belong together: always take the three from one version.

```
sudo install -m 755 softes664-scope softes664-capture-agent /usr/local/bin/
sudo install -d -m 755 /etc/softes664-scope
sudo install -m 644 capture-recorder.conf /etc/softes664-scope/
softes664-scope --version
```

The recorder needs no rights of its own on its file: the service gives them to it (step 5). Keep the
unpacked folder: steps 3 and 5 take a file from it.

The archive also holds `scope-analyze`, which judges a recording against the configuration table
([analyzer.md](analyzer.md)). The agent does not need it. To use it on this machine, install it too:
`sudo install -m 755 scope-analyze /usr/local/bin/`.

It holds the **traffic sender** too, which sends prepared traffic to an End System out of other ports of this
machine. A script of its own installs it, after the agent: see [traffic-sender.md](traffic-sender.md#install).
A port is either for sending or for the agent: never add a port of the sender to `agent.toml`, later either.
The **traffic generator**, `scope-traffic`, makes the files to send from a configuration table and needs no
installation: see [traffic-generator.md](traffic-generator.md).

This `softes664-scope` has no viewer. To use the viewer on the capture machine itself, start it from the
unpacked folder of the other Linux archive, `linux-x86_64`, and do not install that one.

Instead of taking the archive you can build the two programs from source
([CONTRIBUTING.md](../CONTRIBUTING.md#build-from-source)) and put them into one folder with
[`capture-recorder.conf`](../packaging/capture-recorder.conf),
[`softes664-scope-agent.service`](../packaging/softes664-scope-agent.service) and
[`agent.toml`](../packaging/agent.toml), the last one under the name `agent.example.toml`.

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

In the unpacked folder, install the example under the name `agent.toml`:

```
sudo install -m 644 agent.example.toml /etc/softes664-scope/agent.toml
```

Then edit `/etc/softes664-scope/agent.toml` as root, for example with `sudo nano`. It says which port is
cabled to what, one `[[port]]` for each:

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
| `data_dir` | `/var/lib/softes664-scope` | the agent keeps the captures there, in the folder `captures/` |
| `recorder` | `/usr/local/bin/softes664-capture-agent` | the capture recorder. It has to be there |
| `recorder_config` | `/etc/softes664-scope/capture-recorder.conf` | the recorder's configuration file, with a line for each model of network card that it can record with ([capture-recorder.md](capture-recorder.md)) |
| `max_capture_mb` | `2000` | the maximum size of one capture in MB (10^6 bytes), a whole number from 1 on: its recordings of A and B together. The agent stops a capture that reaches it ("Room on the disk" under "[Where things are](#where-things-are)") |

Every path is absolute. The file names neither a speed nor a configuration table: both come with the
request for a capture.

Check the file. This starts nothing:

```
softes664-scope agent --check
```

It prints one line for each port, here `cap0  es-1  A` and `cap1  es-1  B`. A file with a mistake
gives the reason and exit code 2. A port whose network card the recorder cannot record with is such a
mistake: every one is named, and the agent does not start with it. Only cards that are in the machine
are looked at. A line on stderr that begins with `agent: note:` is no mistake: the access of the
agent to the cards is checked only when the agent starts. To check a file that is somewhere else, add
`--config FILE`.

The agent reads the file only when it starts. After a change, restart it:
`sudo systemctl restart softes664-scope-agent`.

### 4. The clocks of the ports

This step is needed: the agent does not start when it may not read the clock of a port.

Each port stamps frames with its own clock. So that the viewer can show networks A and B on one time axis,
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

To see whether it works, make a capture of both networks when all is installed ("The first capture"), with
frames on both ports, and run `softes664-scope info FILE` with one of the two recordings. With the line
`clocks of A and B: aligned ± 120 ns` the clocks were read, with this error; the summary of the viewer has it too.
With `fact: clocks of A and B not aligned`, which the viewer says in grey above the timeline, they were not: the
log of the agent has the reason, such as a port that had no frame.
How far apart the copies of a frame came on A and B is for the analyzer to say: it compares the two recordings
by the clock readings in them ([analyzer.md](analyzer.md#the-comparison-of-a-and-b)).

The recorder watches the clock of its card during the whole capture and ends when it cannot read it
within 10 us. If the log of the agent says `no sample within 10000 ns`, or if the error in the line
`clocks of A and B: aligned ± ...` is above 10 us, the clocks were read, but slowly. A likely cause of
both is the power saving of PCI Express (ASPM), which lets the connection to the card sleep between two
readings. Switch ASPM off in the BIOS for the slot of the card, start the machine again and make a new
capture.

### 5. The service

In the unpacked folder, install the systemd unit, then enable and start the service:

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
| `CAP_NET_RAW` | for the capture recorder, which the agent starts for each port: to record its frames |
| `CAP_NET_ADMIN` | to set the speed of a card, to switch it on and off, and, for the recorder, to set its queues and hardware time stamps |
| `RuntimeDirectory=`, `RuntimeDirectoryMode=` | makes `/run/softes664-scope` for the socket, closed to everybody outside the group |
| `StateDirectory=` | makes `/var/lib/softes664-scope` for the captures |
| `KillMode=mixed`, `TimeoutStopSec=240` | at a stop, the agent itself stops its recorders, finishes the files and puts the cards back, one End System after another, up to 35 s each when the disk stalls, without the cards; 240 s are enough for 4 End Systems. For more, set `TimeoutStopSec=` with `systemctl edit` (below), 60 s more for each further one |
| `Restart=on-failure`, `RestartPreventExitStatus=2` | starts the agent again after a failure, but not after exit code 2: a configuration file that is refused, or 20 s in which the agent could not record, for example without a right ("When it does not start") |

Give the unit no other capability: the accuracy of the time stamps was measured with these two. Do
not add `PrivateDevices=yes`, `ProtectKernelTunables=yes` or `ProcSubset=pid` either. The recorder reads
the clocks of the cards, `/dev/ptpN`, and `/proc/sys/kernel/random/boot_id`, and works with files below `/sys`;
without them nothing can be recorded.

To change the unit, do not edit the file: a new version replaces it. Run
`sudo systemctl edit softes664-scope-agent` and write your lines there, below `[Service]`. They stay at every update
and count from the next `sudo systemctl restart softes664-scope-agent` on.

If you change `socket` or `data_dir`, the unit has to give the agent those folders too, since the agent does not make
them. Write `RuntimeDirectory=NAME` for a folder in `/run` and `StateDirectory=NAME` for one in `/var/lib` in this way. A
folder elsewhere you make yourself; it has to belong to the user `softes664-scope`.

### 6. Quiet ports

Nothing on the capture machine should send on a capture port. When the link is lost while a frame of
this machine waits to be sent there, the driver restarts the port and sets its clock anew. The recorder
notices that and ends, so the capture of this channel ends there. Its frames up to then are kept.
A link is lost each time the End System is switched off or restarted.

- Tell the network manager to leave the port alone, and switch off LLDP on it.
- Switch IPv6 off on it, or the system itself sends there:
  `sudo sysctl -w net.ipv6.conf.cap0.disable_ipv6=1`
- Keep the card awake: `echo on | sudo tee /sys/class/net/cap0/device/power/control`

The two commands last until the next boot. Make them permanent in the way of your distribution, for
example with a file in `/etc/sysctl.d/` and a udev rule.

Give the card no virtual functions (`/sys/class/net/cap0/device/sriov_numvfs` is 0 or is not there):
with them the recorder refuses the port.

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

The End System may be switched off when you start. Its frames are recorded from the moment the
link is there.

### What a capture is

A capture is a folder of files, made in `Documents/softes664-scope/captures/` of your home folder. Its name
begins with the time of the start (UTC) and has the name of the End System. `20261220T101500Z-es-1` holds:

| File | What it is |
|---|---|
| `20261220T101500Z-es-1-A.pcapng`, `...-B.pcapng` | the recordings of networks A and B |
| `20261220T101500Z-es-1.capture.json` | the agent's note: End System, times, the clocks of the ports |
| `20261220T101500Z-es-1.table.bin` | the configuration table |
| `20261220T101500Z-es-1.user.json` | your note and the number of periods, when you gave them |
| `20261220T101500Z-es-1.commands.log` | what your own commands wrote, when the viewer ran some |

**Open either recording**: the viewer and `info` show the whole capture. To pass a capture on, give the folder.
[guide.md](guide.md#opening-a-run) tells more.

### From the command line

This records for ten seconds, with a table of your own computer:

```
softes664-scope capture --host ssh://alice@capture-host --table es-1.bin --seconds 10
```

It prints what it does. Its last line begins with `wrote` and names a recording: this is the `FILE` to open.

Without `--seconds` it records until you press Ctrl-C.
`--speed 100` in place of `--table` captures without a table. When the agent serves several End Systems, name
one: `--end-system es-1`. `--pcap` also makes a plain pcap of each recording.
"[The options of `capture`](#the-options-of-capture)" below has these and the others.

Look at the result with `softes664-scope info FILE`, or open it in the viewer with
`softes664-scope view FILE`.

### From the viewer

1. Start `softes664-scope` on your computer and click "Capture…".
2. Type the address under "Capture machine" and click "Connect". "Connected" appears, and below it
   the End System and its channels, each with `cable connected` or `no link`. `no link` need not be
   a fault: a card that is switched off or set to another speed has none either, and the agent sets
   it when the capture starts. Untick a channel to leave it out. With several End Systems, choose
   one.
3. Under "Configuration table of es-1" click "Choose file…" and take the table the End System runs, or type its
   full path (`~/` is your home folder). The
   speed of the capture comes from it, so the viewer needs a table to start; without one, capture from
   the command line with `--speed`. The viewer reads the file again at every "Start capture", so a table
   that you build anew under the same name need not be chosen again. When the file is gone or cannot be used by
   then, nothing starts, and the reason stands below it.
4. "More options" may stay closed. "Note" there takes a text that is saved with the capture. "Maximum size, MB"
   is for one capture: the size of its recordings of A and B together (1 MB is 10^6 bytes) at which it stops by
   itself. While the field is empty, the maximum of the capture machine counts, which stands there in grey:
   `2000, set by the capture machine`. "Run before capture" and "Run after capture" take commands of your own,
   for example to switch a board on and off ("Commands of your own"). The viewer keeps all these texts until you
   quit it.
5. Click "Start capture". With a script to run before the capture, a window in front shows it until it has ended,
   and the capture starts then. The start takes some seconds, since the recorder waits until the link has
   settled; what arrives before it is over may be missing. Then the window shows the time, the size with the
   maximum (`1.2 GB of 2.0 GB`) and the number of frames of each channel. There is no live view: you see the
   frames themselves after the stop.
6. Click "Stop capture". The capture is copied into its folder on your computer and opens. A capture that
   reaches its maximum size stops without the click and is copied in the same way; the window then says
   `Capture stopped: it reached the size limit set for it, 2000 MB.` To record more, set a larger maximum size
   under "More options".

You may close the window during a capture. The capture goes on, and the button in the main window reads
"Capture (running)…". Click it to see the capture again. When the connection is lost while the window is
closed, or the capture ends at its maximum size or with something gone wrong, the window opens by itself.

Where the dialog speaks of "the file", it means the files of the capture. The table and your note are in the
folder from the start of the capture on, the recordings and the agent's note come after the stop.

Keep your computer awake during a capture. When it sleeps for a minute, the capture ends, as after a lost
connection. The viewer copies the capture when the computer is awake again, or at the next Connect.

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
stops the capture if it still runs, copies it and opens it. Only a viewer that you started again in
between does not know of the stop: it shows the running capture, and you click "Stop capture" again.

After the minute the capture ends and its files stay on the capture machine. If the viewer still runs, its
dialog then says `Capture stopped. Connect to get its file.`, and the next Connect says
`The capture ended while this program was not connected.`, copies it and opens it. A viewer started
after the minute does not know the capture: copy it by hand ("Where things are").

When a copy fails, the dialog says `The file was not copied.` and why, and the next Connect copies the
capture again. If it fails once more for a reason other than the connection, for example a full disk, the
dialog says `The file was not copied. It stays on the capture machine.` and forgets the capture: copy
it by hand. After a Cancel it does not copy it again either.

A viewer that you started again within the minute takes the capture up too, for the same user on the same
computer, unless the capture has reached its maximum size meanwhile. Then the dialog says
`A capture may have been recorded.` and `If so, its file is on the capture machine.`, and you copy it by hand.
It can take a capture up once the capture machine has noticed that the old connection is gone: right away
when you quit the viewer, but later or not at all when the network failed or the computer crashed. Until
then the dialog shows the End System in use under your own name:
`es-1 is in use by alice@laptop: a capture in the viewer.` Click "Disconnect" and connect again. If the
minute ends first, copy the capture by hand. Do not connect with a second viewer of yours in this minute
while the first one still runs: it takes the capture of the first one.

The dialog shows and stops only its own capture. When somebody else uses the chosen End System, the dialog
says so under its name, for example `es-1 is in use by alice@laptop: board test.`, and "Start capture" is
off. The line goes away by itself when the End System is free. `softes664-scope status` lists every
capture.

## What happens to the cards

An End System runs at a fixed speed, without negotiating it with the other side, and the card at the
other end of the cable must be set the same way. So for each capture the agent

1. sets the cards of the ports to the speed in the configuration table (or that of `--speed`), 10 or
   100 Mb/s, full duplex, and switches on a card that was off. Captures at other speeds are refused;
2. starts the recorder on each port, which changes some more settings (below), waits until the link has been
   up for a second, 4 seconds at most and without an error when no link comes, and records. The agent
   does not touch the cards meanwhile, and nobody else should: a changed setting restarts the port and
   can end the recording of this channel, with its frames so far kept;
3. gives every card the setting it had before the capture, also one that something else changed
   meanwhile, and switches off again what was off.

It does step 3 after every capture, also after one that failed, and when the service is stopped. An
agent started by hand does it also at Ctrl-C and when its terminal is closed: every capture that runs
ends well then, with its recordings whole.
Setting a card interrupts its link for a moment.

**Some settings stay changed after a capture.** The recorder leaves the card with one receive queue,
receive offloads (GRO, LRO, VLAN stripping) off and time stamps for all frames. On a port that does
nothing but capture this does no harm, and the next capture needs the same. For another use of the port,
[capture-recorder.md](capture-recorder.md#what-it-changes-on-the-card) names each setting and how to see it.

**No recorder runs on the last core.** The agent starts them on all processor cores but the last one, on which the
[traffic sender](traffic-sender.md) sends. There is nothing to set. On a machine with one core they run anywhere.

**A lost link does not end a capture.** The recording goes on when the link is back, and the viewer shows
where it was lost ([guide.md](guide.md#lost-links)).

**A stop needs the link.** The recorder reads the counters of the card at its end, and the card gives
them only with a link. When the End System is off or the cable is out at the stop, the frames are all
kept, but nobody knows how many were lost: `capture` prints
`agent: port cap0: the recorder stopped: the carrier is absent at the end read` and
`cap0 unknown` for the drops and ends with exit status 1, the
name of the recording ends in `.failed`, and the viewer says `Channel A: lost frames are not known.` So stop the
capture first and switch the End System off afterwards. A stop takes a second or two.

If a card cannot be put back, the capture is whole all the same. `capture` then prints
`stopped: ... is finished and kept, but port cap0: ...` after the frames and drops,
fetches the capture as usual and ends with exit status 1. The
viewer copies the capture and opens it as usual too, and its dialog stays open and says which card is concerned,
for example `The capture machine could not restore network card cap0.`, with the reason below it: `Input/output error.` Last it says `The capture
was saved to this computer.` Put the card back yourself with `ethtool`.

Three cases are not put back:

- **The agent was killed (`SIGKILL`) or crashed.** The cards stay as the capture had set them. To let
  a card negotiate again: `sudo ethtool -s cap0 autoneg on`. To switch it off:
  `sudo ip link set cap0 down`. The capture itself is cut: its recordings get names that end in `.failed`
  ("Where things are").
- **The card had a fixed speed and no link before the capture.** Such a card does not tell its speed,
  so the agent cannot know it. Only the log says so:
  `agent: port cap0: its former setting is not put back: ...`. Set the speed yourself with
  `ethtool`.

- **Energy saving (EEE), when the other end still has a fixed speed.** A card that negotiates again then comes
  up at half duplex, and the driver igb switches EEE off for good. The kernel's log says `EEE Disabled: unsupported at half duplex`.
  Once the other end negotiates too: `sudo ethtool --set-eee cap0 eee on`, which restarts the link.

## Sharing a capture machine

Several people and scripts may use one capture machine. Each End System is captured by one capture at
a time, and captures of different End Systems run side by side.

The start and the end of a capture set the cards of its End System. That can hold up the recorders of
the others for some hundredths of a second. It ends a recording only when that one loses its link at the
same moment. If you cannot risk a recording, take the whole machine with `reserve --all` (below).

Whoever starts a capture owns it. `softes664-scope capture` and the viewer's dialog reserve the End System
while they record. With this program nobody else can then stop the capture or start another one: they are
refused with `es-1 is reserved by alice@laptop: a capture`, or with `a capture in the viewer` as the
reason. The End System is free again when the recording has ended, before anything is copied.

When the connection to the agent is lost while it records,

- a capture of the viewer goes on for one minute, so that you can connect again ("From the viewer");
- a capture of `softes664-scope capture` cannot be taken up again. The agent ends it at once when it
  sees that the connection is gone, otherwise after 60 s. When the network fails without a word,
  `capture` itself notices it after about 60 s (computed from the options it gives ssh). The same
  happens when `capture` is killed. Inside `reserve` (below) it lasts as long as that reservation
  instead. When the start itself got no answer, a capture may have started, and `capture` says what
  becomes of it.

The recordings are then finished and stay on the capture machine ("Where things are").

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
  capture started in a reservation ends with it: its recordings are finished and kept, and the cards are put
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
es-1: capture 20261220T101500Z-es-1, 12 s
es-2: reserved by alice@laptop: board test (5f3a91c2-1, 61 s)
```

`connection lost` at the end of a reservation, as in `(5f3a91c2-2, 12 s, connection lost)`, means that
the viewer which holds it is gone. The reservation ends within a minute unless that viewer connects again.

A line such as `es-1: its cards are not put back yet, as the recorder of port cap0 may still run` means
that a capture has ended, but not all of it: until that recorder has ended, `reserve` and a new capture of
the End System are refused too ("When a capture does not work").

It prints `free` when there is no such line. Exit status: 0 free, 3 something is captured, reserved or
not put back yet, 1 the agent was not reached. Only 0 means free. Before you switch the capture machine
off or reboot it, ask `status`, or better run the command inside `reserve --all`, which closes the
gap between asking and switching off:

```
softes664-scope reserve --all --why "power-off" -- sudo poweroff
```

A capture recorder that somebody starts by hand, without the agent, does not show in `status`. Run it
inside `reserve --all` ([capture-recorder.md](capture-recorder.md#before-a-recording)).

A capture that is being copied to a computer does not count: copying it again works, as the files on the
capture machine stay whole.

## The options of `capture`

```
softes664-scope capture --host ssh://alice@capture-host --table es-1.bin --seconds 10
softes664-scope capture --host ssh://alice@capture-host --end-system es-1 --channel A --table es-1.bin
softes664-scope capture --host unix:///run/softes664-scope/agent.sock --table es-1.bin
softes664-scope capture --host ssh://alice@capture-host --speed 100 --pcap -o tests/run
softes664-scope capture --host ssh://alice@capture-host --table es-1.bin --run-before ./on.sh --run-after ./off.sh
```

`--host` and either `--table` or `--speed` are needed; the others may be left out.

| Option | What it does |
|---|---|
| `--host ADDR` | the address of the agent ("The first capture") |
| `--end-system NAME` | the End System to capture. Needed only when the agent has several |
| `--channel A`, `--channel B` | captures this network only. Without it, every channel the End System has is captured. A channel without link is not refused |
| `--table FILE` | the configuration table the End System runs, a file on this computer. The speed of the capture comes from it |
| `--speed 10`, `--speed 100` | no table: the speed of the link in Mb/s. The capture shows its frames without the schedule |
| `--seconds N` | stops after N seconds. Without it the capture runs until Ctrl-C |
| `--run-before LINE`, `--run-after LINE` | run a command of your own before the capture and after it, for example to switch a board on and off ("Commands of your own" below) |
| `--max-size MB` | the maximum size of this capture in MB (10^6 bytes), a whole number from 1 on: its recordings of A and B together. The agent stops the capture there. Without it the maximum of the capture machine counts, 2000 MB unless its `agent.toml` says otherwise |
| `--periods N` | the number of table periods you expect, at least 1. It is saved with the capture, and `info` shows it |
| `--pcap` | also makes a pcap from each recording, `NAME-A.pcap` and `NAME-B.pcap`: the same frames and time stamps for programs that cannot read the recording (classic pcap, time stamps in ns) |
| `--recording` | changes nothing, as the recordings always come. Scripts may give it |
| `-o DIR/NAME` | the folder and the name of the capture, in place of a new folder in `Documents/softes664-scope/captures/`. `-o DIR/NAME.scope.pcapng` means the same |

With `-o tests/run` the files are `tests/run-A.pcapng`, `tests/run-B.pcapng`, `tests/run.capture.json` and so on.
No folder is made for each capture then, so take another name each time: when a file is there that would belong to
the capture, `capture` refuses to start. The one exception is `tests/run.table.bin` when it is the very table of
`--table`. Without `-o` the folder of a capture gets `-2`, `-3` and so on after its name when it exists.

There is no filter: a capture holds every frame that the port received undamaged. Frames that the capture
machine itself sends there are not in it. There is no option for a note; only the dialog of the viewer takes one.

While a file is copied, `.part` stands after its name. A `.part` file that a broken copy left behind
counts like the file itself, so `-o` is refused. Delete it.

**The recordings** are the files of the capture recorder, unchanged ([what is in
them](capture-recorder.md#what-is-in-the-file)). The capture analyzer, `scope-analyze`, judges the one of
network A or B against the configuration table ([analyzer.md](analyzer.md)). It can also compare the two with each
other (`--capture-a`, `--capture-b`), when they hold the readings of the card's clock, which the recorder writes
from its version 0.2.0 on. When the recorder of a port did not end well, `.failed` stands after the name, as in
`run-A.pcapng.failed`: this file has the frames up to that moment, but it is not whole. A recorder that wrote
nothing leaves no file.

`capture` also prints these lines from the agent's note on stdout when it has copied the recordings, before
the lines of the files, so that a script can keep them with the run (times in UTC, by the clock of the capture machine):

```
agent.toml sha256 9f86d081...
cards set 2026-12-20T10:15:00.120Z
port cap0: recorder started 2026-12-20T10:15:00.310Z
port cap0: recorder ended 2026-12-20T10:15:12.040Z
cards put back 2026-12-20T10:15:12.900Z
```

The first is of the configuration file as the agent read it at its start. The last is missing when a card
could not be put back. When the agent could not write its note, for example on a stalled disk, none of the lines
come, and `capture` says that the note is missing and that the viewer cannot line up A and B.

**Stopping.** At the first Ctrl-C, or after `--seconds`, `capture` stops the capture, fetches its
files, checks them and deletes the copies on the capture machine. When one cannot be copied, it removes what
it has copied, and the capture machine keeps everything. A second Ctrl-C aborts the fetch in the same way.
SIGTERM and SIGHUP (a closed terminal) count as a Ctrl-C, but a SIGTERM after a
Ctrl-C is the same stop, not a second one. Under `nohup` SIGHUP stays ignored. What commands of your
own get of a signal is told in "Commands of your own".

The agent stops the capture by itself when its recordings together have reached the maximum size
("Room on the disk" below). `capture` then says
`NAME reached the size limit set for it, 2000 MB: the agent stopped it` and fetches the files
as after any other stop.

A Ctrl-C before the capture has started ends `capture` at once, with exit status 1 and without a
file. When the agent was starting the capture at that moment, a short one may be left on the capture
machine, and `capture` says so. Inside `reserve` it stops that capture and fetches it instead.

**What it prints.** Progress goes to stderr. The result goes to stdout: the lines above, then one line for
each file, `wrote <path>: <n> frames, <n> bytes, sha256 <hex>` (the frames only for recordings and pcaps).
The recordings come last.

**Exit status.** 0 when the capture is here and nothing went wrong, with the commands of your own neither; frames that
were lost and counted do not change that: read the `drops` on stderr. It is 0 also for a capture that was stopped elsewhere before its
`--seconds` were over: what was recorded until then is whole, but shorter, and a line on stderr says
`NAME was stopped elsewhere (...)`. And it is 0 when the capture reached the size of `--max-size`, as you asked
for that end. 2 when the command line is wrong (an unknown option, a missing
one, a value that is not allowed). Else 1, with the reason in the last line on stderr. Nothing was recorded when
somebody else holds the End System: `capture` says who and why. In these cases what there is of the capture is
fetched all the same:

- a port failed during the capture, for example because the disk was full, or its lost frames are not known;
- a port has no recording, or somebody else copied it and deleted it first;
- a card could not be put back ("What happens to the cards");
- the capture reached the maximum size of the capture machine, and `--max-size` was not given: the capture
  may be shorter than you wanted;
- how the capture ended is no longer known (another capture of the End System has ended since);
- a pcap could not be made, or not in full;
- the command of `--run-after` failed.

When a recorder does not end at the stop, `capture` waits 10 s more for it. If it still runs then, the files stay
on the capture machine, and the status is 1 too.

### Commands of your own

One call can switch a board on, record it and switch it off. `./power` stands for your own program:

```
softes664-scope capture --host ssh://alice@capture-host --table es-1.bin --seconds 30 \
    --run-before './power on' --run-after './power off'
```

The order is always the same:

1. The End System is reserved. If somebody else has it, nothing runs.
2. The line of `--run-before` runs to its end. What it left running in the background goes on, and nothing waits for it.
3. When it has ended with 0 the capture starts. It ends by Ctrl-C, after `--seconds` or at its maximum size.
4. When the recording has ended, however it ended, the line of `--run-after` runs. The files are fetched
   meanwhile, and `capture` waits for the end of both.

The End System is free from the end of the recording on, so somebody else can start a capture of it while your second line
still runs. If you share the board with others, run `capture` inside `reserve` ("Sharing a capture machine"), which holds
it until all is done.

Neither runs while the capture records, so the link is up at the stop, when the recorder reads the counters of the
card. Each option also works alone.

**Without a capture** the second line runs all the same, as the board may be on: when the first line fails, when
you end it, when the agent refuses the start, or when the connection is lost while the first line runs. Only when there is no
first line does it not run then: nothing was switched on.

**When the connection is lost during the capture** the agent may still record for about a minute. So the second line waits
120 s; `capture` says so, and a second Ctrl-C ends the wait. In a reservation of `reserve` the capture can
go on for longer than that; the line runs after the 120 s all the same.

**Exit status**: 0 when the capture is good and here and both lines ended with 0, else 1. The last line on stderr names all that
went wrong, for example `the command before the capture ended with status 3; no capture was made`.

**Signals.** A Ctrl-C in the terminal reaches `capture` and the line that runs at the same time. A SIGTERM to
`capture` while the first line runs goes on to it, and no capture is made. The second line gets one only when a second
signal comes while it runs, the one that aborts the fetch too: the stop of the capture does not end the switching off. The
SIGTERM goes to one process alone. With several programs in the line that can be the `sh` around them, and the program
that runs at that moment goes on; put them into a script of their own that ends what it has started.

`sh` runs the lines on the computer where you typed them, in the folder you are in, with the input and output of
`capture`. `SCOPE_RESERVATION` is passed on as `capture` got it: the reservation that `capture` takes by itself is
not given to them.

#### In the viewer

Under "More options" of the capture dialog, "Run before capture" and "Run after capture" take the same two lines. The
order is the one above, and so is the rule for what runs without a capture.

While a script runs, a window in front of all else shows its name, how long it has been running and what it writes.
It closes by itself when the script ends with 0. "Cancel" ends the script and all it has started: with a SIGTERM, and with a
SIGKILL when something of it is still there 5 s later. After a Cancel of the first script no capture is made. Nothing else
ends a script that hangs, but a lost connection the first one.

When a script fails or you cancel it, the window stays and says so, for example
`The script failed: exit status 3. No capture was made.` The second script still runs then, in the same window, and "Close" comes
when it has ended.

- **What you type** is a line for `sh`, on the computer where the viewer runs. Give your script by its full path,
  `~/work/es-1/on.sh` or `/opt/es-1/on.sh`: it runs in its own folder and finds the files beside
  it. A relative path as `./on.sh` is refused. A line that begins otherwise, as `make on`, `python3 ~/work/es-1/on.py` or
  `cd ~/work/es-1 && ./on.sh`, runs in your home folder.
- **`PATH`** and the other variables are those of the viewer. A viewer that you started from the Finder or the Dock has not
  what your shell sets up. When the window says `command not found`, give the program by its full path.
- **No input.** A program that asks for a password gets none: it fails or hangs.
- **The output** is kept in the folder of the capture, as `20261220T101500Z-es-1.commands.log`. Without a capture it is
  `commands.log` in the folder of all captures, until the next Start with a command.
- **After "Disconnect" and when the connection is lost** during the capture, the second script waits for its end. If you do not
  connect again, it runs 120 s after the last answer of the capture machine, when the capture has surely ended.
- **The viewer cannot be closed** as long as a script is still to run or to end, also while the capture records. It says
  `The viewer stays open until the scripts have ended.` What it cannot refuse are "Quit" in the Dock, a logout, and Ctrl-C or the
  closed window of the terminal it was started from: a script that runs gets a SIGTERM then, and one that has not
  begun does not run, so the board may stay on. When the viewer crashes or is killed, a script that runs goes on.
- A program that leaves the process group of the script (`setsid`) is not reached by "Cancel".

## Where things are

| Path on the capture machine | What |
|---|---|
| `/usr/local/bin/softes664-scope` | the program |
| `/usr/local/bin/softes664-capture-agent` | the capture recorder |
| `/usr/local/bin/scope-analyze` | the capture analyzer, if you installed it |
| `/etc/softes664-scope/agent.toml` | the configuration |
| `/etc/softes664-scope/capture-recorder.conf` | the recorder's configuration: the models of card it can record with |
| `/run/softes664-scope/agent.sock` | the socket; it is there while the service runs |
| `/var/lib/softes664-scope/captures/` | captures that are not copied yet: their recordings and the agent's notes |

A capture is written on the capture machine. After the stop it is copied to your computer, the copies
are checked, and only then the files on the capture machine are deleted. When that does not happen, they
stay in `captures/`, for example when

- the copying fails or you cancel it (the viewer tries a failed copy again, see "From the viewer");
- `softes664-scope capture` is killed or loses its connection while it records, or you press Ctrl-C while
  it waits for the start;
- you quit the viewer during a capture and do not connect again within a minute, or the capture reaches its
  maximum size before you do;
- you quit the viewer after "Stop capture", before everything was copied;
- everything was copied, but could not be deleted there: `capture` warns `deleting NAME on the agent: ...`, and
  the viewer says `Deleting NAME on the capture machine: ...`;
- the connection was lost while the viewer started the capture, before it knew the name of the capture, and
  you did not connect again within a minute, or the capture reached its maximum size before you did.

Find the capture in the list by its time (UTC) and End System. Copy its recordings and the agent's note by hand,
and delete all its files when you have them:

```
ssh alice@capture-host ls -l /var/lib/softes664-scope/captures/
scp 'alice@capture-host:/var/lib/softes664-scope/captures/20261220T101500Z-es-1-[AB].pcapng*' \
    'alice@capture-host:/var/lib/softes664-scope/captures/20261220T101500Z-es-1.capture.json' .
ssh -t alice@capture-host 'cd /var/lib/softes664-scope/captures &&
    sudo rm 20261220T101500Z-es-1-[AB].pcapng* 20261220T101500Z-es-1.capture.json'
```

Put them into the folder of the capture on your computer, if it is there: the table lies in it already, since
`capture` and the viewer write it at the start. Else make a folder, and put the table there yourself under the
name `20261220T101500Z-es-1.table.bin`. Then open a recording.

**Names that end in `.failed`.** `...-A.pcapng.failed` is a recording whose recorder did not end well: it has the
frames until then, and the viewer opens it. When the agent was killed or crashed during a capture, the recordings
are hidden at first, as `.<name>-A.rec`. The next start of the service gives them such a name, and the log says
so; there is no note of the agent then. After `capture -o tests/run` a copied one belongs under the name
`tests/run-A.pcapng.failed`, beside the table.

**Room on the disk.** Every frame is on the capture machine once, in the recording, until the capture is copied.
The agent does not watch the free space, so look at `captures/` now and then, and delete what nobody needs. When
the disk is full, the recordings end there.

A capture that nobody stops does not grow without end: the agent stops it when its recordings of A and B together
have reached the maximum size, 2000 MB unless `max_capture_mb` in `agent.toml` says otherwise. It ends
as after any other stop, and the agent's note says that the maximum was reached. The maximum is for one capture,
not for the folder: several captures that lie there can take more together. The files also get a little larger than the maximum, since the agent looks
once a second and the recorders need a moment to end: at most about 28 MB for each second, with both networks at full
100 Mb/s. When the agent is busy with the start or the stop of another End System, it looks only after that.

With this unit every user of the capture machine can read the captures, not only the
group. If that is too much, run `sudo systemctl edit softes664-scope-agent`, write `[Service]` and below it
`StateDirectoryMode=0750`, and restart the service: then only the group can.

The log of the agent, with every line of its recorders, is in the journal:

```
sudo journalctl -u softes664-scope-agent
```

## Stop, restart, update

- `sudo systemctl stop softes664-scope-agent` and `restart` end a capture that runs. Its recordings are
  finished and stay in `captures/`, and the cards are put back.
- For a new version, see below.

### A new version

These steps are the same for every older version. What the new one changes for you is in its
[release note](https://github.com/softes664/softes664-scope/releases/latest).

1. **Renew the capture machine and your own computers together.** The viewer and `capture` work only with an agent of
   their own version. With another one the viewer says `Cannot connect.` and
   `The capture machine runs another version of softes664-scope.`, and `capture` ends with status 1 and names the two
   versions of the protocol.
2. On the capture machine, download the new archive, check it, unpack it and go into its folder, as in
   [step 1 of the installation](#1-the-programs), but install nothing yet. All that follows is done in this folder. Make
   two files ready there:
   - `agent.toml`: copy your own with `cp /etc/softes664-scope/agent.toml .`. Do not use `agent.example.toml`.
     If your unit starts the agent with `--config` and another file, take that one, here and in steps 5 and 6.
   - `capture-recorder.conf`: if you have added lines for cards of your own to the installed one, add them to the new
     one. Take no other line over.
3. Check the files together. Nothing is installed or stopped by this:

   ```
   ./softes664-scope agent --check --config agent.toml \
       --recorder softes664-capture-agent --recorder-config capture-recorder.conf
   ```

   It prints the ports, or what keeps the new agent from starting:
   - `unknown field` and the name of a key: this version does not know the key. Take its line out of `agent.toml`.
   - A port whose card the recorder cannot record with ("[The cards](#the-cards)"): take the port out of `agent.toml`.

   Check again until it prints the ports.
4. The machine needs what a new installation needs, and the check above does not look at all of it. See
   "[What you need](#what-you-need)"; `uname -r` shows your Linux version. If steps 4 and 6 of the installation are not
   done, do them now: "[The clocks of the ports](#4-the-clocks-of-the-ports)" and "[Quiet ports](#6-quiet-ports)". The
   second one changes the ports and can cut a capture that runs. So do it in the shell that this command opens, while
   nobody can record, and leave the shell with `exit`:

   ```
   softes664-scope reserve --all --why "quiet ports" -- sh
   ```

5. Keep the old files. There is no way back by itself: if the new version does not run, you install these again.

   ```
   mkdir old
   cp /usr/local/bin/softes664-scope /usr/local/bin/softes664-capture-agent \
       /etc/softes664-scope/agent.toml /etc/softes664-scope/capture-recorder.conf \
       /etc/systemd/system/softes664-scope-agent.service old/
   ```

   If your `agent.toml` names other places with `recorder` or `recorder_config`, copy these two from there. When `cp`
   says that another one is not there, an older version did not have it. That is no fault.

   Step 6 replaces the unit. Look whether you have changed the installed one yourself:

   ```
   diff /etc/systemd/system/softes664-scope-agent.service softes664-scope-agent.service
   ```

   Lines that begin with `<` are in the installed one. Those of them that you wrote yourself go into
   `sudo systemctl edit softes664-scope-agent` now, below the name of their section, such as `[Service]`. There they stay
   at every update. If you changed `ExecStart=`, write an empty line `ExecStart=` before yours. All other differences are
   those of the new version.
6. Install the files and restart the service. So as not to cut a capture of somebody else, do it inside a
   reservation of every End System, with the program that is installed. A capture or a reservation of somebody
   stops it before anything is changed:

   ```
   softes664-scope reserve --all --who "$USER" --why "new agent version" -- sh -c '
       test -f agent.toml &&
       sudo install -m 644 capture-recorder.conf agent.toml /etc/softes664-scope/ &&
       sudo install -m 755 softes664-capture-agent softes664-scope /usr/local/bin/ &&
       sudo install -m 644 softes664-scope-agent.service /etc/systemd/system/ &&
       sudo systemctl daemon-reload &&
       sudo systemctl restart softes664-scope-agent'
   ```

   If your `agent.toml` names other places with `recorder` or `recorder_config`, put these two files there instead.
   When `agent.toml` is not in the folder, the command ends without a word, with status 1, and installs nothing.

   The restart ends the agent and with it the reservation, so the line that the reservation is lost is expected there.
7. Look whether it serves: `softes664-scope status` prints `free`, or who uses it already. The agent can need 20 s to
   start. If it does not answer after that, see "[When it does not start](#when-it-does-not-start)".

   Then renew what else you have installed from the archive:
   - the analyzer: `sudo install -m 755 scope-analyze /usr/local/bin/`;
   - the traffic sender: run [its install script](traffic-sender.md#install) in this folder, with the same ports as
     before. Until then `softes664-scope send` may refuse to send.

`reserve` and `status` in these steps reach the agent at its default socket. When the running agent listens on another
one, add `--host unix://PATH` with its path; in `reserve` it stands before the `--`.

From a checkout, [`tools/deploy-agent.sh`](../CONTRIBUTING.md#on-a-capture-machine-of-your-own) does step 3, step 6
without the unit, and the `status` of step 7 over ssh. It keeps no old files.

## When it does not start

Read the reason in the log: `sudo journalctl -u softes664-scope-agent -n 20`.

A mistake in `agent.toml` ends the agent at once. When something is wrong with a card that is in the
machine, with the recorder or with the rights of the agent, the log names all of it and says
`not ready to record, looking again for 20 s`, since at a boot a driver or a right may come later than
the service. As soon as all is well the log says `ready to record now` and the agent goes on. Else it
ends after `still not ready to record after 20 s:` with the lines that are left, and the service stays
off until you start it again.

| The log says | What to do |
|---|---|
| `agent: /etc/softes664-scope/agent.toml: ...` | The configuration is missing, cannot be read or has a mistake; the rest of the line says which. Check it with `softes664-scope agent --check` |
| `...: port cap0: this network card is not supported (8086:10d3): its driver is ...` | The recorder cannot record with this driver ("The cards"). One such port keeps the agent from starting, for every End System. Name a port of another card, or take the `[[port]]` out |
| `...: port cap0: this network card is not set up for recording: card 8086:1516 has no line for mode adapter in ...` | This model of card was not checked: the recorder's configuration file has no line for it. Take the `[[port]]` out, or check the card and add its line ("The cards") |
| `...: port cap0: this is no PCI network card` | The interface is a virtual one or on another bus, such as USB. Name a port of a PCI card |
| `...: port cap0: this network card cannot be identified: ...` | The system does not tell the PCI ids of the card; the rest of the line says which file could not be read |
| `...: the recorder is not there: ...` | Install the recorder at this path, or name its place with `recorder` |
| `...: the recorder is not executable: ...`, or `agent: the agent may not run the recorder ...: Permission denied` | `sudo chmod 755` this file. When that does not help, its file system may be mounted with `noexec` |
| `...: the recorder cannot be looked at: ...: Permission denied` | The user `softes664-scope` may not enter a folder above the recorder. Install the recorder where every user may, as in `/usr/local/bin` |
| `...: /etc/softes664-scope/capture-recorder.conf: ...` | The recorder's configuration file cannot be read or has a mistake; the rest of the line says which |
| `agent: port cap0: its clock cannot be read: /dev/ptp1: Permission denied` | The agent may not read the clock of this card: do step 4, "The clocks of the ports". With `no clock` in the line the card has none: use another card |
| `agent: port cap0: rps_cpus of its first receive queue is not 0 and cannot be changed: ...`, or `rps_flow_cnt` | Something on this machine spreads the frames of the port over several processors, for example a tuning script. Switch that off for this port, and write 0 to the file named in the line |
| `agent: the right CAP_NET_ADMIN is missing`, or `CAP_NET_RAW`, or `the rights CAP_NET_RAW and CAP_NET_ADMIN are missing` | The unit does not give it: compare `AmbientCapabilities` with the unit in the archive |
| `agent: port cap0: waiting for the recorder of a former agent to end`, then `... may still run after 20 s: ...` | An agent before this one was killed, and a recorder it had started still runs. systemd starts the agent again. If the line comes back each time, look for the process with `ps -C softes664-captu` (the system cuts its name) and end it: its frames so far are kept |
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
| `port cap0 is not present on the host`; in the viewer `The capture was not started: the network card of Channel A is missing.` | The card was there when the agent started and is gone now |
| `port cap0: the recorder did not begin to record within 10 s` | The card or the disk of the capture machine is very slow, or the recorder hangs. Try again and look at the log |
| `stopped: ... is not finished: the recorder of port cap0 may still run: ...` at a stop, or `port cap0: a recorder may still run on it (...); try again when it has ended` at a start, or `es-1: its cards are not put back yet, as the recorder of port cap0 may still run` from `status`, `reserve` or a start | A recorder has not ended although it was told to, for example because the disk hangs. The agent touches neither its files nor the cards of that capture until it has ended, then does both by itself. If it does not end, restart the service: systemd ends the recorder too, but the cards stay as the capture had set them ("What happens to the cards") |
| `port cap0: the recorder refused: ...`; in the viewer `The capture was not started: the recorder refused Channel A.` | The recorder cannot record on this port, for the reason it gives ([the common ones](capture-recorder.md#when-it-refuses-or-aborts)). Record the other channel alone: in the viewer untick this one, with `capture` name the other (`--channel B`). Or remove the cause and, in the viewer, connect again: until then "Start capture" stays grey while the channel is ticked |
| `port cap0: its card does not support 100 Mb/s full duplex` | The card cannot run at the speed in the table. Use another card |
| `port cap0: the agent has no right to set its card` | The unit lacks `CAP_NET_ADMIN` |
| `This table is for 1000 Mb/s. Capture supports 10 and 100 Mb/s.` | The End System runs at a speed that cannot be captured |
| `End System es-1 is being captured (...); stop it first`; in the viewer `es-1 is being captured by another program.` | A capture of this End System runs that nobody has reserved. `softes664-scope status` shows it. By itself it ends only at its maximum size, and `softes664-scope` has no command to stop it: that is up to the program that started it. If that program is gone and you cannot wait, restart the service: this ends every capture that runs and keeps its files ("Stop, restart, update") |
| `traffic is being sent on port cap0, or was and is not put back yet` | The traffic sender uses this port. Wait for the end of the sending; when nobody sends, see [traffic-sender.md](traffic-sender.md#when-it-does-not-work) |
| `es-1 is reserved by WHO: WHY`; in the viewer `es-1 is in use by WHO: WHY.` | Somebody has reserved the End System. With `a capture` as the reason they record with `softes664-scope capture`, with `a capture in the viewer` in the viewer's dialog ("Sharing a capture machine"). `softes664-scope status` shows since when they hold it; ask them, or wait. When it is your own name after you started the viewer again, see "From the viewer" |
| in the viewer `Capture stops in 0:52. Connect to keep it.` | You disconnected or the connection was lost during your capture (then `The connection was lost.` stands above it). Connect again before the time is over to keep it. When the line names an address (`Connect to ssh://alice@capture-host to keep it.`), type that one: the capture is there |
| in the viewer `Capture stopped. Connect to get its file.` | The minute is over, or the copy after "Stop capture" did not come to its end (then `The file was not copied.` stands above it). Connect again before you quit the viewer: it copies the capture |
| in the viewer `If started, capture stops in 0:52. Connect to keep it.` | The connection was lost before the answer to "Start capture" came. Connect again before the time is over: a capture that has started goes on in the dialog. Later the line reads `If started, capture stopped. Its file is on the capture machine.` |
| in the viewer `If running, capture stops in 0:52. Connect to get its file.` | The connection was lost before the answer to "Stop capture" came. Connect again before you quit the viewer, also after the minute: it stops the capture if it still runs, and copies it |
| in the viewer `The capture was not stopped.` | The agent refused the stop, for the reason in the line below, and the capture goes on. Click "Stop capture" again. If that does not help, click "Disconnect", wait until the dialog says `Capture stopped. Connect to get its file.`, and connect again: this copies the capture |
| in the viewer `The capture was not started.` | The agent refused it, for the reason in the line below or under the End System |
| in the viewer `Capture ended early: softes664-scope on the capture machine stopped.` | The agent was killed or crashed during the capture. The recordings up to then are copied, with names that end in `.failed`, and open. The cards are as the capture had set them ("What happens to the cards") |
| in the viewer `Channel A has no recording.` | The recorder of this channel left no file, or its file could not get its name; the line below says why. The other channel is copied and opens |
| in the viewer `The capture failed.`, `The file was not copied.` and `a recorder on the capture machine has not ended yet.` | The recorder still ran 10 s after the stop. Connect again a little later: the viewer then copies the capture |
| in the viewer `The file was not copied. It stays on the capture machine.` or `Cancelled. The file stays on the capture machine.` | The viewer does not try again: the copy failed twice, or you cancelled it. The line below a failure says why. Copy the capture by hand ("Where things are") |
| in the viewer `The capture ended while this program was not connected.` | You connected again after the minute. What was recorded until the end is copied as usual. With `The file is no longer on the capture machine.` somebody has copied or deleted it meanwhile |
| in the viewer `A capture may have been recorded.` and `If so, its file is on the capture machine.` | The viewer does not know the name of the capture: the connection was lost while it was being started, or it may have reached its maximum size after you had quit the viewer. Look in `captures/` for the files of that time ("Where things are") |
| in the viewer `The capture machine runs another version of softes664-scope.` | The agent is older than the viewer or newer. Install the same version on both ("Stop, restart, update") |
| `...; the agent ends the capture NAME within about a minute and keeps its files` | `capture` lost its connection while it recorded. What was recorded until then is on the capture machine: copy it by hand ("Where things are") |
| `NAME was stopped elsewhere (...)` | The reservation ended before your `capture` stopped by itself, for example because your computer slept for more than 60 s. What was recorded until then is copied as usual |
| `NAME reached the size limit set for it, 2000 MB: the agent stopped it`; in the viewer `Capture stopped: it reached the size limit set for it, 2000 MB.` | The recordings of A and B together had reached the maximum size set for this capture, so the agent ended it. The files are copied as after any other stop. To record more, set a larger one: `--max-size`, or "Maximum size, MB" under "More options" in the viewer. With `--max-size` the status is 0, unless something else went wrong |
| `the size limit set by the capture machine, 2000 MB, ended the capture (--max-size gives another)` and exit status 1 | You gave no `--max-size`, so the maximum of the capture machine counted. The files were fetched as after any other stop. For a longer capture give `--max-size`, or change `max_capture_mb` in `agent.toml` (step 3 of the installation) |
| in the viewer `The script failed: command not found.` | `sh` did not find the program, or the folder of the script is not there. Give the full path; `PATH` is that of the viewer ("Commands of your own") |
| `the command before the capture ended with status 3; no capture was made` | The line of `--run-before` failed, so nothing was recorded; what it printed stands above. The line of `--run-after` ran ("Commands of your own") |
| `the reservation ... has ended` | The reservation your command ran in is lost: the `reserve` around it was killed, lost its connection, or the agent restarted. Run it again |
| `the reservation ... does not hold es-1` | Your command runs in a reservation of other End Systems (`SCOPE_RESERVATION`). Reserve es-1 as well in the outer `reserve` |
| `the reservation ... of SCOPE_RESERVATION is not held (it has ended)` | A `reserve` inside a command found the outer reservation gone: see `the reservation ... has ended` |
| `the reservation ... of SCOPE_RESERVATION holds es-1, not es-2` | A `reserve` inside a command asks for an End System that the outer `reserve` does not hold. Add it there |
| `agent: port cap0: the recorder stopped: ...` during a capture; in the viewer `Channel A stopped recording early: later frames are missing.` | The recording of this channel ended before you stopped the capture; the reason is in the same line or below it ([the common ones](capture-recorder.md#when-it-refuses-or-aborts)). With `the driver restarted the port` or `the clock of the card moved` the port was not quiet: see step 6 of the installation. The other channel went on, and the capture is copied and opens as usual; `capture` ends with status 1 |
| `drops: cap0 unknown`; in the viewer `Channel A: lost frames are not known.` | This channel was recorded until you stopped the capture, but its recorder did not end well, for the reason in the line beside it, so nobody knows how many frames it lost. With `the carrier is absent at the end read` the link was down at the stop: stop the capture before you switch the End System off. The capture is copied and opens as usual; `capture` ends with status 1 |
| `stopped: ... is finished and kept, but port cap0: ...` and exit status 1; in the viewer `The capture machine could not restore network card cap0.`, `... could not switch off network card cap0.` or `... could not check network card cap0.`, the reason, and `The capture was saved to this computer.` | The capture is whole and copied, but a card could not be put back: see "What happens to the cards" |
| `port cap0 has no recording: ...` | The recorder of this port left no file, or its file could not get its name, for the reason given. In the second case it is on the capture machine: hidden, or under its name, `...-A.pcapng` or `...-A.pcapng.failed`, when that came late ("Where things are") |
| `a recorder on the capture machine has not ended yet; the files of ... stay on the agent` | The recorder still ran 10 s after the stop. When it has ended, copy the files by hand ("Where things are") |
| `no recording of channel A is on the agent`; in the viewer `The capture machine lists no recording of Channel A.` | Somebody else has copied it and deleted it there, or the agent cannot open it now. The other channel is copied and opens, and nothing is deleted on the capture machine: look in `captures/` there ("Where things are") |
| `no pcap of channel A: ...`, or `... ends early: ...` | The recordings are here, but the pcap could not be made, or the recording is cut and the pcap has the frames before that |
| `the agent's note of ... is missing` | The agent could not write it in time, as when its disk stalls; the reason stands behind it when it is known. The capture is good, but the viewer cannot put A and B on one clock. The status stays 0 |
| `not every channel has a recording` | The reason for the channel is in the last line |
| the capture has no frames | The channel has no link: look at the cable, at the power of the End System, and at the speed in the table |

**The card is missing at every boot.** The service may start before the card is there. The agent does
not wait for such a card: it starts without it and then refuses its captures. Make the service wait for
the port: run `sudo systemctl edit softes664-scope-agent`, write the lines below, and repeat the
two names for each port.

```
[Unit]
Wants=sys-subsystem-net-devices-cap0.device
After=sys-subsystem-net-devices-cap0.device
```

What the viewer and the agent say to each other is described in
[agent-protocol.md](agent-protocol.md).
