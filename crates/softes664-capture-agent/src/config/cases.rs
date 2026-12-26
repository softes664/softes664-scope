// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Configuration files of the tests: the base file CFG-1, the malformed variants of
//! TVP-CAPAG-002 and the repeated pair of TVP-CAPAG-004. The tests of the binary read this file
//! too, so it holds only what both use.

/// CFG-1, the base file: the card of the port, 8086:1521, in both modes and another card,
/// 8086:150e, in mode adapter.
pub const CFG_1: &str = "\
card=8086:1521 mode=adapter stamp_acc_ns=2000 timebase_ppb=5000 evidence=TVP-CAPAG/test
card=8086:1521 mode=host stamp_acc_ns=50000 timebase_ppb=5000 evidence=TVP-CAPAG/test
card=8086:150e mode=adapter stamp_acc_ns=3000 timebase_ppb=6000 evidence=TVP-CAPAG/test
";

/// The fourth line of TVP-CAPAG-004: the card and the mode of the first, another accuracy.
pub const REPEATED: &str =
    "card=8086:1521 mode=adapter stamp_acc_ns=2500 timebase_ppb=5000 evidence=TVP-CAPAG/test\n";

/// A file that is not of the form.
pub struct Malformed {
    /// The letter of TVP-CAPAG-002.
    pub letter: char,
    /// The whole file.
    pub text: String,
    /// The line at fault, counted from 1.
    pub line: usize,
    /// A word the cause must hold.
    pub word: &'static str,
}

/// The variants (a) to (p) of TVP-CAPAG-002, each CFG-1 with one change.
pub fn malformed() -> Vec<Malformed> {
    let long = format!("evidence={}\n", "x".repeat(65));
    // The letter, the text replaced (its first place), the new text, the line and the word.
    let changes: [(char, &str, &str, usize, &'static str); 15] = [
        ('b', "\n", "\r\n", 1, "evidence"),
        ('c', " mode", "  mode", 1, "mode"),
        (
            'd',
            "card=8086:1521 mode=adapter",
            "mode=adapter card=8086:1521",
            1,
            "card",
        ),
        ('e', "8086:150e", "8086:ABCD", 3, "card"),
        (
            'f',
            "stamp_acc_ns=2000",
            "stamp_acc_ns=02000",
            1,
            "stamp_acc_ns",
        ),
        (
            'g',
            "stamp_acc_ns=2000",
            "stamp_acc_ns=1000001",
            1,
            "stamp_acc_ns",
        ),
        (
            'h',
            "timebase_ppb=5000",
            "timebase_ppb=100001",
            1,
            "timebase_ppb",
        ),
        ('i', "evidence=TVP-CAPAG/test\n", &long, 1, "evidence"),
        ('j', "TVP-CAPAG/test", "TVP-CAPAG#test", 1, "evidence"),
        ('k', "mode=adapter", "mode=hardware", 1, "mode"),
        ('l', "\n", "\n\n", 2, "card"),
        ('m', "\n", "\n# comment\n", 2, "card"),
        ('n', "test\n", "test speed=1000\n", 1, "evidence"),
        ('o', " timebase_ppb=5000", "", 1, "timebase_ppb"),
        ('p', "evidence=TVP-CAPAG/test", "evidence=", 1, "evidence"),
    ];
    let unended = Malformed {
        letter: 'a',
        text: CFG_1.trim_end().to_owned(),
        line: 3,
        word: "line feed",
    };
    let changed = changes.map(|(letter, old, new, line, word)| Malformed {
        letter,
        text: CFG_1.replacen(old, new, 1),
        line,
        word,
    });
    std::iter::once(unended).chain(changed).collect()
}
