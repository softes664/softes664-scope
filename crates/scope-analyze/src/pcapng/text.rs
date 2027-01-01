// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The texts the capture agent writes into a capture: its name and version (TOR-TXCAP-103), the
//! set-up line of the capture (TOR-TXCAP-105), the marks and totals of the link losses
//! (TOR-TXCAP-108) and the readings of the card clock (TOR-TXCAP-116). Each is one line of ASCII,
//! compared byte for byte and as a whole.

use super::PcapngErrorKind;
use super::options::SHB_USERAPPL;
use crate::result::codes::Code;

/// What the writer of a capture calls itself, up to its version (TOR-TXCAP-103).
const AGENT: &[u8] = b"softes664-capture-agent ";
/// The most characters of its version (TOR-TXCAP-103).
const MOST_VERSION_LEN: usize = 32;

/// The marker of the set-up line (TOR-TXCAP-105).
const SETUP_MARKER: &str = "softes664-capture/1";
/// The one stamping mode taken (TOR-TXCAP-105).
const MODE_ADAPTER: &[u8] = b"adapter";
/// The largest accuracy of the stamps, ns (TOR-TXCAP-105).
const MOST_STAMP_ACC_NS: u32 = 1_000_000;
/// The largest accuracy of the timebase, ppb (TOR-TXCAP-105).
const MOST_TIMEBASE_PPB: u32 = 100_000;
/// The hex digits of a PCI vendor or device id (TOR-TXCAP-105).
const CARD_ID_LEN: usize = 4;
/// The most characters of the evidence (TOR-TXCAP-105).
const MOST_EVIDENCE_LEN: usize = 64;
/// The hex digits of a SHA-256 (TOR-TXCAP-105).
const SHA256_LEN: usize = 64;

/// The marker of a mark and of the totals (TOR-TXCAP-108).
const LINK_MARKER: &str = "softes664-link/1";

/// The marker of a reading of the card clock (TOR-TXCAP-116).
const CLOCK_MARKER: &str = "softes664-clock/1";
/// The most a reading may take of the time of the host, ns (TOR-TXCAP-116).
const MOST_READING_NS: i64 = 10_000;
/// The hex digits of each group of a boot (TOR-TXCAP-116).
const BOOT_GROUPS: [usize; 5] = [8, 4, 4, 4, 12];

/// The set-up a capture was taken with, as the capture agent wrote it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setup<'a> {
    /// The seven `key=value` fields of the set-up line, as given: the line without its marker.
    pub fields: &'a str,
    /// The most a stamp is off the time of its frame on the wire, ns.
    pub stamp_acc_ns: u32,
    /// The most the clock of the stamps is off in rate, ppb.
    pub timebase_ppb: u32,
}

/// The set-up line and the two of its fields that other options of the capture repeat.
pub(super) struct SetupLine<'a> {
    pub(super) setup: Setup<'a>,
    /// The card, as `if_hardware` gives it.
    pub(super) card: &'a [u8],
    /// The version of the agent, as `shb_userappl` gives it.
    pub(super) agent: &'a [u8],
}

/// The totals of the link losses of a capture.
pub(super) struct Totals {
    /// Every loss of the link.
    pub(super) losses: u32,
    /// The damaged frames counted while the link was lost.
    pub(super) damaged: u32,
}

/// What a clock block says of the host.
pub(super) struct ClockLine<'a> {
    /// The time of the host clock before the card clock was read, ns.
    pub(super) before_ns: i64,
    /// The time of the host clock after it, ns.
    pub(super) after_ns: i64,
    /// The link was up.
    pub(super) link_up: bool,
    /// The boot of the host.
    pub(super) boot: &'a str,
}

/// A defect of a text.
pub(super) struct Defect {
    /// Its offset in the text.
    pub(super) at: usize,
    pub(super) kind: PcapngErrorKind,
    /// Its code in the result file.
    pub(super) code: Code,
}

/// The version in the `text` of `shb_userappl`, refused when it is not the capture agent's.
///
/// Implements: TOR-TXCAP-103
pub(super) fn agent_version(text: &[u8]) -> Result<&[u8], Defect> {
    let version = text.strip_prefix(AGENT).filter(|v| is_version(v));
    version.ok_or(Defect {
        at: 0,
        kind: PcapngErrorKind::OptionValue(SHB_USERAPPL.name),
        code: Code::Cap028,
    })
}

