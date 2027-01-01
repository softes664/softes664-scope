// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The options of a pcapng block (TOR-TXCAP-102 to 104, 116): the list itself, which options each
//! block takes and needs, and the values the capture agent writes. The texts of the agent are read
//! by `text`.

use super::blocks::{Block, ByteOrder, padded};
use super::text::{self, Defect};
use super::{PcapngError, PcapngErrorKind, Resolution};
use crate::result::codes::Code;

/// The bytes of the type and the length before the value of an option (draft 3.5, Figure 7).
const HEADER_LEN: usize = 4;
/// Offset of the length in an option (draft 3.5, Figure 7).
const AT_LENGTH: usize = 2;

/// A type of option: its code and its name in the draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct OptionType {
    code: u16,
    pub(super) name: &'static str,
}

const fn named(code: u16, name: &'static str) -> OptionType {
    OptionType { code, name }
}

/// `opt_endofopt`, which ends a list (draft 3.5, Table 1).
const END: OptionType = named(0, "opt_endofopt");
/// `opt_comment` (draft 3.5, Table 1).
pub(super) const COMMENT: OptionType = named(1, "opt_comment");
/// `if_tsresol` (draft 4.2, Table 3).
pub(super) const IF_TSRESOL: OptionType = named(9, "if_tsresol");
/// `if_hardware` (draft 4.2, Table 3).
pub(super) const IF_HARDWARE: OptionType = named(15, "if_hardware");
/// `shb_userappl` (draft 4.1, Table 2).
pub(super) const SHB_USERAPPL: OptionType = named(4, "shb_userappl");

/// `if_tsresol` of us stamps: 10^-6 s (draft 4.2).
const MICROS: u8 = 6;
/// `if_tsresol` of ns stamps: 10^-9 s (draft 4.2).
const NANOS: u8 = 9;

/// Bit 1 of `epb_flags`: outbound, or with bit 0 no direction of the draft (draft 4.3.1, Table 5).
const FLAG_OUTBOUND: u32 = 0x0000_0002;
/// Bits 5 to 8: the length of the FCS (draft 4.3.1, Table 5).
const FLAG_FCS_LEN: u32 = 0x0000_01E0;
/// Bit 11: several frames of the wire in one record (draft 4.3.1, Table 5).
const FLAG_SEGMENTED: u32 = 0x0000_0800;
/// Bits 12 to 15: reserved (draft 4.3.1, Table 5).
const FLAG_RESERVED: u32 = 0x0000_F000;
/// Bits 16 to 31: errors of the link layer (draft 4.3.1, Table 5).
const FLAG_LINK_ERRORS: u32 = 0xFFFF_0000;
/// The bits of `epb_flags` that are 0 (TOR-TXCAP-104), each group with the code of one that is not.
const FLAGS_ZERO: [(u32, Code); 4] = [
    (FLAG_OUTBOUND, Code::Cap036),
    (FLAG_FCS_LEN, Code::Cap037),
    (FLAG_SEGMENTED, Code::Cap038),
    (FLAG_RESERVED | FLAG_LINK_ERRORS, Code::Cap039),
];

/// The length and the values of one type of option.
#[derive(Debug, Clone, Copy)]
enum Form {
    /// Any bytes of any length.
    Text,
    /// The name and version of the capture agent.
    Agent,
    /// The set-up line of the capture.
    Setup,
    /// The mark of the link losses on a packet.
    Mark,
    /// The totals of the link losses.
    Totals,
    /// A reading of the card clock.
    Clock,
    /// One byte: us or ns.
    Resolution,
    /// One byte 0; any other has this code.
    ZeroByte(Code),
    /// A 64-bit number 0; any other has this code.
    ZeroCount(Code),
    /// A 64-bit number or time that nothing judges.
    AnyCount,
    /// The 32-bit flags word of a packet.
    PacketFlags,
}

impl Form {
    /// The one length of the option, `None` for any (draft 4.2, 4.3 and 4.6, Tables 3, 4 and 8).
    fn length(self) -> Option<u16> {
        match self {
            Form::Text | Form::Agent | Form::Setup | Form::Mark | Form::Totals | Form::Clock => {
                None
            }
            Form::Resolution | Form::ZeroByte(_) => Some(1),
            Form::PacketFlags => Some(4),
            Form::ZeroCount(_) | Form::AnyCount => Some(8),
        }
    }

    /// The code of an option of another length: a resolution of any other is no resolution.
    fn off_length(self) -> Code {
        match self {
            Form::Resolution => Code::Cap032,
            _ => Code::Cap025,
        }
    }

