softes664-scope
===============

A desktop viewer for captures of an ARINC 664 Part 7 End System, made for softes664 (a software
End System). It shows a capture of the End System's links on a time axis against the schedule of
the configuration table the board ran, and it captures such runs through an agent on the capture
machine. The static (musl) build for Linux is the program for that machine and has no viewer.

This archive holds:

  softes664-scope             the program
  scope-analyze               the capture analyzer, a second program (below)
  README.txt                  this file
  LICENSE                     the licence (Apache License 2.0)
  NOTICE                      the copyright notice
  THIRD-PARTY-NOTICES.md      what the programs bundle from others, and under which licences
  THIRD-PARTY-LICENSES.html   the full licence texts and copyright notices of the bundled crates

The static (musl) archive for Linux also holds what the capture machine needs:

  softes664-capture-agent           the capture recorder, which the agent starts for each port
  capture-recorder.conf             the recorder's configuration file: the network cards it can
                                    record with
  agent.example.toml                an example of the agent's configuration
  softes664-scope-agent.service     the systemd unit of the agent

On the Releases page, the file SHA256SUMS-<platform> next to each archive holds its SHA-256
digest.


Install
-------

On a capture machine, go to "Linux, the static (musl) build" below. Elsewhere, put the programs on
your PATH, for example:

  sudo mkdir -p /usr/local/bin
  sudo install -m 755 softes664-scope scope-analyze /usr/local/bin/

macOS: the programs are not signed. If macOS refuses to start one after a download, remove the
quarantine mark once:

  sudo xattr -d com.apple.quarantine /usr/local/bin/softes664-scope /usr/local/bin/scope-analyze

Linux, the viewer build: it needs Ubuntu 24.04 or newer, or another system as new, and a desktop
session (X11 or Wayland) with OpenGL.

Linux, the static (musl) build: it has no viewer. It is the capture agent for the capture
machine, and it also runs pack, info, capture, reserve and status. The agent does not start
without the recorder and its configuration file, so a first install on the capture machine is:

  sudo install -m 755 softes664-scope softes664-capture-agent /usr/local/bin/
  sudo install -d -m 755 /etc/softes664-scope
  sudo install -m 644 capture-recorder.conf /etc/softes664-scope/
  sudo install -m 644 agent.example.toml /etc/softes664-scope/agent.toml
  sudo install -m 644 softes664-scope-agent.service /etc/systemd/system/

Then list your ports in /etc/softes664-scope/agent.toml. The agent also needs a user of its own
and the right to read the clocks of the ports: docs/agent-service.md of the repository (below)
has every step, and which network cards can record. On a machine that has an agent already, run
none of the install commands of this page: they replace its program and its configuration. Follow
"A new version" there.

The viewer on the capture machine itself: start softes664-scope from the folder of the other
Linux archive, and leave the program of the agent in /usr/local/bin as it is.


Use
---

  softes664-scope view CAPTURE.scope.pcapng    open a capture in the viewer (the static build
                                               only says that it has none)
  softes664-scope view CAPTURE.scope.pcapng --at MS --vl N
                                               open it on the frame of VL N nearest to MS ms
  softes664-scope info CAPTURE.scope.pcapng    print a text summary of the run
  softes664-scope info --json CAPTURE.scope.pcapng
                                               print the summary as JSON
  softes664-scope pack CASE.pcap               put a pcap, its configuration table and its console
                                               log into one capture file; finds them by their names,
                                               or takes them with --table and --log
  softes664-scope --help                       all subcommands
  softes664-scope pack --help                  the options of one of them

With no subcommand the program starts the viewer without a file; the static build then only says
that it has no viewer.

The capture analyzer checks a recording of network A against the configuration table and ends
with PASS or FAIL:

  scope-analyze --table TABLE.bin --capture RECORDING-A.pcapng --net A

It is an aid for development. It is not a qualified tool, and its verdict is no evidence for a
certification. docs/analyzer.md of the repository tells how to get such a recording.


More
----

The user guide, the file format, the agent's setup, the analyzer's description and the source
code are in the project's repository: https://github.com/softes664/softes664-scope
