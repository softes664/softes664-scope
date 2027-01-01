// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Whether a result file is of its form (TOR-TXCAP-137, 141, 156, 157), read by the dictionary and
//! not by the program: its head, the output it repeats, the detail lines in their order, and the
//! reasons with the kind, requirement, place and values of their codes.

use std::collections::BTreeMap;

/// The dictionary of the codes.
const DICTIONARY: &str = include_str!("../../dictionary/reasons.tsv");

/// Why `file` is not the result file of the run that printed `output`, or its detail lines.
pub fn detail_lines<'a>(file: &'a str, output: &str) -> Result<Vec<&'a str>, String> {
    if !file.ends_with('\n') || file.contains('\r') {
        return Err("a line without its end, or a carriage return".to_owned());
    }
    let mut lines: Vec<&str> = file.split_terminator('\n').collect();
    if lines.first() != Some(&"softes664-result/1 reasons=3") {
        return Err(format!("first line {:?}", lines.first()));
    }
    let output: Vec<&str> = output.split_terminator('\n').collect();
    let (last, body) = output.split_last().ok_or("no output")?;
    if lines.pop() != Some(last) {
        return Err("another last line than the output".to_owned());
    }
    let sums = lines[1..].iter().take_while(|l| l.starts_with("sha256 "));
    let sums: Vec<&str> = sums.copied().collect();
    let inputs = body.iter().filter(|l| l.starts_with("input "));
    let inputs: Vec<&str> = inputs.map(|l| l.split(' ').nth(1).unwrap()).collect();
    let roles: Vec<&str> = sums.iter().map(|l| l.split(' ').nth(1).unwrap()).collect();
    if roles != inputs {
        return Err(format!("sums of {roles:?}, inputs {inputs:?}"));
    }
    for sum in &sums {
        let value = sum.splitn(3, ' ').nth(2).unwrap_or_default();
        if value != "none" && !is_hex(value, 64) {
            return Err(format!("{sum:?}"));
        }
    }
    let rest = &lines[1..][sums.len()..];
    if !rest.starts_with(body) {
        return Err("the lines of the output do not follow the sums".to_owned());
    }
    Ok(rest[body.len()..].to_vec())
}

/// Whether `text` is `digits` lower case hex digits.
fn is_hex(text: &str, digits: usize) -> bool {
    let is_digit = |b| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    text.len() == digits && text.bytes().all(is_digit)
}

/// Whether `text` is a whole number without a leading zero, below 0 only when it `may_be_below`.
fn is_whole(text: &str, may_be_below: bool) -> bool {
    let digits = match text.strip_prefix('-') {
        Some(digits) if may_be_below && digits != "0" => digits,
        Some(_) => return false,
        None => text,
    };
    let zero_first = digits.starts_with('0') && digits != "0";
    !digits.is_empty() && !zero_first && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Whether `text` is a value of the form `form` (TOR-TXCAP-157).
fn is_value(text: &str, form: &str) -> bool {
    let hex = |digits| {
        let rest = text.strip_prefix("0x");
        rest.is_some_and(|rest| is_hex(rest, digits))
    };
    match form {
        "number" | "ns" => is_whole(text, true),
        "record" => is_whole(text, false) && text != "0",
        "hex2" => hex(2),
        "hex4" | "vl" => hex(4),
        "hex8" => hex(8),
        "mac" => text.split(':').count() == 6 && text.split(':').all(|g| is_hex(g, 2)),
        "ip" => {
            let byte = |b: &str| is_whole(b, false) && b.parse::<u8>().is_ok();
            text.split('.').count() == 4 && text.split('.').all(byte)
        }
        // As the stamps of the output: us or ns.
        "time" => {
            let is_stamp = |(whole, rest): (&str, &str)| {
                is_whole(whole, false) && [6, 9].contains(&rest.len()) && is_digits(rest)
            };
            text == "none" || text.split_once('.').is_some_and(is_stamp)
        }
        _ => false,
    }
}

/// A line of the dictionary by its column names.
type Row = BTreeMap<&'static str, &'static str>;

/// The live codes of the dictionary; no run gives a withdrawn one.
pub fn dictionary() -> BTreeMap<&'static str, Row> {
    let mut lines = DICTIONARY.lines().skip(1);
    let names: Vec<&str> = lines.next().unwrap().split('\t').collect();
    let rows = lines.map(|line| names.iter().copied().zip(line.split('\t')).collect());
    let live = rows.filter(|row: &Row| row["state"] == "live");
    live.map(|row| (row["code"], row)).collect()
}

