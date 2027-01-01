<!-- SPDX-FileCopyrightText: 2026 Konstantin Tarandevich -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- softes664-scope: capture and visualization tool of softes664 -->
# softes664-scope

softes664-scope records, checks, displays and generates network traffic of an ARINC 664 Part 7 End System.

- **Record:** the capture agent records networks A and B on a Linux machine. The network card timestamps each frame.
- **Check:** the analyzer compares the recording with the configuration table and finds missing, late and wrong frames.
- **View:** the viewer shows the frames on a time axis and marks the faults.
- **Generate:** the traffic generator makes test traffic from the configuration table, with faults if you want.
  The traffic sender sends it to an End System, each frame at its set time.

ARINC 664 Part 7 is a standard for Ethernet networks in aircraft. Its data travels on virtual links (VLs).
softes664-scope is made for [softes664](https://github.com/softes664/softes664), an End System in software.

![The viewer: networks A and B on the time axis, the list of faults on the right, the details of a frame below](.github/readme/viewer.png)

## Install

Download the archive for your computer from
[Releases](https://github.com/softes664/softes664-scope/releases/latest). There is no Windows version. Unpack it and
run in its folder:

```sh
sudo mkdir -p /usr/local/bin
sudo install -m 755 softes664-scope scope-analyze /usr/local/bin/
```

The macOS programs are not signed. If macOS refuses to start them:

```sh
sudo xattr -d com.apple.quarantine /usr/local/bin/softes664-scope /usr/local/bin/scope-analyze
```

You can also [build from source](CONTRIBUTING.md#build-from-source).

## Try the sample

On a Mac or a Linux desktop:

```sh
curl -LO "https://github.com/softes664/softes664-scope/raw/main/tests/data/sample/FS-04{-A.pcapng,-B.pcapng,.table.bin,.capture.json}"
softes664-scope view FS-04-A.pcapng
```

The sample is a generated recording with one fault: a frame of VL 17 is missing on both networks. The viewer starts the
analyzer and lists the faults on the right. Press `N` to go to the first one:

- blue box: a frame
- triangle: a scheduled time from the table
- dashed red outline: the missing frame
- red box: the next frame, its sequence number shows the gap

Zoom with − and +. Click a frame to see its bytes. Press `1` and `2` to set two markers and measure the time between
them. The [viewer guide](docs/guide.md) explains the rest.

## Record your own End System

You need:

- a Linux machine with a network card that timestamps every received frame. Tested: Intel I340, I350 and I210
  ([other cards](docs/agent-service.md#the-cards))
- the configuration table of the End System

Install the [capture agent](docs/agent-service.md) on the Linux machine once. Then record from your own computer:

```sh
softes664-scope capture --host ssh://alice@capture-host --table my.bin --seconds 10
softes664-scope view FILE
```

`my.bin` is the table and `alice@capture-host` your login on the Linux machine. The last line of `capture` names the
`FILE`. You can also click "Capture…" in the viewer.

Each capture has its own folder in `Documents/softes664-scope/captures/`. To share a capture, send the whole folder.

## Check a capture

The viewer runs the analyzer, `scope-analyze`, when a recording has its table. The analyzer checks the frames, their
order and their times, and compares networks A and B if both were recorded. The table must have format version 6.

The result is `PASS` or `FAIL`. It is valid only if the End System sends in every slot of the table. The
[analyzer](docs/analyzer.md) is a development aid, not a qualified tool. Its result is no evidence for certification.

## More

- [Traffic generator](docs/traffic-generator.md) and [traffic sender](docs/traffic-sender.md)
- [File format](docs/file-format.md)
- [Release notes](docs/release-notes/0.3.0.md)
- [Questions and bug reports](https://github.com/softes664/softes664-scope/issues)
- [Contributing](CONTRIBUTING.md)

## Licence

Apache License 2.0, see [LICENSE](LICENSE), [NOTICE](NOTICE) and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

ARINC 664 Part 7 is the name of a standard of ARINC Industry Activities (SAE ITC). This project is an independent
implementation. It is not affiliated with, sponsored or endorsed by ARINC, SAE ITC or any aircraft or equipment
maker.
