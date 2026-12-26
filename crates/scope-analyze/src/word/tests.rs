// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Words a line shows as given and words it escapes, at both bounds of each range of TOR-TXCAP-113.

use super::*;

/// Asserts that a line shows `word` as given, also as a path.
fn as_given(word: &str) {
    assert!(shows_as_given(word.as_ref()), "{word:?}");
    assert!(!begins_unreadable(word.as_ref()), "{word:?}");
    assert_eq!(escaped(word.as_ref()), word);
    assert_eq!(escaped_path(word.as_ref()), word);
}

/// Asserts that a line shows `word` only as `form`, also as a path.
fn only_as(word: &OsStr, form: &str) {
    assert!(!shows_as_given(word), "{word:?}");
    assert_eq!(escaped(word), form);
    assert_eq!(escaped_path(word), form);
}

#[test]
fn tor_txcap_113_a_word_without_a_refused_character_is_shown_as_given() {
    for word in [
        "",
        "A",
        "t.bin",
        "/a b/~x",
        "é",
        "/x20",
        // Beside the control characters: U+0020, U+007E, U+00A0.
        " ",
        "~",
        "\u{a0}",
        // Separators and a mark of the text direction are no control characters.
        "a\u{2028}b\u{2029}\u{202e}",
        "\u{fffd}",
        "\u{10ffff}",
    ] {
        as_given(word);
    }
}

#[test]
fn tor_txcap_113_each_byte_of_a_control_character_is_escaped() {
    for (word, form) in [
        ("\u{0}", r"\x00"),
        ("t\n.bin", r"t\x0a.bin"),
        ("\t\r", r"\x09\x0d"),
        ("\u{1f}", r"\x1f"),
        ("\u{7f}", r"\x7f"),
        ("\u{80}", r"\xc2\x80"),
        ("a\u{85}b", r"a\xc2\x85b"),
        ("\u{9f}é", r"\xc2\x9fé"),
    ] {
        only_as(word.as_ref(), form);
    }
}

#[test]
fn tor_txcap_113_a_backslash_is_escaped_so_that_every_escape_is_one() {
    only_as(r"\".as_ref(), r"\x5c");
    only_as(r"t\x20.bin".as_ref(), r"t\x5cx20.bin");
    only_as("\\\n".as_ref(), r"\x5c\x0a");
}

#[cfg(unix)]
#[test]
fn tor_txcap_113_each_byte_that_is_not_utf8_is_escaped() {
    use std::os::unix::ffi::OsStrExt;
    for (word, form) in [
        (&b"t\xff.bin"[..], r"t\xff.bin"),
        // A C1 control byte without its lead byte, a sequence cut short, an overlong one, a
        // surrogate.
        (b"\x85", r"\x85"),
        (b"\xe2\x82.\xc3\xa9", r"\xe2\x82.é"),
        (b"\xc0\x8a", r"\xc0\x8a"),
        (b"\xed\xa0\x80", r"\xed\xa0\x80"),
        (b"\xffA\n", r"\xffA\x0a"),
    ] {
        only_as(OsStr::from_bytes(word), form);
    }
}

#[test]
fn tor_txcap_113_the_blank_after_a_leading_unreadable_is_escaped_in_a_path() {
    for (path, form) in [
        ("unreadable ", r"unreadable\x20"),
        ("unreadable table.bin", r"unreadable\x20table.bin"),
        ("unreadable  x y", r"unreadable\x20 x y"),
        ("unreadable unreadable x", r"unreadable\x20unreadable x"),
    ] {
        assert!(begins_unreadable(path.as_ref()), "{path:?}");
        assert_eq!(escaped_path(path.as_ref()), form);
        // The blank is escaped in a path only.
        assert!(shows_as_given(path.as_ref()), "{path:?}");
        assert_eq!(escaped(path.as_ref()), path);
    }
    let both = "unreadable a\nb";
    assert!(begins_unreadable(both.as_ref()));
    assert_eq!(escaped_path(both.as_ref()), r"unreadable\x20a\x0ab");
}

#[test]
fn tor_txcap_113_unreadable_elsewhere_in_a_path_is_shown_as_given() {
    for path in [
        "unreadable",
        "./unreadable table.bin",
        " unreadable x",
        "unreadable/x y",
        "unreadable\u{a0}x",
        "unreadable.bin x",
        "Unreadable x",
        "a/unreadable x",
        "x unreadable y",
    ] {
        as_given(path);
    }
}
