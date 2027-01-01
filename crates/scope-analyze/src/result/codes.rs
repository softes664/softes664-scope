// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The codes of the reasons the result file gives, the live ones of the dictionary
//! (`dictionary/reasons.tsv`): of what kind a reason is, for which requirement and at which place
//! it stands, which values it has, and in which state its condition is judged. The words for a
//! reader (the description, the header fields concerned) are in the dictionary alone.

/// The version of the dictionary the codes are of.
pub const VERSION: u32 = 3;

/// What a reason says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A requirement on the End System does not hold.
    Failure,
    /// A file is not one the analyzer judges.
    InputError,
    /// Something could not be judged.
    NotJudged,
}

/// Where a reason stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceKind {
    /// At a frame of a capture.
    Frame,
    /// At a TX entry of the schedule in one of its periods.
    Entry,
    /// At a VL of the table.
    Vl,
    /// At the run.
    Run,
    /// At an input file.
    File,
}

/// The form of a value (TOR-TXCAP-157).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// A decimal number.
    Number,
    /// The number of a record of a capture.
    Record,
    /// Whole ns.
    Ns,
    /// One byte in hex.
    Hex2,
    /// Two bytes in hex.
    Hex4,
    /// Four bytes in hex.
    Hex8,
    /// A MAC address.
    Mac,
    /// An IPv4 address.
    Ip,
    /// The identifier of a VL.
    Vl,
    /// A stamp in s, or that the time is not known.
    Time,
}

/// A state in which alone the condition of a code is judged (TOR-TXCAP-161).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// The frame holds its `EtherType` whole.
    EthType,
    /// The frame holds the total length of its IPv4 header whole.
    IpLength,
    /// The frame holds its IPv4 header whole.
    IpHeader,
    /// The first fragment of the datagram holds a whole UDP header.
    UdpHeader,
    /// No two frames of a VL are closer than its BAG allows (TOR-TXCAP-091).
    BagKept,
    /// The run has a placement.
    Placed,
    /// The run has a placement that fits.
    Fitting,
    /// The run has a placement, and it fits or the capture has no pause.
    Sure,
    /// The run takes no placement (TOR-TXCAP-114).
    Unplaced,
    /// No placement fits or is taken, and one is told all the same (TOR-TXCAP-146).
    Told,
    /// No placement fits or is taken, and none is told.
    Untold,
}

impl When {
    /// Whether it holds for a run as a whole by what is known of its placement. The others hold
    /// for a frame or a datagram, or before there is a placement, and are asked where such a
    /// condition is judged.
    #[must_use]
    pub fn is_of_placement(self) -> bool {
        match self {
            When::Placed
            | When::Fitting
            | When::Sure
            | When::Unplaced
            | When::Told
            | When::Untold => true,
            When::EthType | When::IpLength | When::IpHeader | When::UdpHeader | When::BagKept => {
                false
            }
        }
    }
}

/// The detail lines of a run that ends in an input error without a defect of a file
/// (TOR-TXCAP-159, TOR-TXCAP-160).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lines {
    /// No frame has a place.
    FitsNone,
    /// The frames before the first pause in doubt have one.
    FitsSeveral,
    /// Every frame has one.
    FitsYes,
    /// No frame of the comparison has a copy.
    Unjudged,
    /// The pairs of the comparison.
    Pairs,
}

/// The causes of an input error that are given together: those of the lowest group with one
/// (TOR-TXCAP-158).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Group {
    /// Its number.
    pub number: u8,
    /// The detail lines before its reasons.
    pub lines: Lines,
}

/// What the dictionary says of a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    /// The code as written.
    pub text: &'static str,
    /// Its kind.
    pub kind: Kind,
    /// The number of its requirement (`nnn` of `TOR-TXCAP-nnn`).
    pub uid: u16,
    /// Its place.
    pub place: PlaceKind,
    /// The keys of its values with their forms, in the order written.
    pub values: &'static [(&'static str, Form)],
    /// The states that all have to hold; none when its condition is judged in every run.
    pub when: &'static [When],
    /// Its group, when it can end a run in an input error without a defect of a file.
    pub group: Option<Group>,
}