/// A reason line as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason<'a> {
    /// Its code.
    pub code: &'a str,
    /// Its place in words, as written.
    pub place: String,
    /// Its values, keys and all, as written.
    pub values: Vec<&'a str>,
}

/// The reason `line` and where its place stands among those of a run, or why it is none.
fn reason<'a>(line: &'a str, rows: &BTreeMap<&str, Row>) -> Result<(Reason<'a>, Rank), String> {
    let fault = |what: &str| Err(format!("{what}: {line:?}"));
    let words: Vec<&str> = line.split(' ').collect();
    let ["reason", kind, code, uid, rest @ ..] = &words[..] else {
        return fault("no reason");
    };
    let Some(row) = rows.get(code) else {
        return fault("unknown code");
    };
    if row["kind"] != *kind || row["requirement"] != *uid {
        return fault("another kind or requirement");
    }
    let (rank, words_of_place) = match rest {
        ["frame", net @ ("A" | "B"), record, ..] if is_value(record, "record") => {
            (Rank::Frame(net.to_string(), record.parse().unwrap()), 3)
        }
        ["frame", record, ..] if is_value(record, "record") => {
            (Rank::Frame(String::new(), record.parse().unwrap()), 2)
        }
        // The frames of a run lie in one part.
        ["entry", "1", period, entry, ..] if is_whole(period, false) && is_whole(entry, false) => (
            Rank::Entry(period.parse().unwrap(), entry.parse().unwrap()),
            4,
        ),
        ["vl", vl, ..] if is_value(vl, "hex4") => (Rank::Vl, 2),
        ["run", ..] => (Rank::Run, 1),
        ["file", "table" | "capture" | "capture-a" | "capture-b", ..] => (Rank::File, 2),
        _ => return fault("no place"),
    };
    if row["place"] != rest[0] {
        return fault("another place");
    }
    let values = &rest[words_of_place..];
    let forms: Vec<&str> = match row["values"] {
        "none" => Vec::new(),
        forms => forms.split(',').collect(),
    };
    let fits = |(value, form): (&&str, &&str)| {
        let (key, form) = form.split_once(':').unwrap();
        value
            .split_once('=')
            .is_some_and(|(k, v)| k == key && is_value(v, form))
    };
    if values.len() != forms.len() || !values.iter().zip(&forms).all(fits) {
        return fault("other values");
    }
    let place = rest[..words_of_place].join(" ");
    let values = values.to_vec();
    Ok((
        Reason {
            code,
            place,
            values,
        },
        rank,
    ))
}

/// The order of the places. That of the VLs goes by the table, which this does not read.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Frame(String, u64),
    Entry(u64, u64),
    Vl,
    Run,
    File,
}

