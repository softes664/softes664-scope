// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The dictionary of the analyzer: what its codes mean, the classes of the codes, and which bytes of a
//! frame a field names. Three tables of one version, read by the names of their columns.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::sync::LazyLock;

use super::Kind;
use super::lines::{Form, PlaceForm, whole};

const REASONS: &str = include_str!("../../../scope-analyze/dictionary/reasons.tsv");
const WORDS: &str = include_str!("../../../scope-analyze/dictionary/words.tsv");
const FIELDS: &str = include_str!("../../../scope-analyze/dictionary/fields.tsv");

/// Why a table of the dictionary cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictionaryError {
    /// The table: `reasons`, `words` or `fields`.
    pub table: &'static str,
    /// Its line, from 1.
    pub line: usize,
    /// What is wrong there.
    pub what: &'static str,
}

impl fmt::Display for DictionaryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.tsv line {}: {}", self.table, self.line, self.what)
    }
}

impl std::error::Error for DictionaryError {}

/// What a code means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeEntry {
    /// The kind of its reasons.
    pub kind: Kind,
    /// The requirement it belongs to, by its number.
    pub requirement: String,
    /// What it says, in a few words.
    pub description: String,
    /// The header fields it is about, by their names.
    pub fields: Vec<String>,
    /// Its values: key and form, in their order.
    pub values: Vec<(String, Form)>,
    /// The places at which it holds.
    pub(super) place: PlaceForm,
}

/// A class of codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassEntry {
    /// The word its codes begin with.
    pub word: String,
    /// Its name.
    pub name: String,
}

/// The codes, classes and fields of one version.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dictionary {
    version: u32,
    codes: BTreeMap<String, CodeEntry>,
    classes: Vec<ClassEntry>,
    /// Offset (−1: the last byte) and length of a field.
    fields: BTreeMap<String, (i32, usize)>,
}

impl Dictionary {
    /// The dictionary this program was built with.
    #[must_use]
    pub fn embedded() -> &'static Self {
        static EMBEDDED: LazyLock<Dictionary> =
            LazyLock::new(|| Dictionary::parse(REASONS, WORDS, FIELDS).unwrap_or_default());
        &EMBEDDED
    }

    /// Reads the three tables.
    ///
    /// # Errors
    /// [`DictionaryError`] for the first line that is not of the form, and for tables of different
    /// versions.
    pub fn parse(reasons: &str, words: &str, fields: &str) -> Result<Self, DictionaryError> {
        let reasons = Table::of("reasons", reasons)?;
        let words = Table::of("words", words)?;
        let fields = Table::of("fields", fields)?;
        for other in [&words, &fields] {
            if other.version != reasons.version {
                return Err(other.error(1, "another version than reasons.tsv"));
            }
        }
        Ok(Self {
            version: reasons.version,
            codes: codes(&reasons)?,
            classes: classes(&words)?,
            fields: field_places(&fields)?,
        })
    }

    /// Its version.
    #[must_use]
    pub fn version(&self) -> u32 {
        self.version
    }

    /// The meaning of `code`; `None` for one that this version does not have.
    #[must_use]
    pub fn code(&self, code: &str) -> Option<&CodeEntry> {
        self.codes.get(code)
    }

    /// The classes, in their order.
    #[must_use]
    pub fn classes(&self) -> &[ClassEntry] {
        &self.classes
    }

    /// The bytes of the field `name` in a frame of `len` bytes; `None` for one that ends beyond it.
    #[must_use]
    pub fn field_range(&self, name: &str, len: usize) -> Option<Range<usize>> {
        let &(offset, length) = self.fields.get(name)?;
        let from = match usize::try_from(offset) {
            Ok(from) => from,
            Err(_) => len.checked_sub(1)?,
        };
        let to = from.checked_add(length)?;
        (to <= len).then_some(from..to)
    }
}

/// The class of `code`: what stands before its number.
#[must_use]
pub fn class_of(code: &str) -> &str {
    code.rsplit_once('-').map_or(code, |(class, _)| class)
}

/// A table: its first line, the names of its columns, its rows.
struct Table<'a> {
    name: &'static str,
    version: u32,
    columns: Vec<&'a str>,
    rows: Vec<Vec<&'a str>>,
}