/// Reads the set-up line `text`. Its card and agent are judged by their form alone.
///
/// Implements: TOR-TXCAP-105
pub(super) fn setup(text: &[u8]) -> Result<SetupLine<'_>, Defect> {
    let mut parts = Parts::new(text, Code::Setup001);
    parts.marker(SETUP_MARKER)?;
    let fields = parts.rest();
    let card = parts.field("card")?.checked(is_card, Code::Setup002)?;
    let mode = parts.field("mode")?;
    mode.checked(|v| v == MODE_ADAPTER, Code::Setup004)?;
    let stamp_acc_ns = parts.field("stamp_acc_ns")?;
    let stamp_acc_ns = stamp_acc_ns.number(MOST_STAMP_ACC_NS, Code::Setup005, Code::Setup007)?;
    let timebase_ppb = parts.field("timebase_ppb")?;
    let timebase_ppb = timebase_ppb.number(MOST_TIMEBASE_PPB, Code::Setup006, Code::Setup008)?;
    let evidence = parts.field("evidence")?;
    evidence.checked(is_evidence, Code::Setup009)?;
    // That of the capture is a version, so another text differs from it.
    let agent = parts.field("agent")?;
    let agent = agent.checked(is_version, Code::Setup010)?;
    let hash = parts.field("config_sha256")?;
    let is_hash = |v: &[u8]| v.len() == SHA256_LEN && is_lower_hex(v);
    hash.checked(is_hash, Code::Setup011)?;
    parts.end()?;
    // Every field is ASCII by its form; an error keeps this without a default.
    let fields = str::from_utf8(fields).map_err(|_| Defect {
        at: 0,
        kind: PcapngErrorKind::CommentField(SETUP_MARKER),
        code: Code::Setup001,
    })?;
    Ok(SetupLine {
        setup: Setup {
            fields,
            stamp_acc_ns,
            timebase_ppb,
        },
        card,
        agent,
    })
}

/// Reads the mark `text` of a packet: the losses since the packet before it, at least 1.
///
/// Implements: TOR-TXCAP-108
pub(super) fn mark(text: &[u8]) -> Result<u32, Defect> {
    let mut parts = Parts::new(text, Code::Cap049);
    parts.marker(LINK_MARKER)?;
    let field = parts.field("losses")?;
    let losses = field.number(u32::MAX, Code::Cap049, Code::Cap051)?;
    if losses == 0 {
        return Err(field.defect(Code::Cap050));
    }
    parts.end()?;
    Ok(losses)
}

/// Reads the totals `text` of a capture.
///
/// Implements: TOR-TXCAP-108
pub(super) fn totals(text: &[u8]) -> Result<Totals, Defect> {
    let mut parts = Parts::new(text, Code::Cap054);
    parts.marker(LINK_MARKER)?;
    let losses = parts.field("losses")?;
    let losses = losses.number(u32::MAX, Code::Cap054, Code::Cap052)?;
    let damaged = parts.field("damaged")?;
    let damaged = damaged.number(u32::MAX, Code::Cap054, Code::Cap053)?;
    parts.end()?;
    Ok(Totals { losses, damaged })
}

/// Reads the reading `text` of a clock block.
///
/// Implements: TOR-TXCAP-116
pub(super) fn clock(text: &[u8]) -> Result<ClockLine<'_>, Defect> {
    let mut parts = Parts::new(text, Code::Clock003);
    parts.marker(CLOCK_MARKER)?;
    let before = parts.field("before_ns")?;
    let Some(before_ns) = before.time_ns(Code::Clock004)? else {
        // Only the time after the reading has a range of its own, which this one is above too.
        let after = parts
            .field("after_ns")
            .and_then(|f| f.time_ns(Code::Clock005));
        return Err(before.defect(match after {
            Ok(Some(_)) => Code::Clock006,
            Ok(None) => Code::Clock008,
            Err(defect) => defect.code,
        }));
    };
    let after = parts.field("after_ns")?;
    let after_ns = match after.time_ns(Code::Clock005)? {
        None => return Err(after.defect(Code::Clock008)),
        Some(ns) if ns < before_ns => return Err(after.defect(Code::Clock006)),
        // Neither is negative, so the difference fits.
        Some(ns) if ns.saturating_sub(before_ns) > MOST_READING_NS => {
            return Err(after.defect(Code::Clock007));
        }
        Some(ns) => ns,
    };
    let link = parts.field("link")?;
    let link = link.checked(|v| matches!(v, b"up" | b"down"), Code::Clock009)?;
    let boot = parts.field("boot")?;
    let at = boot.at;
    let boot = boot.checked(is_boot, Code::Clock010)?;
    parts.end()?;
    // The boot is ASCII by its form; an error keeps this without a default.
    let boot = str::from_utf8(boot).map_err(|_| Defect {
        at,
        kind: PcapngErrorKind::CommentField("boot"),
        code: Code::Clock010,
    })?;
    Ok(ClockLine {
        before_ns,
        after_ns,
        link_up: link == b"up",
        boot,
    })
}

/// The parts of a text between its single blanks, taken one by one: a marker, then fields
/// `key=value`. A second blank in a row makes an empty part, which is neither.
struct Parts<'a> {
    text: &'a [u8],
    /// Offset of the next part; past the end of the text when none is left.
    at: usize,
    /// The code of a text without its parts.
    form: Code,
}

impl<'a> Parts<'a> {
    fn new(text: &'a [u8], form: Code) -> Self {
        Parts { text, at: 0, form }
    }

