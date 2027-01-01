// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The forms of the lines of a result file and of the values in them.

use std::ops::Range;

use super::dictionary::Dictionary;
use super::placement::{Fits, Pair, PlacedFrame};
use super::{Kind, Place, Role, RunKind};
use crate::frame::Net;

/// Form of a value of a reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// A whole number.
    Number,
    /// The number of a frame in its recording, from 1.
    Record,
    /// A time in ns.
    Ns,
    /// A header field of one byte.
    Hex2,
    /// A header field of two bytes.
    Hex4,
    /// A header field of four bytes.
    Hex8,
    /// The number of a VL, written as [`Form::Hex4`].
    Vl,
    /// A MAC address.
    Mac,
    /// An IPv4 address.
    Ip,
    /// A stamp in seconds; `none` for one that is not known.
    Time,
}

impl Form {
    pub(super) fn of(word: &str) -> Option<Self> {
        Some(match word {
            "number" => Self::Number,
            "record" => Self::Record,
            "ns" => Self::Ns,
            "hex2" => Self::Hex2,
            "hex4" => Self::Hex4,
            "hex8" => Self::Hex8,
            "vl" => Self::Vl,
            "mac" => Self::Mac,
            "ip" => Self::Ip,
            "time" => Self::Time,
            _ => return None,
        })
    }

    /// Whether `value` has this form.
    pub(super) fn fits(self, value: &str) -> bool {
        match self {
            Self::Number | Self::Ns => signed(value).is_some(),
            Self::Record => record(value).is_some(),
            Self::Hex2 => hex(value, 2).is_some(),
            Self::Hex4 | Self::Vl => hex(value, 4).is_some(),
            Self::Hex8 => hex(value, 8).is_some(),
            Self::Mac => {
                let mut groups = value.split(':');
                value.len() == 17 && groups.all(|g| hex_digits(g, 2).is_some())
            }
            Self::Ip => {
                let byte = |v| whole(v).is_some_and(|v| v < 256);
                value.split('.').count() == 4 && value.split('.').all(byte)
            }
            Self::Time => value == "none" || seconds(value),
        }
    }
}

/// A whole number without a sign and without a leading zero.
pub(super) fn whole(word: &str) -> Option<u32> {
    let digits = word.bytes().all(|b| b.is_ascii_digit());
    let zero = word.len() > 1 && word.starts_with('0');
    (digits && !zero).then(|| word.parse().ok())?
}

/// A whole number with a minus sign below 0, never `-0`.
pub(super) fn signed(word: &str) -> Option<i64> {
    let digits = word.strip_prefix('-').unwrap_or(word);
    let zero = digits.starts_with('0') && word.len() > 1;
    let all = digits.bytes().all(|b| b.is_ascii_digit());
    (all && !zero).then(|| word.parse().ok())?
}

/// The number of a frame in its recording, from 1.
fn record(word: &str) -> Option<u32> {
    whole(word).filter(|&r| r > 0)
}

/// The value of `0x` and `digits` lower case hex digits.
pub(super) fn hex(word: &str, digits: usize) -> Option<u32> {
    hex_digits(word.strip_prefix("0x")?, digits)
}

fn hex_digits(word: &str, digits: usize) -> Option<u32> {
    let ok = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    (word.len() == digits && word.bytes().all(ok)).then(|| u32::from_str_radix(word, 16).ok())?
}

/// Whether `word` is a stamp in seconds: 6 decimals in a capture of microseconds, else 9.
fn seconds(word: &str) -> bool {
    word.split_once('.').is_some_and(|(s, rest)| {
        signed(s).is_some_and(|s| s >= 0)
            && matches!(rest.len(), 6 | 9)
            && rest.bytes().all(|b| b.is_ascii_digit())
    })
}

/// Whether `word` is a number with two decimals, never `-0.00`.
fn hundredths(word: &str) -> bool {
    let digits = word.strip_prefix('-').unwrap_or(word);
    word != "-0.00"
        && digits.split_once('.').is_some_and(|(w, rest)| {
            signed(w).is_some_and(|w| w >= 0)
                && rest.len() == 2
                && rest.bytes().all(|b| b.is_ascii_digit())
        })
}

/// The kind of place of a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PlaceForm {
    Frame,
    Entry,
    Vl,
    Run,
    File,
}

impl PlaceForm {
    pub(super) fn of(word: &str) -> Option<Self> {
        Some(match word {
            "frame" => Self::Frame,
            "entry" => Self::Entry,
            "vl" => Self::Vl,
            "run" => Self::Run,
            "file" => Self::File,
            _ => return None,
        })
    }

    /// The place that follows this word in `words`, in a run of `run`.
    fn read<'a>(self, words: &mut impl Iterator<Item = &'a str>, run: RunKind) -> Option<Place> {
        Some(match self {
            Self::Frame => Place::Frame {
                net: match run {
                    RunKind::OneCapture => None,
                    RunKind::Comparison => Some(net(words.next()?)?),
                },
                record: record(words.next()?)?,
            },
            Self::Entry => Place::Entry {
                part: whole(words.next()?)?,
                period: whole(words.next()?)?,
                entry: whole(words.next()?)?,
            },
            Self::Vl => Place::Vl(u16::try_from(hex(words.next()?, 4)?).ok()?),
            Self::Run => Place::Run,
            Self::File => {
                let role = Role::of(words.next()?)?;
                roles(run).contains(&role).then_some(Place::File(role))?
            }
        })
    }
}

/// The input files of a run, in the order of the file.
pub(super) fn roles(run: RunKind) -> &'static [Role] {
    match run {
        RunKind::OneCapture => &[Role::Table, Role::Capture],
        RunKind::Comparison => &[Role::Table, Role::CaptureA, Role::CaptureB],
    }
}

