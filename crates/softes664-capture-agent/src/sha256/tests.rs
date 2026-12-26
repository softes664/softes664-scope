// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! SHA-256 against the examples of FIPS 180-4 and, over many lengths, the `sha2` crate.

use sha2::Digest as _;

use super::*;
use crate::test_util::Random;

/// The digest by the `sha2` crate.
fn reference(message: &[u8]) -> [u8; 32] {
    sha2::Sha256::digest(message).into()
}

/// Verifies: TOR-CAPAG-013 (holds)
#[test]
fn the_examples_of_the_standard() {
    // The example messages of FIPS 180-4 (one block, two blocks) and its long message.
    let million = vec![b'a'; 1_000_000];
    let examples: [(&[u8], &str); 4] = [
        (
            b"abc",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        (
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        ),
        (
            b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmn\
              hijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu",
            "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1",
        ),
        (
            &million,
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0",
        ),
    ];
    for (message, expected) in examples {
        assert_eq!(hex(&digest(message)), expected, "{} bytes", message.len());
    }
}

/// Verifies: TOR-CAPAG-013 (holds)
#[test]
fn every_length_up_to_200_bytes_as_the_reference() {
    // Every place of the padding in a block, one and two blocks of it.
    let message: Vec<u8> = (0..200).collect();
    for bytes in 0..=message.len() {
        assert_eq!(
            digest(&message[..bytes]),
            reference(&message[..bytes]),
            "{bytes} bytes"
        );
    }
}

/// Verifies: TOR-CAPAG-013 (holds)
#[test]
fn seeded_random_messages_as_the_reference() {
    let mut random = Random(0x0664);
    for _ in 0..500 {
        let bytes = usize::try_from(random.next() % 5000).unwrap();
        let message: Vec<u8> = (0..bytes).map(|_| random.next().to_le_bytes()[0]).collect();
        assert_eq!(digest(&message), reference(&message), "{message:02x?}");
    }
}

#[test]
fn hex_digits_are_lower_case_and_two_a_byte() {
    let mut digest = [0; 32];
    digest[0] = 0x0a;
    digest[31] = 0xf0;
    assert_eq!(hex(&digest), format!("0a{}f0", "0".repeat(60)));
}