/// The first of `groups`, if there is one.
const fn first(groups: &[Group]) -> Option<Group> {
    match groups {
        [group, ..] => Some(*group),
        [] => None,
    }
}

/// Makes [`Code`] of one line per code: its name, text, kind, requirement and place, its values
/// (`[key Form, ...]`), the states it is judged in (`when [State, ...]`) and its group with the
/// detail lines (`group number Lines`).
macro_rules! codes {
    ($($name:ident $text:literal $kind:ident $uid:literal $place:ident
        $([$($key:ident $form:ident),+])? $(when [$($when:ident),+])?
        $(group $number:literal $lines:ident)?;)+) => {
        /// The code of a reason. Its order is the byte order of the texts, in which the reasons of
        /// one place stand.
        ///
        /// Implements: TOR-TXCAP-141
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub enum Code {
            $(#[doc = $text] $name,)+
        }

        impl Code {
            /// Every code, in order.
            pub const ALL: &'static [Code] = &[$(Code::$name),+];

            /// What the dictionary says of the code.
            ///
            /// Implements: TOR-TXCAP-141, TOR-TXCAP-157, TOR-TXCAP-161
            #[must_use]
            pub fn facts(self) -> &'static Facts {
                match self {
                    $(Code::$name => const {
                        &Facts {
                            text: $text,
                            kind: Kind::$kind,
                            uid: $uid,
                            place: PlaceKind::$place,
                            values: &[$($((stringify!($key), Form::$form)),+)?],
                            when: &[$($(When::$when),+)?],
                            group: first(&[$(Group {
                                number: $number,
                                lines: Lines::$lines,
                            })?]),
                        }
                    },)+
                }
            }
        }
    };
}

