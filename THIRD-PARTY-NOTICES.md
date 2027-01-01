# Third-party notices

softes664-scope is licensed under the Apache License, Version 2.0 (`LICENSE`, `NOTICE`). This file
names what the project did not write: first the third-party content inside this repository, then
what a release archive bundles. It is written by hand. Nothing here says whether those licences
suit your use.

## 1. Third-party content in this repository

None. The sources, tests, test captures and documentation are the project's own. Its code and
documents name ARINC 664 Part 7 and pcapng structures by reference only; no text of those
standards is included.

## 2. What a release archive bundles

Every archive holds two programs:

- `softes664-scope` is built from the project's crates and the Rust crates they depend on, as
  `Cargo.lock` pins them for the release;
- `scope-analyze`, the capture analyzer, holds no crate but the project's own.

The archive for static Linux (musl) holds three more, pinned in the same file:

- `softes664-capture-agent`, the capture recorder, is built from one crate of the project and the
  crate `libc`;
- `softes664-traffic-sender`, the traffic sender, and `scope-traffic`, the traffic generator, are
  built from crates of the project and some of the Rust crates that `softes664-scope` in the same
  archive is built from, and no others.

The crates that are not the project's own are released under these licences, several of them as a
choice between two or three:

- Apache-2.0, MIT, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, BSL-1.0 and Unicode-3.0;
- OFL-1.1 and the Ubuntu Font Licence 1.0, for the fonts that the viewer's GUI library (egui,
  through its crate `epaint_default_fonts`) embeds in the binary. In the archive for static
  Linux (musl) `softes664-scope` is built without the viewer and carries no fonts.

Many of these licences ask for their text and the authors' copyright notices to travel with the
binary. Every archive therefore carries `THIRD-PARTY-LICENSES.html`, generated from the crates
themselves when the archive is built: each licence's full text, with the crates and versions it
covers. The other programs of an archive hold no crate that is missing there.

The list of licences above is the allowlist of `deny.toml`; a dependency under any other licence
fails the project's checks.
