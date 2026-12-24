softes664-scope
===============

A desktop viewer for captures of an ARINC 664 Part 7 End System, made for softes664 (a software
End System). It shows a capture of the End System's links on a time axis against the schedule of
the configuration table the board ran, and it captures such runs through an agent on the capture
machine. The static (musl) build for Linux is the program for that machine and has no viewer.

This archive holds:

  softes664-scope             the program
  README.txt                  this file
  LICENSE                     the licence (Apache License 2.0)
  NOTICE                      the copyright notice
  THIRD-PARTY-NOTICES.md      what the program bundles from others, and under which licences
  THIRD-PARTY-LICENSES.html   the full licence texts and copyright notices of the bundled crates

On the Releases page, the file SHA256SUMS-<platform> next to each archive holds its SHA-256
digest.


Install
-------

Put the program on your PATH, for example:

  sudo mkdir -p /usr/local/bin
  sudo install -m 755 softes664-scope /usr/local/bin/

macOS: the program is not signed. If macOS refuses to start it after a download, remove the
quarantine mark once:

  sudo xattr -d com.apple.quarantine /usr/local/bin/softes664-scope

Linux, the viewer build: it needs Ubuntu 24.04 or newer, or another system as new, and a desktop
session (X11 or Wayland) with OpenGL.

Linux, the static (musl) build: it has no viewer. It is the capture agent for the capture
machine, and it also runs pack, info, capture, reserve and status. An example systemd unit and
configuration of the agent are not in this archive but in packaging/ of the repository (below);
docs/agent-service.md there tells how to install it.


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


More
----

The user guide, the file format, the agent's setup and the source code are in the project's
repository: https://github.com/softes664/softes664-scope