    /// Refuses the `value` of option `name`, which has its length, when it is not of this form.
    fn check(self, name: &'static str, value: &[u8], order: ByteOrder) -> Result<(), Defect> {
        let is_zero = value.iter().all(|b| *b == 0);
        let wrong = match self {
            Form::Text | Form::AnyCount => None,
            Form::Agent => return text::agent_version(value).map(|_| ()),
            Form::Setup => return text::setup(value).map(|_| ()),
            Form::Mark => return text::mark(value).map(|_| ()),
            Form::Totals => return text::totals(value).map(|_| ()),
            Form::Clock => return text::clock(value).map(|_| ()),
            Form::Resolution => resolution(value).is_none().then_some(Code::Cap032),
            Form::ZeroByte(code) | Form::ZeroCount(code) => (!is_zero).then_some(code),
            Form::PacketFlags => {
                // The value has its 4 bytes.
                let flags = order.u32(value, 0).unwrap_or(u32::MAX);
                let set = FLAGS_ZERO.iter().find(|(bits, _)| flags & bits != 0);
                set.map(|(_, code)| *code)
            }
        };
        let Some(code) = wrong else {
            return Ok(());
        };
        let kind = PcapngErrorKind::OptionValue(name);
        Err(Defect { at: 0, kind, code })
    }
}

/// One type of option a block takes.
struct Rule {
    option: OptionType,
    /// The code of a block without it; `None` when the block does not need it.
    missing: Option<Code>,
    form: Form,
}

const fn required(option: OptionType, form: Form, missing: Code) -> Rule {
    Rule {
        option,
        missing: Some(missing),
        form,
    }
}

const fn allowed(option: OptionType, form: Form) -> Rule {
    Rule {
        option,
        missing: None,
        form,
    }
}

/// The options a block takes.
pub(super) struct Rules {
    rules: &'static [Rule],
    /// The code of an option of any other type.
    unknown: Code,
}

/// The options of the Section Header Block (TOR-TXCAP-103; draft 4.1, Table 2).
///
/// Implements: TOR-TXCAP-103
pub(super) const SECTION: Rules = Rules {
    unknown: Code::Cap027,
    rules: &[
        allowed(named(2, "shb_hardware"), Form::Text),
        allowed(named(3, "shb_os"), Form::Text),
        required(SHB_USERAPPL, Form::Agent, Code::Cap026),
    ],
};

/// The options of the Interface Description Block (TOR-TXCAP-103; draft 4.2, Table 3).
///
/// Implements: TOR-TXCAP-103
pub(super) const INTERFACE: Rules = Rules {
    unknown: Code::Cap031,
    rules: &[
        required(COMMENT, Form::Setup, Code::Cap030),
        allowed(named(2, "if_name"), Form::Text),
        allowed(IF_TSRESOL, Form::Resolution),
        allowed(named(13, "if_fcslen"), Form::ZeroByte(Code::Cap034)),
        allowed(named(14, "if_tsoffset"), Form::ZeroCount(Code::Cap033)),
        required(IF_HARDWARE, Form::Text, Code::Cap029),
    ],
};

/// The options of an Enhanced Packet Block (TOR-TXCAP-104; draft 4.3, Table 4).
///
/// Implements: TOR-TXCAP-104
pub(super) const PACKET: Rules = Rules {
    unknown: Code::Cap035,
    rules: &[
        allowed(COMMENT, Form::Mark),
        allowed(named(2, "epb_flags"), Form::PacketFlags),
        allowed(named(4, "epb_dropcount"), Form::ZeroCount(Code::Cap040)),
    ],
};

/// The options of the closing block, an Interface Statistics Block (TOR-TXCAP-104; draft 4.6,
/// Table 8).
///
/// Implements: TOR-TXCAP-104
pub(super) const STATISTICS: Rules = Rules {
    unknown: Code::Cap046,
    rules: &[
        required(COMMENT, Form::Totals, Code::Cap043),
        allowed(named(2, "isb_starttime"), Form::AnyCount),
        allowed(named(3, "isb_endtime"), Form::AnyCount),
        allowed(named(4, "isb_ifrecv"), Form::AnyCount),
        required(
            named(5, "isb_ifdrop"),
            Form::ZeroCount(Code::Cap044),
            Code::Cap041,
        ),
        allowed(named(6, "isb_filteraccept"), Form::AnyCount),
        required(
            named(7, "isb_osdrop"),
            Form::ZeroCount(Code::Cap045),
            Code::Cap042,
        ),
        allowed(named(8, "isb_usrdeliv"), Form::AnyCount),
    ],
};

/// The options of a clock block, an Interface Statistics Block (TOR-TXCAP-116; draft 4.6).
///
/// Implements: TOR-TXCAP-104, TOR-TXCAP-116
pub(super) const CLOCK: Rules = Rules {
    unknown: Code::Clock002,
    rules: &[required(COMMENT, Form::Clock, Code::Clock001)],
};