    /// The text from the next part on.
    fn rest(&self) -> &'a [u8] {
        self.text.get(self.at..).unwrap_or_default()
    }

    /// Takes the next part, empty when none is left.
    fn next(&mut self) -> &'a [u8] {
        let part = self.rest().split(|b| *b == b' ').next().unwrap_or_default();
        // The part lies in the text, so its end is at most the length of the text; 1 for the blank.
        self.at = self.at.saturating_add(part.len()).saturating_add(1);
        part
    }

    /// Takes the next part, which has to be `marker`.
    fn marker(&mut self, marker: &'static str) -> Result<(), Defect> {
        let at = self.at;
        if self.next() == marker.as_bytes() {
            return Ok(());
        }
        let kind = PcapngErrorKind::CommentField(marker);
        let code = self.form;
        Err(Defect { at, kind, code })
    }

    /// Takes the next part, which has to be the field `key`.
    fn field(&mut self, key: &'static str) -> Result<Field<'a>, Defect> {
        // A field missing at the end of the text has its place there.
        let at = self.at.min(self.text.len());
        let part = self.next();
        let value = part.strip_prefix(key.as_bytes());
        match value.and_then(|v| v.strip_prefix(b"=")) {
            Some(value) => Ok(Field { at, key, value }),
            None => Err(Defect {
                at,
                kind: PcapngErrorKind::CommentField(key),
                code: self.form,
            }),
        }
    }

    /// Refuses a text with anything after the parts taken, be it one blank.
    fn end(&self) -> Result<(), Defect> {
        if self.at > self.text.len() {
            return Ok(());
        }
        Err(Defect {
            // The blank before the next part.
            at: self.at.saturating_sub(1),
            kind: PcapngErrorKind::AfterComment,
            code: self.form,
        })
    }
}

/// One field `key=value` of a text.
struct Field<'a> {
    /// Its offset in the text.
    at: usize,
    key: &'static str,
    value: &'a [u8],
}

impl<'a> Field<'a> {
    fn defect(&self, code: Code) -> Defect {
        Defect {
            at: self.at,
            kind: PcapngErrorKind::CommentField(self.key),
            code,
        }
    }

    /// Its value, refused with `code` unless `allowed`.
    fn checked(self, allowed: impl Fn(&[u8]) -> bool, code: Code) -> Result<&'a [u8], Defect> {
        if allowed(self.value) {
            Ok(self.value)
        } else {
            Err(self.defect(code))
        }
    }

    /// Its value as a decimal number, refused with `form` when it is none and with `above` when it
    /// is above `most`.
    fn number(&self, most: u32, form: Code, above: Code) -> Result<u32, Defect> {
        let number = decimal(self.value).ok_or_else(|| self.defect(form))?;
        let number = u32::try_from(number).ok().filter(|n| *n <= most);
        number.ok_or_else(|| self.defect(above))
    }

    /// Its value as a time in ns, `None` from 2^63 on; refused with `form` when it is no decimal
    /// number.
    fn time_ns(&self, form: Code) -> Result<Option<i64>, Defect> {
        let time = decimal(self.value).ok_or_else(|| self.defect(form))?;
        Ok(i64::try_from(time).ok())
    }
}

/// The decimal number `digits`, `u64::MAX` for every one above it, however many digits there are;
/// `None` for anything but digits and for a leading zero (0 is `0`).
///
/// Implements: TOR-TXCAP-105, TOR-TXCAP-108, TOR-TXCAP-116
fn decimal(digits: &[u8]) -> Option<u64> {
    if matches!(digits, [] | [b'0', _, ..]) {
        return None;
    }
    digits.iter().try_fold(0_u64, |number, digit| {
        let digit = char::from(*digit).to_digit(10)?;
        Some(number.saturating_mul(10).saturating_add(digit.into()))
    })
}

/// `text` holds lower case hex digits alone.
fn is_lower_hex(text: &[u8]) -> bool {
    text.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `text` is a boot of the host: groups of hex digits, joined by hyphens.
fn is_boot(text: &[u8]) -> bool {
    let groups = || text.split(|b| *b == b'-');
    groups().map(<[u8]>::len).eq(BOOT_GROUPS) && groups().all(is_lower_hex)
}

/// `text` is a card: PCI vendor and device id, joined by a colon.
fn is_card(text: &[u8]) -> bool {
    let is_id = |id: &[u8]| id.len() == CARD_ID_LEN && is_lower_hex(id);
    let ids = text.split_at_checked(CARD_ID_LEN);
    ids.is_some_and(|(vendor, rest)| is_id(vendor) && rest.strip_prefix(b":").is_some_and(is_id))
}

/// `text` names a record of a measurement: 1 to 64 characters of its set.
fn is_evidence(text: &[u8]) -> bool {
    let allowed =
        |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'/' | b'-');
    (1..=MOST_EVIDENCE_LEN).contains(&text.len()) && text.iter().all(allowed)
}

/// `text` is a version of the capture agent: 1 to 32 characters of its set.
fn is_version(text: &[u8]) -> bool {
    let allowed = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-');
    (1..=MOST_VERSION_LEN).contains(&text.len()) && text.iter().all(allowed)
}