/// The reasons of the detail lines `lines` of a run that ended in `last`, each of its form and in
/// its order, or why they are not so. Every kind of line stands in its own place of the order.
pub fn reasons<'a>(lines: &[&'a str], last: &str) -> Result<Vec<Reason<'a>>, String> {
    let rows = dictionary();
    let first = lines.iter().position(|l| l.starts_with("reason "));
    let (before, of_reasons) = lines.split_at(first.unwrap_or(lines.len()));
    let mut out: Vec<Reason<'_>> = Vec::new();
    let mut at: Option<(Rank, &str)> = None;
    for line in of_reasons {
        let (reason, rank) = reason(line, &rows)?;
        let same_place = out.last().is_none_or(|last| last.place == reason.place);
        if let Some((rank_before, code_before)) = &at {
            let in_order = match rank_before.cmp(&rank) {
                std::cmp::Ordering::Less => true,
                std::cmp::Ordering::Equal if same_place => *code_before < reason.code,
                // Two VLs.
                std::cmp::Ordering::Equal => rank == Rank::Vl,
                std::cmp::Ordering::Greater => false,
            };
            if !in_order {
                return Err(format!("out of order: {line:?}"));
            }
        }
        at = Some((rank, reason.code));
        out.push(reason);
    }
    let kinds: Vec<&str> = out.iter().map(|r| rows[r.code]["kind"]).collect();
    let groups: Vec<&str> = out.iter().map(|r| rows[r.code]["group"]).collect();
    match last {
        "PASS" if !out.is_empty() => Err("reasons with PASS".to_owned()),
        "FAIL" if !kinds.contains(&"failure") => Err("FAIL without a failure".to_owned()),
        "FAIL" if kinds.contains(&"input-error") => Err("an input error with FAIL".to_owned()),
        "PASS" | "FAIL" => Ok(out),
        _ if kinds.contains(&"input-error") => {
            if lines.len() == 1 {
                Ok(out)
            } else {
                Err("the defect of a file is not the only detail line".to_owned())
            }
        }
        _ if groups.contains(&"none") || groups.windows(2).any(|g| g[0] != g[1]) => {
            Err(format!("an input error of the groups {groups:?}"))
        }
        // A number out of its range has no code; no input reaches it.
        _ if out.is_empty() => Err("an input error without a reason".to_owned()),
        _ => Ok(out),
    }
    .and_then(|out| places(before, &out).map(|()| out))
}