/// One option of a block.
#[derive(Clone, Copy)]
pub(super) struct Given<'a> {
    option: OptionType,
    /// Offset of its value in the block.
    pub(super) at: usize,
    pub(super) value: &'a [u8],
}

impl<'a> Given<'a> {
    /// What `read` makes of the value; a defect of it has its place in `block`, which holds the
    /// option.
    pub(super) fn read<T>(
        self,
        block: &Block<'_>,
        read: impl Fn(&'a [u8]) -> Result<T, Defect>,
    ) -> Result<T, PcapngError> {
        // The place lies in the value or at its end, so in the block.
        read(self.value).map_err(|d| block.error(self.at.saturating_add(d.at), d.kind, d.code))
    }
}

/// The options of one block, each of a type the block takes, given once and with a value of its
/// form.
pub(super) struct Options<'a>(Vec<Given<'a>>);

impl<'a> Options<'a> {
    /// Option `option`, or `None` when the block does not hold it.
    pub(super) fn get(&self, option: OptionType) -> Option<Given<'a>> {
        self.0.iter().find(|o| o.option == option).copied()
    }

    /// Option `option`, a defect `missing` of the whole `block` when it does not hold it.
    pub(super) fn needed(
        &self,
        block: &Block<'_>,
        option: OptionType,
        missing: Code,
    ) -> Result<Given<'a>, PcapngError> {
        let kind = PcapngErrorKind::MissingOption(option.name);
        self.get(option)
            .ok_or_else(|| block.error(0, kind, missing))
    }
}

/// Reads the options of `block`, which begin at offset `at` of it and end at its last total
/// length, by the rules `of_block`. An option missing is a defect of the whole block, given
/// when its list has no other.
///
/// Implements: TOR-TXCAP-102, TOR-TXCAP-103, TOR-TXCAP-104
pub(super) fn read<'a>(
    block: &Block<'a>,
    mut at: usize,
    of_block: &Rules,
) -> Result<Options<'a>, PcapngError> {
    // Every type is taken once, so there are at most as many options as rules.
    let mut options = Options(Vec::new());
    loop {
        let rest = block.body_from(at);
        if rest.is_empty() {
            break;
        }
        let code = block.u16(at)?;
        // An offset within the block, as every sum below.
        let at_length = at.saturating_add(AT_LENGTH);
        let at_value = at.saturating_add(HEADER_LEN);
        if code == END.code {
            let length = block.u16(at_length)?;
            if length != 0 {
                let name = END.name;
                let kind = PcapngErrorKind::OptionLength { name, length };
                return Err(block.error(at_length, kind, Code::Cap025));
            }
            if !block.body_from(at_value).is_empty() {
                return Err(block.error(at_value, PcapngErrorKind::AfterOptions, Code::Cap023));
            }
            break;
        }
        let Some(rule) = of_block.rules.iter().find(|r| r.option.code == code) else {
            let kind = PcapngErrorKind::UnknownOption(code);
            return Err(block.error(at, kind, of_block.unknown));
        };
        let option = rule.option;
        if options.get(option).is_some() {
            let kind = PcapngErrorKind::RepeatedOption(option.name);
            return Err(block.error(at, kind, Code::Cap024));
        }
        let length = block.u16(at_length)?;
        if rule.form.length().is_some_and(|l| l != length) {
            let name = option.name;
            let kind = PcapngErrorKind::OptionLength { name, length };
            return Err(block.error(at_length, kind, rule.form.off_length()));
        }
        let room = block.body_from(at_value);
        let written = padded(usize::from(length)).filter(|n| *n <= room.len());
        let value = room.get(..usize::from(length));
        let (Some(written), Some(value)) = (written, value) else {
            let kind = PcapngErrorKind::CutOption(option.name);
            return Err(block.error(at_length, kind, Code::Cap022));
        };
        let given = Given {
            option,
            at: at_value,
            value,
        };
        given.read(block, |v| rule.form.check(option.name, v, block.order))?;
        options.0.push(given);
        at = at_value.saturating_add(written);
    }
    for rule in of_block.rules {
        if let Some(missing) = rule.missing {
            options.needed(block, rule.option, missing)?;
        }
    }
    Ok(options)
}

/// The resolution the value of `if_tsresol` names; `None` for any but us and ns.
///
/// Implements: TOR-TXCAP-103
pub(super) fn resolution(value: &[u8]) -> Option<Resolution> {
    match value {
        [MICROS] => Some(Resolution::Micros),
        [NANOS] => Some(Resolution::Nanos),
        _ => None,
    }
}