codes! {
    Cap001 "CAP-001" InputError 4 File;
    Cap002 "CAP-002" InputError 4 File;
    Cap003 "CAP-003" InputError 4 File;
    Cap004 "CAP-004" InputError 4 File;
    Cap005 "CAP-005" InputError 4 File;
    Cap006 "CAP-006" InputError 4 File;
    Cap007 "CAP-007" InputError 4 File;
    Cap008 "CAP-008" InputError 4 File;
    Cap009 "CAP-009" InputError 4 File;
    Cap010 "CAP-010" InputError 4 File;
    Cap011 "CAP-011" InputError 4 File;
    Cap012 "CAP-012" InputError 4 File;
    Cap013 "CAP-013" InputError 4 File;
    Cap014 "CAP-014" InputError 4 File;
    Cap015 "CAP-015" InputError 4 File;
    Cap016 "CAP-016" InputError 4 File;
    Cap017 "CAP-017" InputError 102 File;
    Cap018 "CAP-018" InputError 102 File;
    Cap019 "CAP-019" InputError 102 File;
    Cap020 "CAP-020" InputError 102 File;
    Cap021 "CAP-021" InputError 102 File;
    Cap022 "CAP-022" InputError 102 File;
    Cap023 "CAP-023" InputError 102 File;
    Cap024 "CAP-024" InputError 102 File;
    Cap025 "CAP-025" InputError 102 File;
    Cap026 "CAP-026" InputError 103 File;
    Cap027 "CAP-027" InputError 103 File;
    Cap028 "CAP-028" InputError 103 File;
    Cap029 "CAP-029" InputError 103 File;
    Cap030 "CAP-030" InputError 103 File;
    Cap031 "CAP-031" InputError 103 File;
    Cap032 "CAP-032" InputError 103 File;
    Cap033 "CAP-033" InputError 103 File;
    Cap034 "CAP-034" InputError 103 File;
    Cap035 "CAP-035" InputError 104 File;
    Cap036 "CAP-036" InputError 104 File;
    Cap037 "CAP-037" InputError 104 File;
    Cap038 "CAP-038" InputError 104 File;
    Cap039 "CAP-039" InputError 104 File;
    Cap040 "CAP-040" InputError 104 File;
    Cap041 "CAP-041" InputError 104 File;
    Cap042 "CAP-042" InputError 104 File;
    Cap043 "CAP-043" InputError 104 File;
    Cap044 "CAP-044" InputError 104 File;
    Cap045 "CAP-045" InputError 104 File;
    Cap046 "CAP-046" InputError 104 File;
    Cap047 "CAP-047" InputError 106 File;
    Cap048 "CAP-048" InputError 106 File;
    Cap049 "CAP-049" InputError 108 File;
    Cap050 "CAP-050" InputError 108 File;
    Cap051 "CAP-051" InputError 108 File;
    Cap052 "CAP-052" InputError 108 File;
    Cap053 "CAP-053" InputError 108 File;
    Cap054 "CAP-054" InputError 108 File;
    Cap055 "CAP-055" InputError 108 File;
    Clock001 "CLOCK-001" InputError 116 File;
    Clock002 "CLOCK-002" InputError 116 File;
    Clock003 "CLOCK-003" InputError 116 File;
    Clock004 "CLOCK-004" InputError 116 File;
    Clock005 "CLOCK-005" InputError 116 File;
    Clock006 "CLOCK-006" InputError 116 File;
    Clock007 "CLOCK-007" InputError 116 File;
    Clock008 "CLOCK-008" InputError 116 File;
    Clock009 "CLOCK-009" InputError 116 File;
    Clock010 "CLOCK-010" InputError 116 File;
    Clock011 "CLOCK-011" InputError 128 File;
    Clock012 "CLOCK-012" InputError 128 File;
    Clock013 "CLOCK-013" InputError 131 File;
    Clock014 "CLOCK-014" InputError 131 File;
    Clock015 "CLOCK-015" InputError 131 File;
    Clock016 "CLOCK-016" InputError 131 File;
    Clock017 "CLOCK-017" InputError 131 File;
    Dual001 "DUAL-001" Failure 121 Frame [length Number];
    Dual002 "DUAL-002" Failure 121 Frame [number Number];
    Dual003 "DUAL-003" Failure 121 Frame [number Number, other Record, nearer Record];
    Dual004 "DUAL-004" Failure 121 Frame [number Number, other Record, low Ns, high Ns];
    Dual005 "DUAL-005" Failure 123 Frame [copy Record, length Number, copy_length Number];
    Dual006 "DUAL-006" Failure 123 Frame [copy Record, offset Number, bytes Number];
    Dual007 "DUAL-007" Failure 124 Frame [copy Record, low Ns, high Ns];
    Dual008 "DUAL-008" Failure 124 Frame [copy Record, low Ns, high Ns];
    Dual009 "DUAL-009" NotJudged 118 Run group 50 Unjudged;
    Dual010 "DUAL-010" NotJudged 118 Run group 50 Unjudged;
    Dual011 "DUAL-011" NotJudged 118 Run group 50 Unjudged;
    Dual012 "DUAL-012" NotJudged 118 Run group 50 Unjudged;
    Dual013 "DUAL-013" NotJudged 125 Frame [copy Record, low Ns, high Ns] group 60 Pairs;
    Dual014 "DUAL-014" NotJudged 127 Vl group 60 Pairs;
    Eth001 "ETH-001" Failure 30 Frame [found Mac, expected Mac];
    Eth002 "ETH-002" Failure 31 Frame [length Number];
    Eth003 "ETH-003" Failure 31 Frame [found Hex8, expected Hex8];
    Eth004 "ETH-004" Failure 31 Frame [found Hex4];
    Eth005 "ETH-005" Failure 31 Frame [found Hex4];
    Eth006 "ETH-006" Failure 31 Frame [found Hex4] when [EthType];
    Eth007 "ETH-007" Failure 32 Frame [length Number];
    Eth008 "ETH-008" Failure 32 Frame [found Number, expected Number] when [IpLength];
    Eth009 "ETH-009" Failure 32 Frame [found Number, limit Number];
    Eth010 "ETH-010" Failure 39 Frame [offset Number, found Hex2] when [IpLength];
    Eth011 "ETH-011" NotJudged 39 Frame;
    File001 "FILE-001" InputError 11 File;
    Ipv4001 "IPV4-001" Failure 33 Frame [length Number];
    Ipv4002 "IPV4-002" Failure 33 Frame [found Number] when [IpHeader];
    Ipv4003 "IPV4-003" Failure 33 Frame [found Number] when [IpHeader];
    Ipv4004 "IPV4-004" Failure 33 Frame [found Hex2, expected Hex2] when [IpHeader];
    Ipv4005 "IPV4-005" Failure 33 Frame [found Number, expected Number] when [IpHeader];
    Ipv4006 "IPV4-006" Failure 33 Frame [found Number] when [IpHeader];
    Ipv4007 "IPV4-007" Failure 33 Frame when [IpHeader];
    Ipv4008 "IPV4-008" Failure 33 Frame when [IpHeader];
    Ipv4009 "IPV4-009" Failure 33 Frame [found Number] when [IpHeader];
    Ipv4010 "IPV4-010" Failure 33 Frame [found Hex4, expected Hex4] when [IpHeader];
    Ipv4011 "IPV4-011" Failure 34 Frame [found Ip, expected Ip] when [IpHeader];
    Ipv4012 "IPV4-012" Failure 34 Frame [found Ip] when [IpHeader];
    Ipv4013 "IPV4-013" NotJudged 34 Frame;
    Msg001 "MSG-001" Failure 36 Frame
        [first Record, frames Number, before Record, found Number, end Number]
        when [Sure];
    Msg002 "MSG-002" Failure 36 Frame [first Record, frames Number, found Number] when [Sure];
    Msg003 "MSG-003" Failure 37 Frame [first Record, frames Number, found Hex4] when [Sure];
    Msg004 "MSG-004" Failure 38 Frame
        [first Record, frames Number, before Record, found Number, end Number]
        when [Sure];
    Msg005 "MSG-005" Failure 38 Frame [first Record, frames Number, before Record] when [Sure];
    Msg006 "MSG-006" Failure 38 Frame [before Record, found Number] when [Sure];
    Msg007 "MSG-007" Failure 43 Frame [first Record, frames Number, size Number] when [Sure];
    Msg008 "MSG-008" Failure 43 Frame
        [first Record, frames Number, size Number, limit Number]
        when [Sure];
    Msg009 "MSG-009" Failure 43 Frame [first Record, frames Number, size Number] when [Sure];
    Msg010 "MSG-010" NotJudged 43 Frame [first Record, frames Number] when [Sure];
    Msg011 "MSG-011" NotJudged 36 Run when [Unplaced];
    Msg012 "MSG-012" NotJudged 37 Run when [Unplaced];
    Msg013 "MSG-013" NotJudged 38 Run when [Unplaced];
    Msg014 "MSG-014" NotJudged 43 Run when [Unplaced];
    Seq001 "SEQ-001" Failure 40 Frame [found Number, expected Number, before Record];
    Seq002 "SEQ-002" Failure 40 Frame [expected Number, before Record];
    Seq003 "SEQ-003" Failure 77 Frame
        [found Number, expected Number, before Record, entries Number]
        when [Fitting];
    Seq004 "SEQ-004" Failure 77 Frame [before Record] when [Placed];
    Seq005 "SEQ-005" Failure 101 Frame [found Number, expected Number, before Record] when [Sure];
    Seq006 "SEQ-006" NotJudged 77 Run when [Unplaced];
    Seq007 "SEQ-007" NotJudged 101 Run when [Unplaced];
    Setup001 "SETUP-001" InputError 105 File;
    Setup002 "SETUP-002" InputError 105 File;
    Setup003 "SETUP-003" InputError 105 File;
    Setup004 "SETUP-004" InputError 105 File;
    Setup005 "SETUP-005" InputError 105 File;
    Setup006 "SETUP-006" InputError 105 File;
    Setup007 "SETUP-007" InputError 105 File;
    Setup008 "SETUP-008" InputError 105 File;
    Setup009 "SETUP-009" InputError 105 File;
    Setup010 "SETUP-010" InputError 105 File;
    Setup011 "SETUP-011" InputError 105 File;
    Table001 "TABLE-001" NotJudged 98 Run group 10 FitsNone;
    Table002 "TABLE-002" NotJudged 98 Vl [limit Ns, distance Ns] group 10 FitsNone;
    Table003 "TABLE-003" InputError 3 File;
    Table004 "TABLE-004" InputError 3 File;
    Table005 "TABLE-005" InputError 3 File;
    Table006 "TABLE-006" InputError 3 File;
    Table007 "TABLE-007" InputError 3 File;
    Table008 "TABLE-008" InputError 3 File;
    Table009 "TABLE-009" InputError 3 File;
    Table010 "TABLE-010" InputError 3 File;
    Table011 "TABLE-011" InputError 3 File;
    Table012 "TABLE-012" InputError 3 File;
    Table013 "TABLE-013" InputError 3 File;
    Table014 "TABLE-014" InputError 3 File;
    Table015 "TABLE-015" InputError 3 File;
    Table016 "TABLE-016" InputError 3 File;
    Table017 "TABLE-017" InputError 3 File;
    Table018 "TABLE-018" InputError 3 File;
    Table019 "TABLE-019" InputError 3 File;
    Table020 "TABLE-020" InputError 3 File;
    Table021 "TABLE-021" InputError 3 File;
    Table022 "TABLE-022" InputError 3 File;
    Table023 "TABLE-023" InputError 3 File;
    Table024 "TABLE-024" InputError 3 File;
    Table025 "TABLE-025" InputError 3 File;
    Table026 "TABLE-026" InputError 3 File;
    Table027 "TABLE-027" InputError 3 File;
    Table028 "TABLE-028" InputError 3 File;
    Table029 "TABLE-029" InputError 3 File;
    Table030 "TABLE-030" InputError 3 File;
    Table031 "TABLE-031" InputError 3 File;
    Table032 "TABLE-032" InputError 3 File;
    Table033 "TABLE-033" InputError 3 File;
    Table034 "TABLE-034" InputError 3 File;
    Table035 "TABLE-035" InputError 3 File;
    Table036 "TABLE-036" InputError 3 File;
    Table037 "TABLE-037" InputError 3 File;
    Table038 "TABLE-038" InputError 3 File;
    Table039 "TABLE-039" InputError 3 File;
    Table040 "TABLE-040" InputError 3 File;
    Table041 "TABLE-041" InputError 3 File;
    Table042 "TABLE-042" InputError 3 File;
    Table043 "TABLE-043" InputError 3 File;
    Table044 "TABLE-044" InputError 3 File;
    Table045 "TABLE-045" InputError 3 File;
    Table046 "TABLE-046" InputError 3 File;
    Table047 "TABLE-047" InputError 3 File;
    Table048 "TABLE-048" InputError 3 File;
    Table049 "TABLE-049" InputError 3 File;
    Table050 "TABLE-050" InputError 3 File;
    Table051 "TABLE-051" InputError 3 File;
    Table052 "TABLE-052" InputError 3 File;
    Table053 "TABLE-053" InputError 3 File;
    Table054 "TABLE-054" InputError 3 File;
    Table055 "TABLE-055" InputError 3 File;
    Table056 "TABLE-056" InputError 3 File;
    Table057 "TABLE-057" InputError 3 File;
    Table058 "TABLE-058" InputError 3 File;
    Table059 "TABLE-059" InputError 3 File;
    Table060 "TABLE-060" InputError 3 File;
    Table061 "TABLE-061" InputError 3 File;
    Table062 "TABLE-062" InputError 3 File;
    Table063 "TABLE-063" InputError 3 File;
    Table064 "TABLE-064" InputError 96 File;
    Table065 "TABLE-065" InputError 96 File;
    Table066 "TABLE-066" InputError 96 File;
    Table067 "TABLE-067" InputError 96 File;
    Table068 "TABLE-068" InputError 96 File;
    Table069 "TABLE-069" InputError 96 File;
    Table070 "TABLE-070" InputError 96 File;
    Table071 "TABLE-071" InputError 96 File;
    Table072 "TABLE-072" InputError 97 File;
    Table073 "TABLE-073" InputError 97 File;
    Table074 "TABLE-074" InputError 97 File;
    Table075 "TABLE-075" InputError 97 File;
    Table076 "TABLE-076" InputError 97 File;
    Table077 "TABLE-077" InputError 3 File;
    Table078 "TABLE-078" InputError 3 File;
    Table079 "TABLE-079" InputError 3 File;
    Table080 "TABLE-080" InputError 3 File;
    Table081 "TABLE-081" InputError 3 File;
    Table082 "TABLE-082" InputError 3 File;
    Table083 "TABLE-083" InputError 3 File;
    Table084 "TABLE-084" InputError 3 File;
    Time001 "TIME-001" Failure 50 Run;
    Time004 "TIME-004" NotJudged 50 Run when [Unplaced];
    Time005 "TIME-005" NotJudged 94 Run when [Unplaced];
    Time006 "TIME-006" NotJudged 95 Run when [Unplaced];
    Time007 "TIME-007" NotJudged 110 Frame
        [frames Number, least Number]
        when [BagKept]
        group 20 FitsNone;
    Time008 "TIME-008" NotJudged 110 Run
        [frames Number, least Number]
        when [BagKept]
        group 20 FitsNone;
    Time009 "TIME-009" NotJudged 112 Frame
        [before Record, step Ns]
        when [BagKept]
        group 20 FitsNone;
    Time010 "TIME-010" NotJudged 99 Frame [before Record] when [BagKept] group 30 FitsSeveral;
    Time011 "TIME-011" NotJudged 109 Frame
        [before Record, step Ns, least Ns]
        when [Fitting]
        group 40 FitsYes;
    Time012 "TIME-012" NotJudged 109 Frame
        [before Record, step Ns, least Ns]
        when [Fitting]
        group 40 FitsYes;
    Time013 "TIME-013" Failure 50 Run when [Placed];
    Time014 "TIME-014" Failure 151 Frame [vl Vl, distance Ns] when [Told];
    Time015 "TIME-015" Failure 151 Frame [vl Vl, distance Ns] when [Told];
    Time016 "TIME-016" Failure 149 Entry [count Number, vl Vl, at Time] when [Told];
    Time017 "TIME-017" Failure 149 Entry [count Number, vl Vl, at Time] when [Told];
    Time018 "TIME-018" NotJudged 150 Frame when [Untold];
    Time019 "TIME-019" NotJudged 150 Run when [Untold];
    Time020 "TIME-020" Failure 152 Frame [other Record, distance Ns, least Ns];
    Time021 "TIME-021" Failure 153 Frame [other Record, distance Ns, least Ns];
    Udp001 "UDP-001" Failure 35 Frame [bytes Number] when [Placed];
    Udp002 "UDP-002" Failure 35 Frame
        [srcport Number, dstport Number, src Ip, dst Ip]
        when [Placed, UdpHeader];
    Udp003 "UDP-003" Failure 35 Frame [found Number, bytes Number] when [Placed, UdpHeader];
    Udp004 "UDP-004" Failure 35 Frame [found Number, expected Number] when [Sure, UdpHeader];
    Udp005 "UDP-005" Failure 35 Frame [found Hex4, expected Hex4] when [Sure, UdpHeader];
    Udp006 "UDP-006" NotJudged 35 Frame when [Sure, UdpHeader];
    Udp007 "UDP-007" NotJudged 35 Run when [Unplaced];
}

#[cfg(test)]
mod tests;