impl<'a> Table<'a> {
    fn of(name: &'static str, text: &'a str) -> Result<Self, DictionaryError> {
        let error = |line, what| DictionaryError {
            table: name,
            line,
            what,
        };
        let mut lines = text.lines();
        let version = lines
            .next()
            .and_then(|l| l.strip_prefix("softes664-"))
            .and_then(|l| l.strip_prefix(name))
            .and_then(|l| l.strip_prefix("/1 version="))
            .and_then(whole)
            .ok_or(error(1, "not the first line of this table"))?;
        let columns: Vec<&str> = lines
            .next()
            .ok_or(error(2, "no names of columns"))?
            .split('\t')
            .collect();
        let rows: Vec<Vec<&str>> = lines.map(|l| l.split('\t').collect()).collect();
        match rows.iter().position(|r| r.len() != columns.len()) {
            Some(i) => Err(error(i + 3, "another number of columns")),
            None => Ok(Self {
                name,
                version,
                columns,
                rows,
            }),
        }
    }

    fn error(&self, line: usize, what: &'static str) -> DictionaryError {
        DictionaryError {
            table: self.name,
            line,
            what,
        }
    }

    /// The place of the column `name` in a row.
    fn column(&self, name: &str) -> Result<usize, DictionaryError> {
        let at = self.columns.iter().position(|c| *c == name);
        at.ok_or(self.error(2, "a column is missing"))
    }

    /// The rows with their line numbers.
    fn rows(&self) -> impl Iterator<Item = (usize, &[&'a str])> {
        self.rows
            .iter()
            .enumerate()
            .map(|(i, r)| (i + 3, r.as_slice()))
    }
}

/// The words of a cell that lists them with commas; `none` has none.
fn listed(cell: &str) -> impl Iterator<Item = &str> {
    cell.split(',').filter(|w| *w != "none")
}

fn codes(table: &Table) -> Result<BTreeMap<String, CodeEntry>, DictionaryError> {
    let [code, kind, requirement, description, place, fields, values] = [
        table.column("code")?,
        table.column("kind")?,
        table.column("requirement")?,
        table.column("description")?,
        table.column("place")?,
        table.column("fields")?,
        table.column("values")?,
    ];
    let mut out = BTreeMap::new();
    for (line, row) in table.rows() {
        let wrong = |what| table.error(line, what);
        let value = |v: &str| {
            let (key, form) = v.split_once(':')?;
            Some((key.to_owned(), Form::of(form)?))
        };
        let entry = CodeEntry {
            kind: Kind::of(row[kind]).ok_or(wrong("unknown kind"))?,
            requirement: row[requirement].to_owned(),
            description: row[description].to_owned(),
            place: PlaceForm::of(row[place]).ok_or(wrong("unknown place"))?,
            fields: listed(row[fields]).map(str::to_owned).collect(),
            values: listed(row[values])
                .map(value)
                .collect::<Option<_>>()
                .ok_or(wrong("unknown form of a value"))?,
        };
        if out.insert(row[code].to_owned(), entry).is_some() {
            return Err(wrong("a code twice"));
        }
    }
    Ok(out)
}

fn classes(table: &Table) -> Result<Vec<ClassEntry>, DictionaryError> {
    let [field, word, name] = [
        table.column("field")?,
        table.column("word")?,
        table.column("name")?,
    ];
    let of_class = table.rows().filter(|(_, r)| r[field] == "class");
    let entry = |(_, r): (usize, &[&str])| ClassEntry {
        word: r[word].to_owned(),
        name: r[name].to_owned(),
    };
    Ok(of_class.map(entry).collect())
}

fn field_places(table: &Table) -> Result<BTreeMap<String, (i32, usize)>, DictionaryError> {
    let [name, offset, length] = [
        table.column("name")?,
        table.column("offset")?,
        table.column("length")?,
    ];
    let place = |(line, r): (usize, &[&str])| {
        let offset: Option<i32> = r[offset].parse().ok().filter(|&o| o >= -1);
        let length: Option<usize> = r[length].parse().ok();
        let place = offset.zip(length).ok_or(table.error(line, "no place"))?;
        Ok((r[name].to_owned(), place))
    };
    table.rows().map(place).collect()
}

#[cfg(test)]
mod tests;