fn net(word: &str) -> Option<Net> {
    match word {
        "A" => Some(Net::A),
        "B" => Some(Net::B),
        _ => None,
    }
}

/// The network of the line `option net=`.
pub(super) fn option_net(line: &str) -> Option<Net> {
    net(line.strip_prefix("option net=")?)
}

/// A detail line other than a reason, as far as the reader needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Detail {
    /// `placement`.
    Placement(Fits),
    /// `part`; `frames` is the number of its lines `frame` and `stray`.
    Part { frames: u32, openings: u32 },
    /// A line that belongs to the last part: `section`.
    Section,
    /// `frame`.
    Frame(PlacedFrame),
    /// `stray`: a frame of the End System without a VL.
    Stray,
    /// `unplaced`, with the number of the frame.
    Unplaced(u32),
    /// `lost`.
    Lost,
    /// `pair`.
    Pair(Pair),
    /// A frame of a comparison without a pair: `excused`, `unjudged`.
    Single,
}

/// The frame whose words `next` gives.
fn placed_frame<'a>(mut next: impl FnMut() -> Option<&'a str>) -> Option<PlacedFrame> {
    Some(PlacedFrame {
        record: record(next()?)?,
        period: whole(next()?)?,
        entry: whole(next()?)?,
        delay_ns: match next()? {
            "none" => None,
            delay => Some(signed(delay)?),
        },
    })
}

/// The pair whose words `next` gives.
fn pair<'a>(mut next: impl FnMut() -> Option<&'a str>) -> Option<Pair> {
    Some(Pair {
        a: record(next()?)?,
        b: record(next()?)?,
        low_ns: signed(next()?)?,
        high_ns: signed(next()?)?,
    })
}

/// The detail line `line`; `None` when it has none of the forms.
pub(super) fn detail(line: &str) -> Option<Detail> {
    let mut words = line.split(' ');
    let first = words.next()?;
    let mut next = || words.next();
    let found = match first {
        "placement" => Detail::Placement(Fits::of(next()?.strip_prefix("fits=")?)?),
        "part" => Detail::Part {
            frames: whole(next()?.strip_prefix("frames=")?)?,
            openings: whole(next()?.strip_prefix("openings=")?)?,
        },
        "section" => {
            whole(next()?.strip_prefix("frames=")?)?;
            let rate = next()?.strip_prefix("rate_ppb=")?;
            let spread = next()?.strip_prefix("spread_ns=")?;
            let printed = |v: &str, ok: bool| (ok || v == "none").then_some(());
            printed(rate, hundredths(rate))?;
            printed(spread, signed(spread).is_some())?;
            Detail::Section
        }
        "frame" => Detail::Frame(placed_frame(&mut next)?),
        "stray" => next().and_then(record).map(|_| Detail::Stray)?,
        "unplaced" => Detail::Unplaced(record(next()?)?),
        "lost" => {
            for _ in 0..4 {
                whole(next()?)?;
            }
            Form::Time.fits(next()?).then_some(())?;
            Detail::Lost
        }
        "pair" => Detail::Pair(pair(&mut next)?),
        "excused" | "unjudged" => {
            net(next()?)?;
            record(next()?)?;
            Detail::Single
        }
        _ => return None,
    };
    next().is_none().then_some(found)
}

/// A line `reason`: ranges are those of its words in the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ReasonLine {
    pub(super) kind: Kind,
    pub(super) place: Place,
    pub(super) code: Range<usize>,
    pub(super) requirement: Range<usize>,
    pub(super) values: Range<usize>,
}

/// The reason of `line`, which begins with `reason `; `None` when it has not the form, or not that which
/// `dictionary` gives its code. A code the dictionary does not have needs only the form.
pub(super) fn reason(line: &str, run: RunKind, dictionary: &Dictionary) -> Option<ReasonLine> {
    let mut words = line.split(' ').skip(1);
    let kind = Kind::of(words.next()?)?;
    let code = words.next()?;
    let requirement = words.next()?;
    let place_form = PlaceForm::of(words.next()?)?;
    let place = place_form.read(&mut words, run)?;
    let mut values = words.map(|w| w.split_once('='));
    let right = match dictionary.code(code) {
        Some(entry) => {
            entry.kind == kind
                && entry.requirement == requirement
                && entry.place == place_form
                && entry.values.iter().all(|(key, form)| {
                    let value = values.next().flatten();
                    value.is_some_and(|(k, v)| k == key && form.fits(v))
                })
                && values.next().is_none()
        }
        None => {
            is_code(code)
                && !requirement.is_empty()
                && values.all(|v| v.is_some_and(|(k, v)| !k.is_empty() && !v.is_empty()))
        }
    };
    // one blank between two words
    let start = |n: usize| -> usize { line.split(' ').take(n).map(|w| w.len() + 1).sum() };
    right.then(|| ReasonLine {
        kind,
        place,
        code: start(2)..start(3) - 1,
        requirement: start(3)..start(4) - 1,
        values: start(5 + words_of(place)).min(line.len())..line.len(),
    })
}

/// How many words follow the word that names the place.
fn words_of(place: Place) -> usize {
    match place {
        Place::Frame { net, .. } => 1 + usize::from(net.is_some()),
        Place::Entry { .. } => 3,
        Place::Vl(_) | Place::File(_) => 1,
        Place::Run => 0,
    }
}

/// Whether `word` has the form of a code: a class, a minus sign, three digits.
fn is_code(word: &str) -> bool {
    word.rsplit_once('-').is_some_and(|(class, number)| {
        let of_class = |b: u8| b.is_ascii_uppercase() || b.is_ascii_digit();
        !class.is_empty()
            && class.bytes().all(of_class)
            && number.len() == 3
            && number.bytes().all(|b| b.is_ascii_digit())
    })
}
