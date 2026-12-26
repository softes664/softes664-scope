<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# softes664-scope

softes664-scope shows the frames of an ARINC 664 Part 7 End System on a time axis, beside the times at which
they are due by its configuration table. You see which frame left when, which came late or not at all, and what
is in it.

ARINC 664 Part 7 is a standard for Ethernet networks in aircraft, where data travels on virtual links (VLs).
The program is made for [softes664](https://github.com/softes664/softes664), an End System in software.

![The viewer: frames of three virtual links beside their times in the table](.github/readme/viewer.png)

## Install

Download the archive for your computer from
[Releases](https://github.com/softes664/softes664-scope/releases/latest); the table there says which one. Then
unpack it.

There is no Windows version. In the unpacked folder:

```sh
sudo mkdir -p /usr/local/bin
sudo install -m 755 softes664-scope scope-analyze /usr/local/bin/
```

The macOS programs are not signed. If macOS refuses to start one:

```sh
sudo xattr -d com.apple.quarantine /usr/local/bin/softes664-scope /usr/local/bin/scope-analyze
```

To build it yourself, see [CONTRIBUTING.md](CONTRIBUTING.md#build-from-source).

## Try it without a board

On a Mac or a Linux desktop:

```sh
curl -LO https://github.com/softes664/softes664-scope/raw/main/tests/data/sabre_tx100.scope.pcapng
softes664-scope view sabre_tx100.scope.pcapng
```

Blue is a frame, the triangle above it its time in the table, green the delay allowed after that time. Zoom with
the buttons − and +, and click a frame to see its fields and bytes. The keys `1` and `2` set two markers
and show the time between them. The [viewer guide](docs/guide.md) explains the rest.

`softes664-scope info FILE` prints a summary without a window.

## Record your own End System

You need

- a Linux machine with a network card that stamps every received frame itself. These models were checked and
  can be used: Intel I340, I350 and I210. Another model with the driver `igb` has to be checked first, and other
  drivers are not supported: [The cards](docs/agent-service.md#the-cards);
- the configuration table that the End System runs.

Install the capture agent on that machine once: [The capture agent](docs/agent-service.md). Then, on your own
computer, with `my.bin` the table and `alice@capture-host` your login on the Linux machine:

```sh
softes664-scope capture --host ssh://alice@capture-host --table my.bin --seconds 10
softes664-scope view FILE
```

The last line that `capture` prints names the `FILE`; it lies in `Documents/softes664-scope/captures/` of your home
folder. On the Linux machine itself the address is `--host unix:///run/softes664-scope/agent.sock`.

Or click "Capture…" in the viewer: it copies the file to the same folder and opens it.

## Judge a capture

`scope-analyze`, in the same archive, checks a recording of network A against the configuration table: every frame,
its place in the schedule and its time. A recording that it can judge ends with `PASS` or `FAIL`. It is an aid for
development. It is not a qualified tool, and its verdict is no evidence for a certification. Its verdict holds only
when the End System sends in every slot of the table. [The capture analyzer](docs/analyzer.md) says how to get such a
recording.

## More

- [Viewer guide](docs/guide.md) and [file format](docs/file-format.md)
- [Release notes](docs/release-notes/0.2.0.md)
- Questions and faults: <https://github.com/softes664/softes664-scope/issues>
- Working on the code: [CONTRIBUTING.md](CONTRIBUTING.md)

## Licence

Apache License 2.0, see [LICENSE](LICENSE), [NOTICE](NOTICE) and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

ARINC 664 Part 7 is the name of a standard of ARINC Industry Activities (SAE ITC). This project is an independent
implementation. It is not affiliated with, sponsored or endorsed by ARINC, SAE ITC or any aircraft or equipment
maker.