/// Why the detail lines `lines` before the reasons `reasons` are not of their form and order.
fn places(lines: &[&str], reasons: &[Reason<'_>]) -> Result<(), String> {
    let is_of = |codes: &[&str]| reasons.iter().find(|r| codes.contains(&r.code)).cloned();
    match lines {
        ["placement fits=no" | "placement fits=none", part, rest @ ..]
            if part.starts_with("part ") =>
        {
            if let Some(reason) = is_of(&["TIME-018", "TIME-019"]) {
                return Err(format!("a placement told and {reason:?}"));
            }
            Told::read(part, rest)?.agrees_with(reasons)
        }
        [first, ..] if first.starts_with("placement ") => {
            let of_told = ["TIME-014", "TIME-015", "TIME-016", "TIME-017"];
            if let Some(reason) = is_of(&of_told) {
                return Err(format!("no placement told and {reason:?}"));
            }
            of_one(lines)
        }
        _ => of_both(lines),
    }
}

/// Whether `part` and `section` are the lines of `n` frames, their rate and spread numbers when
/// they are `known`, else none.
fn is_head(part: &str, section: &str, n: usize, known: bool) -> Result<(), String> {
    let openings = part.strip_prefix(&format!("part frames={n} openings="));
    if !openings.is_some_and(|m| is_whole(m, false) && m != "0") {
        return Err(format!("{part:?} with {n} frames"));
    }
    let of_section = section.strip_prefix(&format!("section frames={n} rate_ppb="));
    let values = of_section.and_then(|s| s.split_once(" spread_ns="));
    let is_right = values.is_some_and(|(rate, spread)| {
        let two = rate.split_once('.').is_some_and(|(whole, two)| {
            let whole = whole.strip_prefix('-').unwrap_or(whole);
            is_whole(whole, false) && two.len() == 2 && is_digits(two)
        });
        if known {
            two && is_whole(spread, false)
        } else {
            rate == "none" && spread == "none"
        }
    });
    if is_right {
        Ok(())
    } else {
        Err(format!("{section:?} with {n} frames"))
    }
}

/// An entry: its period and its index in the table.
type Entry = (u64, u64);

/// The lines of a placement that is told (TOR-TXCAP-148, 149).
struct Told {
    spread_ns: i64,
    /// Per `frame` line its record, entry and delay.
    frames: Vec<(u64, Entry, i64)>,
    /// The entries of the `lost` lines.
    lost: Vec<Entry>,
}

impl Told {
    /// Those of the lines `part` and `rest`, the one after it and all others before the reasons.
    fn read(part: &str, rest: &[&str]) -> Result<Told, String> {
        let (section, mut rest) = rest.split_first().ok_or("no section")?;
        let mut told = Told {
            spread_ns: 0,
            frames: Vec::new(),
            lost: Vec::new(),
        };
        let mut records: Vec<u64> = Vec::new();
        while let Some((line, more)) = rest.split_first() {
            let words: Vec<&str> = line.split(' ').collect();
            let record = match words[..] {
                ["stray", record] if is_value(record, "record") => record.parse().unwrap(),
                ["frame", record, period, entry, delay]
                    if is_value(record, "record")
                        && [period, entry].iter().all(|w| is_whole(w, false))
                        && is_value(delay, "ns") =>
                {
                    let record = record.parse().unwrap();
                    let entry = (period.parse().unwrap(), entry.parse().unwrap());
                    told.frames.push((record, entry, delay.parse().unwrap()));
                    record
                }
                _ => break,
            };
            if records.last().is_some_and(|last| *last >= record) {
                return Err(format!("out of order: {line:?}"));
            }
            records.push(record);
            rest = more;
        }
        is_head(part, section, records.len(), true)?;
        told.spread_ns = section.rsplit('=').next().unwrap().parse().unwrap();
        for line in rest {
            let words: Vec<&str> = line.split(' ').collect();
            let ["lost", "1", period, entry, count, time] = words[..] else {
                return Err(format!("a line too many: {line:?}"));
            };
            let are_whole = [period, entry, count].iter().all(|w| is_whole(w, false));
            if !are_whole || count == "0" || !is_value(time, "time") {
                return Err(format!("not of its form: {line:?}"));
            }
            told.lost
                .push((period.parse().unwrap(), entry.parse().unwrap()));
        }
        if !told.lost.is_sorted_by(|a, b| a < b) {
            return Err("lost lines out of order".to_owned());
        }
        if told.frames.iter().map(|f| f.1.0).min() != Some(0) {
            return Err("no frame in period 0".to_owned());
        }
        Ok(told)
    }

    /// The number of frames in range at `entry`: their delay is from 0 to the spread.
    fn in_range_at(&self, entry: Entry) -> usize {
        let at = self.frames.iter().filter(|f| f.1 == entry);
        at.filter(|f| (0..=self.spread_ns).contains(&f.2)).count()
    }

    /// Whether `reasons` say of each frame and entry what the lines do (TOR-TXCAP-149, 151).
    fn agrees_with(&self, reasons: &[Reason<'_>]) -> Result<(), String> {
        let of = |code: &str, key: &str| -> Vec<(String, i64)> {
            let of_code = reasons.iter().filter(|r| r.code == code);
            let value = |r: &Reason<'_>| {
                let mut values = r.values.iter().filter_map(|v| v.split_once('='));
                values.find(|v| v.0 == key).unwrap().1.parse().unwrap()
            };
            of_code.map(|r| (r.place.clone(), value(r))).collect()
        };
        let frames = |is_wanted: &dyn Fn(i64) -> bool| -> Vec<(String, i64)> {
            let wanted = self.frames.iter().filter(|f| is_wanted(f.2));
            wanted.map(|f| (format!("frame {}", f.0), f.2)).collect()
        };
        if of("TIME-014", "distance") != frames(&|ns| ns < 0)
            || of("TIME-015", "distance") != frames(&|ns| ns > self.spread_ns)
        {
            return Err("other frames out of range than the reasons name".to_owned());
        }
        let place = |entry: &Entry| format!("entry 1 {} {}", entry.0, entry.1);
        let mut entries: Vec<Entry> = self.frames.iter().map(|f| f.1).collect();
        entries.sort_unstable();
        entries.dedup();
        let missing = of("TIME-016", "count");
        for (at, count) in &missing {
            if *count < 1 || self.lost.iter().any(|e| place(e) == *at) {
                return Err(format!("not an entry without a frame: {at}"));
            }
        }
        let named = |at: &String| entries.iter().any(|e| place(e) == *at);
        if missing.iter().any(|m| named(&m.0)) || self.lost.iter().any(|e| named(&place(e))) {
            return Err("an entry with a frame told as one without".to_owned());
        }
        let several = entries.iter().map(|e| (place(e), self.in_range_at(*e)));
        let several = several.filter(|at| at.1 > 1);
        let several: Vec<(String, i64)> = several
            .map(|(at, count)| (at, i64::try_from(count).unwrap()))
            .collect();
        if of("TIME-017", "count") != several {
            return Err(format!("not the entries of several frames: {several:?}"));
        }
        Ok(())
    }
}

/// The record numbers of the lines that begin with `word`, taken off the front of `lines`; the
/// words after the record are judged by `rest`.
fn records(
    lines: &mut &[&str],
    word: &str,
    rest: impl Fn(&[&str]) -> bool,
) -> Result<Vec<u64>, String> {
    let mut out: Vec<u64> = Vec::new();
    while let Some((line, more)) = lines.split_first() {
        let words: Vec<&str> = line.split(' ').collect();
        let head: Vec<&str> = word.split(' ').collect();
        if !words.starts_with(&head) {
            break;
        }
        let words = &words[head.len()..];
        let is_record = words.first().is_some_and(|w| is_value(w, "record"));
        if !is_record || !rest(&words[1..]) {
            return Err(format!("not of its form: {line:?}"));
        }
        let record = words[0].parse().unwrap();
        if out.last().is_some_and(|last| *last >= record) {
            return Err(format!("out of order: {line:?}"));
        }
        out.push(record);
        *lines = more;
    }
    Ok(out)
}

/// Those of a run on one capture (TOR-TXCAP-138, 159).
fn of_one(lines: &[&str]) -> Result<(), String> {
    let fits = lines[0].strip_prefix("placement fits=").unwrap_or_default();
    let mut rest = &lines[1..];
    let mut placed = Vec::new();
    match fits {
        "yes" | "several" => {
            let known = fits == "yes";
            let [part, section, more @ ..] = rest else {
                return Err("no part and section".to_owned());
            };
            rest = more;
            let is_ns = |w: &str| {
                if known {
                    is_whole(w, false)
                } else {
                    w == "none"
                }
            };
            placed = records(&mut rest, "frame", |words| {
                matches!(words, [period, entry, delay]
                    if is_whole(period, false) && is_whole(entry, false) && is_ns(delay))
            })?;
            is_head(part, section, placed.len(), known)?;
        }
        "no" | "none" => {}
        _ => return Err(format!("{:?}", lines[0])),
    }
    let unplaced = records(&mut rest, "unplaced", |words| words.is_empty())?;
    let split = placed.last().zip(unplaced.first());
    if fits == "yes" && !unplaced.is_empty() || split.is_some_and(|(p, u)| p >= u) {
        return Err("a frame without a place among the placed".to_owned());
    }
    rest.first()
        .map_or(Ok(()), |line| Err(format!("a line too many: {line:?}")))
}

/// Whether `text` holds digits alone.
fn is_digits(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_digit())
}

/// Those of a comparison (TOR-TXCAP-140, 160).
fn of_both(lines: &[&str]) -> Result<(), String> {
    let mut rest = lines;
    let pair = |words: &[&str]| {
        matches!(words, [b, low, high]
            if is_value(b, "record") && is_value(low, "ns") && is_value(high, "ns"))
    };
    records(&mut rest, "pair", pair)?;
    for word in ["excused A", "excused B", "unjudged A", "unjudged B"] {
        records(&mut rest, word, |words| words.is_empty())?;
    }
    rest.first()
        .map_or(Ok(()), |line| Err(format!("a line too many: {line:?}")))
}

/// The reasons of the result file `file` of the run that printed `output`; the test fails when the
/// file is not of its form.
#[track_caller]
pub fn read<'a>(file: &'a str, output: &str) -> (Vec<&'a str>, Vec<Reason<'a>>) {
    let last = output.lines().last().unwrap();
    let detail = detail_lines(file, output);
    let detail = detail.unwrap_or_else(|why| panic!("{why}\n{file}"));
    let of_reasons = reasons(&detail, last);
    let of_reasons = of_reasons.unwrap_or_else(|why| panic!("{why}\n{}", detail.join("\n")));
    (detail, of_reasons)
}
