// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! os-release files by the rules of os-release(5), and the text of `shb_os`.

use super::*;
use crate::test_util::OS_WITHOUT_VERSION;

fn driver() -> Driver {
    Driver {
        name: "igb".to_owned(),
        version: "7.0.0-14-generic".to_owned(),
        firmware: "1.63, 0x800009fa".to_owned(),
    }
}

/// NAME and VERSION of the file `text`.
fn fields(text: &str) -> (Option<String>, Option<String>) {
    let os = OsRelease::decode(text.as_bytes());
    (os.name, os.version)
}

/// Asserts that the assignment `NAME=value` gives `expected`.
fn assert_name(value: &str, expected: Option<&str>) {
    let (name, _) = fields(&format!("NAME={value}\n"));
    assert_eq!(name.as_deref(), expected, "{value:?}");
}

/// Verifies: TOR-CAPAG-014 (holds)
#[test]
fn the_text_holds_the_system_the_kernel_and_the_driver() {
    let file = "PRETTY_NAME=\"Ubuntu 26.04 LTS\"\nNAME=\"Ubuntu\"\nVERSION_ID=\"26.04\"\n\
                VERSION=\"26.04 LTS (Resolute Raccoon)\"\nID=ubuntu\n";
    assert_eq!(
        shb_os(
            &OsRelease::decode(file.as_bytes()),
            "7.0.0-14-generic",
            &driver()
        ),
        "Ubuntu 26.04 LTS (Resolute Raccoon); Linux 7.0.0-14-generic; \
         driver igb 7.0.0-14-generic firmware 1.63, 0x800009fa"
    );
}

/// Verifies: TOR-CAPAG-014 (holds)
#[test]
fn a_field_the_file_does_not_hold_is_left_out() {
    let rest = "Linux 7.0.0; driver igb 7.0.0-14-generic firmware 1.63, 0x800009fa";
    for (file, start) in [
        (OS_WITHOUT_VERSION, "TVP Linux; "),
        ("ID=tvp\nVERSION=\"1 (One)\"\n", "1 (One); "),
        ("ID=tvp\n", ""),
        ("", ""),
        ("NAME=\"\"\nVERSION=1\n", "1; "),
    ] {
        let os = OsRelease::decode(file.as_bytes());
        assert_eq!(
            shb_os(&os, "7.0.0", &driver()),
            format!("{start}{rest}"),
            "{file:?}"
        );
    }
}

/// Verifies: TOR-CAPAG-014 (holds)
#[test]
fn values_are_read_as_a_shell_reads_them() {
    for (value, expected) in [
        ("Fedora", "Fedora"),
        ("\"Debian GNU/Linux\"", "Debian GNU/Linux"),
        ("'Debian GNU/Linux'", "Debian GNU/Linux"),
        ("\"\"", ""),
        ("", ""),
        // Escapes: in double quotes only the four special characters lose their backslash.
        (r#""a \"b\" \$c \`d\` \\e \f""#, r#"a "b" $c `d` \e \f"#),
        (r#"'a \"b" \$c'"#, r#"a \"b" \$c"#),
        (r"a\ b\\c\d", r"a b\cd"),
        // What follows the value: blanks, a carriage return, a comment.
        ("\"a b\"  ", "a b"),
        ("\"a b\"\r", "a b"),
        ("a # b", "a"),
        ("a#b", "a#b"),
        ("\"a # b=c\"", "a # b=c"),
        ("\"Caf\u{e9}\"", "Caf\u{e9}"),
    ] {
        assert_name(value, Some(expected));
    }
}

/// Verifies: TOR-CAPAG-014 (holds)
#[test]
fn a_value_that_does_not_end_is_no_field() {
    for value in ["\"a", "'a", "\"a\\\"", "a\\", "\"a\\"] {
        assert_name(value, None);
    }
}

/// Verifies: TOR-CAPAG-014 (holds)
#[test]
fn comments_blank_lines_and_other_keys_are_passed_over() {
    let file = "\n# NAME=no\n  # VERSION=no\nXNAME=no\nNAME_X=no\nNAME =no\nname=no\nNAME\n\
                  NAME=yes\n\nVERSION='1'";
    assert_eq!(fields(file), (Some("yes".to_owned()), Some("1".to_owned())));
}

/// Verifies: TOR-CAPAG-014 (holds)
#[test]
fn the_last_of_a_field_given_twice_counts() {
    let file = "NAME=first\nVERSION=1\nNAME=\"second one\"\nVERSION='2'\n";
    assert_eq!(
        fields(file),
        (Some("second one".to_owned()), Some("2".to_owned()))
    );
}

/// Verifies: TOR-CAPAG-014 (holds)
#[test]
fn bytes_that_are_no_utf_8_are_replaced() {
    // The draft asks a writer for valid UTF-8 (draft-ietf-opsawg-pcapng-06, 3.6.3).
    let os = OsRelease::decode(b"NAME=\"a\xffb\"\n");
    assert_eq!(os.name.as_deref(), Some("a\u{fffd}b"));
}

/// Verifies: TOR-CAPAG-035 (holds), TOR-CAPAG-035 (fails)
#[test]
fn a_boot_id_has_five_groups_of_lower_case_digits() {
    const ID: &str = "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0";
    for text in [ID.to_owned(), format!("{ID}\n")] {
        assert_eq!(BootId::decode(&text).unwrap().to_string(), ID);
    }
    for text in [
        "",
        "\n",
        "0F1E2D3C-4B5A-6978-8796-A5B4C3D2E1F0",
        "0f1e2d3c-4b5a-6978-a5b4c3d2e1f0",
        "0f1e2d3c4b5a69788796a5b4c3d2e1f0",
        "0f1e2d3-c4b5a-6978-8796-a5b4c3d2e1f0",
        "0f1e2d3g-4b5a-6978-8796-a5b4c3d2e1f0",
        " 0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0",
        "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0\n\n",
        "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0-",
    ] {
        assert_eq!(BootId::decode(text), None, "{text:?}");
    }
}
