// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The form of the scenario file: its fields, the kinds of change and the range of each value.

use std::ops::RangeInclusive;

use scope_core::frame::Net;
use toml::Value;

use super::super::faults::{self, MOST_MESSAGE, Nets};
use super::super::file::hex_bytes;
use super::{Edit, How, LATEST_NS, Place, What};

/// The kinds of change, as a file names them.
const KINDS: [&str; 10] = [
    "drop", "shift", "repeat", "sn", "bytes", "length", "fcs_bad", "message", "silent", "restart",
];
/// Bytes of the FCS, which `len_with_fcs` counts.
const FCS_BYTES: u16 = 4;

/// The items of `change` in the fields of a scenario file, one at least.
pub(super) fn changes_of(mut file: Fields) -> Result<Vec<Value>, String> {
    file.number::<i64>("format", 1..=1)?;
    if let Some(title) = file.0.remove("title") {
        let title = title.as_str().ok_or("title is no text")?;
        if title.contains(['\n', '\r']) {
            return Err("title is not one line".into());
        }
    }
    let list = match file.0.remove("change") {
        None => Vec::new(),
        Some(Value::Array(list)) => list,
        Some(_) => return Err("change is not written as [[change]]".into()),
    };
    file.none_left()?;
    if list.is_empty() {
        return Err("the scenario file has no change".into());
    }
    Ok(list)
}

/// Reads one item of `change`.
pub(super) fn edit(item: Value) -> Result<Edit, String> {
    let Value::Table(fields) = item else {
        return Err("it is not written as [[change]]".into());
    };
    let mut f = Fields(fields);
    let kind = f.text("kind", &KINDS)?;
    let what = match kind.as_str() {
        "silent" => {
            let from_ns = f.number("from_ns", 0..=i64::MAX)?;
            What::Silent {
                net: f.nets()?,
                from_ns,
                to_ns: f.number("to_ns", from_ns.saturating_add(1)..=i64::MAX)?,
            }
        }
        "restart" => {
            let lost_net = match f.0.contains_key("lost_net") {
                true if f.text("lost_net", &["A", "B"])? == "A" => Some(Net::A),
                true => Some(Net::B),
                false => None,
            };
            What::Restart {
                at_ns: f.number("at_ns", 0..=i64::MAX)?,
                gap_ns: f.number("gap_ns", 0..=LATEST_NS)?,
                lost: (lost_net, f.some_number("lost", 1..=u32::MAX.into())?),
            }
        }
        _ => {
            let count = if f.0.get("count").and_then(Value::as_str) == Some("rest") {
                f.0.remove("count");
                None
            } else {
                Some(f.some_number("count", 1..=u32::MAX.into())?.unwrap_or(1))
            };
            let place = Place {
                net: f.nets()?,
                vl: f.number("vl", 0..=u16::MAX.into())?,
                nth: f.number("nth", 0..=u32::MAX.into())?,
                count,
            };
            What::Frames(place, how(&kind, &mut f)?)
        }
    };
    f.none_left()?;
    Ok(Edit { kind, what })
}

/// What a change of `kind`, one that names frames of a VL, does by its fields `f`.
fn how(kind: &str, f: &mut Fields) -> Result<How, String> {
    Ok(match kind {
        "drop" => How::Drop,
        "shift" => How::Shift(f.number("ns", 1..=i64::MAX)?),
        "repeat" => How::Repeat(f.number("ns", 1..=i64::MAX)?),
        "sn" => How::Sn(f.number("value", 0..=u8::MAX.into())?),
        "bytes" => {
            let at = f.number("at", 0..=u16::MAX.into())?;
            let hex = f.take("hex")?;
            let hex = hex.as_str().and_then(hex_bytes).ok_or(
                "hex is not bytes of two hexadecimal digits, one space between bytes or none",
            )?;
            let keep_checksum = match f.0.remove("keep_checksum") {
                None => false,
                Some(v) => v.as_bool().ok_or("keep_checksum is not true or false")?,
            };
            let places = faults::places(at, &hex, keep_checksum).map_err(|c| c.to_string())?;
            How::Bytes {
                places,
                hex,
                keep_checksum,
            }
        }
        "length" => How::Length(f.number::<u16>("len_with_fcs", 64..=1518)? - FCS_BYTES),
        "fcs_bad" => How::FcsBad,
        "message" => How::Message(f.number("len", 1..=MOST_MESSAGE.into())?),
        _ => return Err(format!("unknown kind {kind:?}")),
    })
}

/// The fields of the file or of a change that are not read yet.
pub(super) struct Fields(pub(super) toml::Table);

impl Fields {
    /// The value of `key`.
    fn take(&mut self, key: &str) -> Result<Value, String> {
        self.0.remove(key).ok_or(format!("{key} is missing"))
    }

    /// The whole number of `key`, in `range`.
    fn number<T: TryFrom<i64>>(
        &mut self,
        key: &str,
        range: RangeInclusive<i64>,
    ) -> Result<T, String> {
        let n = self.some_number(key, range)?;
        n.ok_or(format!("{key} is missing"))
    }

    /// The same for a key that may be left out.
    fn some_number<T: TryFrom<i64>>(
        &mut self,
        key: &str,
        range: RangeInclusive<i64>,
    ) -> Result<Option<T>, String> {
        let Some(value) = self.0.remove(key) else {
            return Ok(None);
        };
        let n = value.as_integer().filter(|n| range.contains(n));
        if let Some(n) = n.and_then(|n| T::try_from(n).ok()) {
            return Ok(Some(n));
        }
        let expected = match (*range.start(), *range.end()) {
            (least, i64::MAX) => format!("{least} or more"),
            (least, most) if least == most => least.to_string(),
            (least, most) => format!("{least} to {most}"),
        };
        Err(format!("{key} = {}, expected {expected}", shown(&value)))
    }

    /// The text of `key`, one of `words`.
    fn text(&mut self, key: &str, words: &[&str]) -> Result<String, String> {
        let value = self.take(key)?;
        match value.as_str() {
            Some(s) if words.contains(&s) => Ok(s.to_owned()),
            _ => Err(format!(
                "{key} = {}, expected one of {}",
                shown(&value),
                words.join(", ")
            )),
        }
    }

    /// The networks of `net`.
    fn nets(&mut self) -> Result<Nets, String> {
        Ok(match self.text("net", &["A", "B", "both"])?.as_str() {
            "A" => Nets::A,
            "B" => Nets::B,
            _ => Nets::Both,
        })
    }

    /// Checks that every key was read.
    fn none_left(&self) -> Result<(), String> {
        match self.0.keys().next() {
            Some(key) => Err(format!("unknown key {key:?}")),
            None => Ok(()),
        }
    }
}

/// `value` as an error shows it.
fn shown(value: &Value) -> String {
    match value {
        Value::Integer(n) => n.to_string(),
        Value::String(s) => format!("{s:?}"),
        other => format!("a value of type {}", other.type_str()),
    }
}
