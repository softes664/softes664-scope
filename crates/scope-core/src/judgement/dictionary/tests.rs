// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;

#[test]
fn the_embedded_copy_is_whole() {
    let read = Dictionary::parse(REASONS, WORDS, FIELDS).unwrap();
    assert_eq!(&read, Dictionary::embedded());
    assert_eq!(read.version(), 3);
    let words: Vec<&str> = read.classes().iter().map(|c| c.word.as_str()).collect();
    assert_eq!(words.first(), Some(&"FILE"));
    assert!(read.codes.len() > 200);
    for (code, entry) in &read.codes {
        assert!(words.contains(&class_of(code)), "class of {code}");
        assert!(!entry.description.is_empty(), "description of {code}");
        for field in &entry.fields {
            assert!(read.fields.contains_key(field), "field {field} of {code}");
        }
    }
}

#[test]
fn a_code_has_its_fields_and_values() {
    let d = Dictionary::embedded();
    let of = |code: &str| {
        let e = d.code(code).unwrap();
        let values = e.values.iter().map(|(k, f)| (k.clone(), *f)).collect();
        (e.kind, e.fields.clone(), values)
    };
    let value = |k: &str, f| (k.to_owned(), f);
    let expected: (Kind, Vec<String>, Vec<(String, Form)>) = (
        Kind::Failure,
        vec!["eth.src".to_owned()],
        vec![value("found", Form::Mac), value("expected", Form::Mac)],
    );
    assert_eq!(of("ETH-001"), expected);
    let (kind, fields, values): (_, _, Vec<(String, Form)>) = of("SEQ-001");
    assert_eq!((kind, fields), (Kind::Failure, vec!["seq".to_owned()]));
    assert_eq!(values.last(), Some(&value("before", Form::Record)));
    let (_, fields, values): (_, _, Vec<(String, Form)>) = of("DUAL-006");
    assert_eq!(*fields, Vec::<String>::new());
    assert!(values.contains(&value("offset", Form::Number)));
    assert_eq!(d.code("NEW-001"), None);
}

#[test]
fn a_field_is_a_piece_of_the_frame() {
    let d = Dictionary::embedded();
    assert_eq!(d.field_range("ip.ttl", 60), Some(22..23));
    assert_eq!(d.field_range("seq", 60), Some(59..60));
    assert_eq!(d.field_range("seq", 0), None);
    assert_eq!(d.field_range("udp.checksum", 42), Some(40..42));
    assert_eq!(d.field_range("udp.checksum", 41), None);
    assert_eq!(d.field_range("no.such.field", 60), None);
}

const FEW_REASONS: &str = "softes664-reasons/1 version=2
code\tkind\trequirement\tdescription\tplace\tfields\tvalues
NEW-001\tfailure\tTOR-1\ta text\tframe\tseq\tfound:hex4
";
const FEW_WORDS: &str = "softes664-words/1 version=2
field\tword\tname\tmeaning
class\tNEW\tNew things\t-
when\talways\tAlways\t-
";
const FEW_FIELDS: &str = "softes664-fields/1 version=2
name\toffset\tlength\tmask
seq\t-1\t1\t0xff
";

#[test]
fn columns_are_found_by_their_names() {
    let few = Dictionary::parse(FEW_REASONS, FEW_WORDS, FEW_FIELDS).unwrap();
    assert_eq!(few.version(), 2);
    assert_eq!(few.classes().len(), 1);
    let moved = "softes664-reasons/1 version=2
more\tvalues\tfields\tplace\tdescription\trequirement\tkind\tcode
x\tfound:hex4\tseq\tframe\ta text\tTOR-1\tfailure\tNEW-001
";
    let moved = Dictionary::parse(moved, FEW_WORDS, FEW_FIELDS).unwrap();
    assert_eq!(moved, few);
}

#[test]
fn a_table_of_another_form_is_refused_with_its_line() {
    let line = |reasons: &str, words: &str, fields: &str| {
        let e = Dictionary::parse(reasons, words, fields).unwrap_err();
        (e.table, e.line)
    };
    let reasons = |from: &str, to: &str| {
        assert!(FEW_REASONS.contains(from));
        line(&FEW_REASONS.replacen(from, to, 1), FEW_WORDS, FEW_FIELDS)
    };
    assert_eq!(line("", FEW_WORDS, FEW_FIELDS), ("reasons", 1));
    assert_eq!(reasons("reasons/1", "reasons/2"), ("reasons", 1));
    assert_eq!(reasons("version=2", "version=02"), ("reasons", 1));
    assert_eq!(reasons("\tplace", "\tplaces"), ("reasons", 2));
    assert_eq!(reasons("\tfailure", "\tfault"), ("reasons", 3));
    assert_eq!(reasons("\tframe", "\tframes"), ("reasons", 3));
    assert_eq!(reasons(":hex4", ":hex5"), ("reasons", 3));
    assert_eq!(reasons("\ta text", ""), ("reasons", 3));
    let twice = format!("{FEW_REASONS}{}", FEW_REASONS.lines().last().unwrap());
    assert_eq!(line(&twice, FEW_WORDS, FEW_FIELDS), ("reasons", 4));
    let other = FEW_WORDS.replacen("version=2", "version=3", 1);
    assert_eq!(line(FEW_REASONS, &other, FEW_FIELDS), ("words", 1));
    let place = FEW_FIELDS.replacen("-1", "-2", 1);
    assert_eq!(line(FEW_REASONS, FEW_WORDS, &place), ("fields", 3));
}
