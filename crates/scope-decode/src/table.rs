// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Strict decoder of the configuration table, format version 6 (HLR-CFG-003 to 006, 008, 009,
//! 029 to 031, 038, 041 to 043): a 64-byte header, VL records, port records and the schedule
//! entries of one 128 ms period, every number big-endian and unsigned (the port name is ASCII
//! bytes).
//!
//! [`decode`] gives every named field and a [`TableDiagnostic`] for each place where the table
//! departs from its form: the header, size, CRC-32, layout, the values each record allows its
//! fields, reserved bytes included, and the references. Only a table it cannot read at all is a
//! fatal [`TableError`]. [`decode_first`] keeps the first diagnostic alone and reads no record of a
//! table its header refuses. The rules between the records are not judged here but by
//! [`rules`](crate::rules::rules). [`read`] reads a table of format version 5 too, and judges
//! nothing.

use std::fmt;
use std::ops::RangeInclusive;

use crate::bytes::{be16, be32};
use crate::crc::crc32;

mod form;

/// Nanoseconds in a millisecond.
const NS_PER_MS: i64 = 1_000_000;

/// Magic at offset 0 (`ESCT`).
pub const MAGIC: u32 = 0x4553_4354;
/// The format version judged.
pub const VERSION: u16 = 6;
/// The oldest format version [`read`] takes.
const OLDEST_READ: u16 = 5;
/// Bytes of the header.
pub const HEADER_LEN: usize = 64;
/// Bytes of one VL record.
pub const VL_LEN: usize = 16;
/// Bytes of one port record.
pub const PORT_LEN: usize = 56;
/// Bytes of one schedule entry.
pub const ENTRY_LEN: usize = 8;
/// Bytes of a port name.
pub const NAME_LEN: usize = 32;
/// First byte the CRC-32 covers (HLR-CFG-009).
pub const CRC_START: usize = 16;

/// Direction TX of a VL or port.
pub const DIR_TX: u8 = 1;
/// Direction RX of a VL or port.
pub const DIR_RX: u8 = 2;
/// TX bit of a schedule entry's action.
pub const ACT_TX: u8 = 1;
/// RX bit of a schedule entry's action.
pub const ACT_RX: u8 = 2;
/// [`PortDef::mode`] of a sampling port.
pub const MODE_SAMPLING: u8 = 1;
/// [`PortDef::mode`] of a queuing port.
pub const MODE_QUEUING: u8 = 2;
/// [`PortDef::mode`] of a SAP port (service access point).
pub const MODE_SAP: u8 = 3;
/// [`PortDef::dst_kind`] of a multicast destination.
pub const DST_MULTICAST: u8 = 1;
/// [`PortDef::dst_kind`] of a unicast destination.
pub const DST_UNICAST: u8 = 2;
/// Bit of network A in a VL's `networks`.
pub const NETWORK_A: u8 = 0x01;
/// Bit of network B in a VL's `networks`.
pub const NETWORK_B: u8 = 0x02;
/// Schedule period, us: an entry's time is below it.
pub const PERIOD_US: u32 = 128_000;
/// Schedule period, ms ([`PERIOD_US`] in ms; a u32 always fits in an i64).
pub const PERIOD_MS: i64 = PERIOD_US as i64 / 1000;
/// The VL index of an entry without a VL.
pub const NO_VL: u16 = 0xFFFF;

/// Header offset of `magic` (u32).
pub const H_MAGIC: usize = 0;
/// Header offset of `format_version` (u16).
pub const H_VERSION: usize = 4;
/// Header offset of `header_size` (u16).
pub const H_HEADER_SIZE: usize = 6;
/// Header offset of `total_size` (u32).
pub const H_TOTAL_SIZE: usize = 8;
/// Header offset of `crc32` (u32).
pub const H_CRC: usize = 12;
/// Header offset of `config_id` (u32).
pub const H_CONFIG_ID: usize = 16;
/// Header offset of `bsp_id` (u32).
pub const H_BSP_ID: usize = 20;
/// Header offset of `late_reaction` (u8).
pub const H_LATE_REACTION: usize = 24;
/// Header offset of `late_m` (u8).
pub const H_LATE_M: usize = 25;
/// Header offset of `accident_limit` (u8).
pub const H_ACCIDENT_LIMIT: usize = 26;
/// Header offset of `speed` (u32, Mb/s).
pub const H_SPEED: usize = 36;
/// Header offset of `mac_const` (u32).
pub const H_MAC_CONST: usize = 40;
/// Header offset of `user_id` (u16).
pub const H_USER_ID: usize = 44;
/// Header offset of `ip_ttl` (u8).
pub const H_TTL: usize = 46;
/// Header offset of `ip_tos` (u8).
pub const H_TOS: usize = 47;
/// Header offset of `vl_count` (u16).
pub const H_VL_COUNT: usize = 48;
/// Header offset of `port_count` (u16).
pub const H_PORT_COUNT: usize = 50;
/// Header offset of `sched_count` (u32).
pub const H_SCHED_COUNT: usize = 52;
/// Header offset of `vl_off` (u32).
pub const H_VL_OFF: usize = 56;
/// Header offset of `port_off` (u32).
pub const H_PORT_OFF: usize = 60;

/// VL record offset of `vl_id` (u16).
pub const V_ID: usize = 0;
/// VL record offset of `lmax` (u16).
pub const V_LMAX: usize = 2;
/// VL record offset of `skew_max_ms` (u16).
pub const V_SKEW_MAX: usize = 4;
/// VL record offset of `dir` (u8).
pub const V_DIR: usize = 6;
/// VL record offset of `bag_ms` (u8).
pub const V_BAG: usize = 7;
/// VL record offset of `networks` (u8).
pub const V_NETWORKS: usize = 8;
/// VL record offset of `sub_vl_count` (u8).
pub const V_SUB_VL_COUNT: usize = 9;
/// VL record offset of `src_partition` (u8).
pub const V_SRC_PARTITION: usize = 10;
/// VL record offset of `rx_slots` (u8).
pub const V_RX_SLOTS: usize = 11;
/// VL record offset of `integrity` (u8).
pub const V_INTEGRITY: usize = 12;
/// VL record offset of `redundancy` (u8).
pub const V_REDUNDANCY: usize = 13;

/// Port record offset of `max_msg` (u16).
pub const P_MAX_MSG: usize = 0;
/// Port record offset of `queue_depth` (u16).
pub const P_DEPTH: usize = 2;
/// Port record offset of `vl_index` (u16).
pub const P_VL: usize = 4;
/// Port record offset of `src_udp` (u16).
pub const P_SRC_UDP: usize = 6;
/// Port record offset of `dst_udp` (u16).
pub const P_DST_UDP: usize = 8;
/// Port record offset of `dst_user_id` (u16).
pub const P_DST_USER_ID: usize = 10;
/// Port record offset of `mode` (u8).
pub const P_MODE: usize = 12;
/// Port record offset of `dir` (u8).
pub const P_DIR: usize = 13;
/// Port record offset of `rx_network` (u8).
pub const P_RX_NETWORK: usize = 14;
/// Port record offset of `partition` (u8).
pub const P_PARTITION: usize = 15;
/// Port record offset of `sub_vl` (u8).
pub const P_SUB_VL: usize = 16;
/// Port record offset of `dst_kind` (u8).
pub const P_DST_KIND: usize = 17;
/// Port record offset of `dst_partition` (u8).
pub const P_DST_PARTITION: usize = 18;
/// Port record offset of `name` ([`NAME_LEN`] bytes).
pub const P_NAME: usize = 24;

/// Schedule entry offset of `time` (u32, us).
pub const E_TIME: usize = 0;
/// Schedule entry offset of `vl_index` (u16).
pub const E_VL: usize = 4;
/// Schedule entry offset of `actions` (u8).
pub const E_ACTION: usize = 6;

/// Why a file cannot be read as a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableError {
    /// Shorter than the header or the magic is not `ESCT`.
    NotTable,
    /// A format version that is not read.
    Version(u16),
    /// The records that the counts and the stored offsets name run past its end.
    Short,
}

impl fmt::Display for TableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotTable => write!(f, "not a configuration table"),
            Self::Version(v) => write!(f, "table format version {v}, expected {VERSION}"),
            Self::Short => write!(f, "table shorter than its counts"),
        }
    }
}

impl std::error::Error for TableError {}

/// One VL record (HLR-CFG-005, 031).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VlDef {
    /// VL number.
    pub vl_id: u16,
    /// Lmax, bytes from the MAC header to the FCS.
    pub lmax: u16,
    /// [`DIR_TX`] or RX.
    pub dir: u8,
    /// BAG, ms.
    pub bag_ms: u8,
    /// Bits [`NETWORK_A`], [`NETWORK_B`].
    pub networks: u8,
    /// Sub-VLs of a transmit VL.
    pub sub_vl_count: u8,
    /// Source partition of a transmit VL.
    pub src_partition: u8,
    /// Reassembly slots of a receive VL.
    pub rx_slots: u8,
    /// `SkewMax` of a receive VL with redundancy management, ms; 0 for every other VL.
    pub skew_max_ms: u16,
    /// Integrity check of a receive VL: 1 on, 2 off; 0 for a transmit VL.
    pub integrity: u8,
    /// Redundancy management of a receive VL: 1 on, 2 off; 0 for a transmit VL.
    pub redundancy: u8,
}

impl VlDef {
    /// BAG in ns.
    #[must_use]
    pub fn bag_ns(&self) -> i64 {
        // at most 255 x 10^6: never saturates
        i64::from(self.bag_ms).saturating_mul(NS_PER_MS)
    }

    /// The VL is a transmit VL and one of its networks is `network` ([`NETWORK_A`] or
    /// [`NETWORK_B`]).
    #[must_use]
    pub fn transmits_on(&self, network: u8) -> bool {
        self.dir == DIR_TX && self.networks & network != 0
    }

    /// The VL is sent on both networks.
    #[must_use]
    pub fn on_both(&self) -> bool {
        self.networks & (NETWORK_A | NETWORK_B) == NETWORK_A | NETWORK_B
    }
}

/// One port record (HLR-CFG-006, 041 to 043).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortDef {
    /// The largest message, bytes; the synthetic run sends messages of this size.
    pub max_msg: u16,
    /// Queue depth: how many messages the port queue holds, from 1 up to the maximum for a
    /// queuing or SAP port, 0 for a sampling port.
    pub depth: u16,
    /// VL index.
    pub vl: u16,
    /// Source UDP port.
    pub src_udp: u16,
    /// Destination UDP port.
    pub dst_udp: u16,
    /// `User_Defined_ID` of the End System a unicast destination names.
    pub dst_user_id: u16,
    /// Port mode: 1 sampling, 2 queuing, 3 SAP ([`MODE_SAP`]).
    pub mode: u8,
    /// [`DIR_TX`] or RX.
    pub dir: u8,
    /// Partition of this End System the port belongs to, 0 to 31; for a transmit port the
    /// source partition of its VL. It is the last byte of the IP source address
    /// `10.<user_id high>.<user_id low>.<partition>` ([`Table::user_id`]).
    pub partition: u8,
    /// Sub-VL of a transmit port.
    pub sub_vl: u8,
    /// Kind of the destination address: [`DST_MULTICAST`], [`DST_UNICAST`], or 0 for a transmit
    /// SAP port.
    pub dst_kind: u8,
    /// Partition a unicast destination names.
    pub dst_partition: u8,
    /// Network the port receives from: 0 for a transmit port; for a receive port [`NETWORK_A`],
    /// [`NETWORK_B`] or 0, none named. Whether it fits the port's VL is not judged here.
    pub rx_network: u8,
    /// Port name: printable ASCII, then zero bytes.
    pub name: [u8; NAME_LEN],
}

impl PortDef {
    /// The port is a SAP port: the partition gives the destination of each message, not the
    /// table.
    #[must_use]
    pub fn is_sap(&self) -> bool {
        self.mode == MODE_SAP
    }

    /// The IPv4 destination of the port's messages on VL number `vl_id`: `224.224.<VL ID>`
    /// (multicast) or `10.<dst_user_id>.<dst_partition>` (unicast), an ID as two bytes. `None`
    /// for a SAP port or an unknown [`Self::dst_kind`].
    #[must_use]
    pub fn dst_ip(&self, vl_id: u16) -> Option<[u8; 4]> {
        if self.is_sap() {
            return None;
        }
        match self.dst_kind {
            DST_MULTICAST => {
                let [high, low] = vl_id.to_be_bytes();
                Some([224, 224, high, low])
            }
            DST_UNICAST => {
                let [high, low] = self.dst_user_id.to_be_bytes();
                Some([10, high, low, self.dst_partition])
            }
            _ => None,
        }
    }
}

/// One schedule entry (HLR-CFG-008).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    /// Time in the period, us.
    pub time_us: u32,
    /// VL index ([`NO_VL`] for an entry without a VL).
    pub vl: u16,
    /// Action bits; [`ACT_TX`] for a transmit slot.
    pub action: u8,
}

impl Entry {
    /// The entry is a transmit slot ([`ACT_TX`] set).
    #[must_use]
    pub fn is_tx(&self) -> bool {
        self.action & ACT_TX != 0
    }
}

/// A table: every named field but the magic and the version. The counts are the lengths of `vls`,
/// `ports` and `entries`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// Header size as written.
    pub header_size: u16,
    /// Total size as written.
    pub total_size: u32,
    /// CRC-32 as written.
    pub crc32: u32,
    /// Configuration identification of the integrator.
    pub config_id: u32,
    /// BSP ID of the BSP file the table was built with.
    pub bsp_id: u32,
    /// Reaction to repeated late schedule entries.
    pub late_reaction: u8,
    /// Consecutive late entries that trigger the reaction.
    pub late_m: u8,
    /// Accident reset limit.
    pub accident_limit: u8,
    /// Link speed, Mb/s.
    pub speed_mbps: u32,
    /// First four bytes of every VL destination MAC.
    pub mac_const: [u8; 4],
    /// `User_Defined_ID` of this End System: bytes 3–4 of the source MAC
    /// `02:00:00:<high>:<low>:<interface byte>` and bytes 1–2 of the IP source address.
    pub user_id: u16,
    /// IPv4 TTL of the VL frames.
    pub ttl: u8,
    /// IPv4 TOS of the VL frames.
    pub tos: u8,
    /// Offset of the VL records as written.
    pub vl_off: u32,
    /// Offset of the port records as written.
    pub port_off: u32,
    /// VL records, in table order (a VL index points into it).
    pub vls: Vec<VlDef>,
    /// Port records, in table order.
    pub ports: Vec<PortDef>,
    /// Schedule entries of one period, in table order.
    pub entries: Vec<Entry>,
}

impl Table {
    /// The VL record an entry names (`None` for an index out of range).
    #[must_use]
    pub fn entry_vl(&self, e: &Entry) -> Option<&VlDef> {
        self.vls.get(usize::from(e.vl))
    }

    /// Entries with the TX bit and a valid VL index, with their index in `entries`.
    pub fn tx_entries(&self) -> impl Iterator<Item = (usize, &Entry)> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.is_tx() && self.entry_vl(e).is_some())
    }

    /// The VL record with id `vl_id`.
    #[must_use]
    pub fn vl_by_id(&self, vl_id: u16) -> Option<&VlDef> {
        self.vls.iter().find(|v| v.vl_id == vl_id)
    }
}

/// Where a diagnostic lies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TablePlace {
    /// The header field at this offset.
    Header {
        /// Offset of the field.
        offset: usize,
    },
    /// VL record of this index.
    Vl(u16),
    /// Port record of this index.
    Port(u16),
    /// Schedule entry of this index.
    Entry(u32),
}

/// What a diagnostic of a table says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableDiagnosticKind {
    /// `header_size` is not 64.
    HeaderSize(u16),
    /// `total_size` differs from the size of the layout (HLR-CFG-003) or from the bytes present.
    TotalSize {
        /// As written.
        field: u32,
        /// 64 + 16 x VLs + 56 x ports + 8 x entries.
        layout: u64,
        /// Bytes present.
        actual: usize,
    },
    /// The CRC-32 over bytes 16 to `min(total_size, length) - 1` is not the one written.
    Crc {
        /// As written.
        field: u32,
        /// Computed.
        computed: u32,
    },
    /// `vl_off` is not 64 or `port_off` not 64 + 16 x VLs.
    Layout {
        /// As written.
        vl_off: u32,
        /// As written.
        port_off: u32,
    },
    /// A field holds a number its record does not allow it.
    Field {
        /// Its name in the table's format.
        name: &'static str,
        /// As written.
        value: u32,
    },
    /// A reserved byte is not 0, the first one of the record.
    Reserved {
        /// Its offset in the record.
        offset: usize,
    },
    /// A port name is not 1 to 31 bytes of printable ASCII without the space, then zero bytes.
    PortName,
    /// A port's VL index is at or above the VL count.
    PortVl(u16),
    /// An entry's VL index names no record and is not [`NO_VL`], or a TX entry names no VL.
    EntryVl(u16),
    /// An entry's time is at or above the period, us.
    EntryTime(u32),
}

/// A departure of a table from its format, with its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableDiagnostic {
    /// Where.
    pub place: TablePlace,
    /// What.
    pub kind: TableDiagnosticKind,
}

/// A decoded table and its diagnostics: those of the header, then of the VL, port and entry
/// records, within each in the order the decoder looks at the fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedTable {
    /// Every field; the header alone when [`decode_first`] found its diagnostic there.
    pub table: Table,
    /// Each place where the table departs from its format.
    pub diagnostics: Vec<TableDiagnostic>,
}

/// Decodes a configuration table of format version [`VERSION`].
///
/// The records are read at the stored offsets `vl_off`, `port_off` and after the port records;
/// a table that departs from the format elsewhere decodes with a diagnostic.
///
/// # Errors
/// [`TableError::NotTable`] for a file shorter than the header or a wrong magic,
/// [`TableError::Version`] for a version other than [`VERSION`], [`TableError::Short`] when the
/// records its counts and offsets name run past its end.
pub fn decode(b: &[u8]) -> Result<DecodedTable, TableError> {
    decode_into(b, Found::at_most(usize::MAX))
}

/// Decodes a table as [`decode`] does, but keeps its first diagnostic alone, and when that one is
/// of the header, reads no record: the memory it takes grows neither with the number of defects
/// nor with record counts the format does not allow.
///
/// # Errors
/// Those of [`decode`].
pub fn decode_first(b: &[u8]) -> Result<DecodedTable, TableError> {
    decode_into(b, Found::at_most(1))
}

/// Reads a configuration table of format version 5 or [`VERSION`] and judges nothing: any table
/// whose records lie inside it is read as it stands, however far it departs from the format
/// elsewhere.
///
/// The four fields that version 6 adds ([`VlDef::skew_max_ms`], [`VlDef::integrity`],
/// [`VlDef::redundancy`], [`PortDef::rx_network`]) hold the bytes at their places in a table of
/// version 5 too, where these are reserved, 0 in a right table.
///
/// # Errors
/// Those of [`decode`], but [`TableError::Version`] for a version other than 5 and [`VERSION`].
pub fn read(b: &[u8]) -> Result<Table, TableError> {
    let (mut table, counts) = head(b, OLDEST_READ..=VERSION)?;
    Records::of(b, &table, counts)?.read_into(&mut table)?;
    Ok(table)
}

/// The table bytes `b` decoded, with those of its diagnostics that `found`, still empty, keeps.
fn decode_into(b: &[u8], mut found: Found) -> Result<DecodedTable, TableError> {
    let (mut table, counts) = head(b, VERSION..=VERSION)?;
    let records = Records::of(b, &table, counts)?;
    header_diagnostics(b, &table, counts, &mut found);
    if !found.is_full() {
        records.read_into(&mut table)?;
        form::vls(records.vls, &table, &mut found);
        form::ports(records.ports, &table, &mut found);
        form::entries(records.entries, &table, &mut found);
    }
    Ok(DecodedTable {
        table,
        diagnostics: found.kept,
    })
}

/// The diagnostics of the header of the table bytes `b`, as [`decode`] gives them, from the header
/// alone: also for a table whose records run past its end.
///
/// # Errors
/// [`TableError::NotTable`] for a file shorter than the header or a wrong magic,
/// [`TableError::Version`] for a version other than [`VERSION`].
pub fn header_check(b: &[u8]) -> Result<Vec<TableDiagnostic>, TableError> {
    let (table, counts) = head(b, VERSION..=VERSION)?;
    let mut found = Found::at_most(usize::MAX);
    header_diagnostics(b, &table, counts, &mut found);
    Ok(found.kept)
}

/// The diagnostics found, of which the first `most` are kept.
struct Found {
    /// Those kept, in the order found.
    kept: Vec<TableDiagnostic>,
    /// How many are kept at most.
    most: usize,
}

impl Found {
    /// None yet, to keep the first `most`.
    fn at_most(most: usize) -> Found {
        Found {
            kept: Vec::new(),
            most,
        }
    }

    /// No further one is kept.
    fn is_full(&self) -> bool {
        self.kept.len() >= self.most
    }

    /// Takes the next one found.
    fn push(&mut self, diagnostic: TableDiagnostic) {
        if !self.is_full() {
            self.kept.push(diagnostic);
        }
    }
}

/// The numbers of records the header gives.
#[derive(Debug, Clone, Copy)]
struct Counts {
    /// VL records.
    vls: usize,
    /// Port records.
    ports: usize,
    /// Schedule entries.
    entries: usize,
}

/// The header fields of the table bytes `b`, without records, and its record counts; refused when
/// its format version is none of `versions`.
fn head(b: &[u8], versions: RangeInclusive<u16>) -> Result<(Table, Counts), TableError> {
    let head = b.get(..HEADER_LEN).ok_or(TableError::NotTable)?;
    if be32(head, H_MAGIC) != Some(MAGIC) {
        return Err(TableError::NotTable);
    }
    let version = be16(head, H_VERSION).ok_or(TableError::NotTable)?;
    if !versions.contains(&version) {
        return Err(TableError::Version(version));
    }
    let table = read_header(head).ok_or(TableError::NotTable)?;
    let counts = counts(head).ok_or(TableError::NotTable)?;
    Ok((table, counts))
}

/// The bytes of the records of a table, each kind one after the other.
struct Records<'a> {
    /// The VL records.
    vls: &'a [u8],
    /// The port records.
    ports: &'a [u8],
    /// The schedule entries.
    entries: &'a [u8],
}

impl<'a> Records<'a> {
    /// Those of the table bytes `b` with these header fields and counts, at the stored offsets, the
    /// entries after the ports; [`TableError::Short`] when they run past its end.
    fn of(b: &'a [u8], header: &Table, counts: Counts) -> Result<Records<'a>, TableError> {
        let offset = |v: u32| usize::try_from(v).map_err(|_| TableError::NotTable);
        let port_off = offset(header.port_off)?;
        let vls = region(b, offset(header.vl_off)?, counts.vls, VL_LEN)?;
        let ports = region(b, port_off, counts.ports, PORT_LEN)?;
        let entry_off = port_off.checked_add(ports.len()).ok_or(TableError::Short)?;
        let entries = region(b, entry_off, counts.entries, ENTRY_LEN)?;
        Ok(Records {
            vls,
            ports,
            entries,
        })
    }

    /// Reads them into `table`.
    fn read_into(&self, table: &mut Table) -> Result<(), TableError> {
        table.vls = records(self.vls, VL_LEN, read_vl)?;
        table.ports = records(self.ports, PORT_LEN, read_port)?;
        table.entries = records(self.entries, ENTRY_LEN, read_entry)?;
        Ok(())
    }
}

/// The CRC-32 the table bytes `b` should hold at [`H_CRC`]: over bytes [`CRC_START`] to
/// `min(total_size, b.len()) - 1` (HLR-CFG-009 names `total_size`; the minimum keeps a short file
/// readable). A `total_size` that cannot be read counts as `b.len()`.
#[must_use]
pub fn table_crc(b: &[u8]) -> u32 {
    let actual = b.len();
    let end = be32(b, H_TOTAL_SIZE)
        .and_then(|total| usize::try_from(total).ok())
        .map_or(actual, |total| total.min(actual));
    crc32(b.get(CRC_START..end).unwrap_or(&[]))
}

/// The record counts of the 64-byte header `h`.
fn counts(h: &[u8]) -> Option<Counts> {
    Some(Counts {
        vls: usize::from(be16(h, H_VL_COUNT)?),
        ports: usize::from(be16(h, H_PORT_COUNT)?),
        entries: usize::try_from(be32(h, H_SCHED_COUNT)?).ok()?,
    })
}

/// The `n` records of `len` bytes from `off` in `b`, or [`TableError::Short`] when they run past
/// its end.
fn region(b: &[u8], off: usize, n: usize, len: usize) -> Result<&[u8], TableError> {
    let end = n
        .checked_mul(len)
        .and_then(|size| off.checked_add(size))
        .ok_or(TableError::Short)?;
    b.get(off..end).ok_or(TableError::Short)
}

/// Each `len`-byte record of `bytes` read by `read`, in order.
fn records<T>(
    bytes: &[u8],
    len: usize,
    read: fn(&[u8]) -> Option<T>,
) -> Result<Vec<T>, TableError> {
    bytes
        .chunks_exact(len)
        .map(read)
        .collect::<Option<Vec<T>>>()
        .ok_or(TableError::Short)
}

/// The header fields of the 64-byte header `h`, without records.
fn read_header(h: &[u8]) -> Option<Table> {
    let byte = |at: usize| h.get(at).copied();
    Some(Table {
        header_size: be16(h, H_HEADER_SIZE)?,
        total_size: be32(h, H_TOTAL_SIZE)?,
        crc32: be32(h, H_CRC)?,
        config_id: be32(h, H_CONFIG_ID)?,
        bsp_id: be32(h, H_BSP_ID)?,
        late_reaction: byte(H_LATE_REACTION)?,
        late_m: byte(H_LATE_M)?,
        accident_limit: byte(H_ACCIDENT_LIMIT)?,
        speed_mbps: be32(h, H_SPEED)?,
        mac_const: be32(h, H_MAC_CONST)?.to_be_bytes(),
        user_id: be16(h, H_USER_ID)?,
        ttl: byte(H_TTL)?,
        tos: byte(H_TOS)?,
        vl_off: be32(h, H_VL_OFF)?,
        port_off: be32(h, H_PORT_OFF)?,
        vls: Vec::new(),
        ports: Vec::new(),
        entries: Vec::new(),
    })
}

/// The VL record `r`.
fn read_vl(r: &[u8]) -> Option<VlDef> {
    let byte = |at: usize| r.get(at).copied();
    Some(VlDef {
        vl_id: be16(r, V_ID)?,
        lmax: be16(r, V_LMAX)?,
        dir: byte(V_DIR)?,
        bag_ms: byte(V_BAG)?,
        networks: byte(V_NETWORKS)?,
        sub_vl_count: byte(V_SUB_VL_COUNT)?,
        src_partition: byte(V_SRC_PARTITION)?,
        rx_slots: byte(V_RX_SLOTS)?,
        skew_max_ms: be16(r, V_SKEW_MAX)?,
        integrity: byte(V_INTEGRITY)?,
        redundancy: byte(V_REDUNDANCY)?,
    })
}

/// The port record `r`.
fn read_port(r: &[u8]) -> Option<PortDef> {
    let byte = |at: usize| r.get(at).copied();
    Some(PortDef {
        max_msg: be16(r, P_MAX_MSG)?,
        depth: be16(r, P_DEPTH)?,
        vl: be16(r, P_VL)?,
        src_udp: be16(r, P_SRC_UDP)?,
        dst_udp: be16(r, P_DST_UDP)?,
        dst_user_id: be16(r, P_DST_USER_ID)?,
        mode: byte(P_MODE)?,
        dir: byte(P_DIR)?,
        partition: byte(P_PARTITION)?,
        sub_vl: byte(P_SUB_VL)?,
        dst_kind: byte(P_DST_KIND)?,
        dst_partition: byte(P_DST_PARTITION)?,
        rx_network: byte(P_RX_NETWORK)?,
        name: *r.get(P_NAME..)?.first_chunk()?,
    })
}

/// The schedule entry `r`.
fn read_entry(r: &[u8]) -> Option<Entry> {
    Some(Entry {
        time_us: be32(r, E_TIME)?,
        vl: be16(r, E_VL)?,
        action: r.get(E_ACTION).copied()?,
    })
}

/// Adds the header diagnostics of table `t` decoded from `b` with these record counts: header
/// size, total size, CRC, the other fields, layout.
fn header_diagnostics(b: &[u8], t: &Table, counts: Counts, out: &mut Found) {
    let at = |offset, kind| TableDiagnostic {
        place: TablePlace::Header { offset },
        kind,
    };
    if usize::from(t.header_size) != HEADER_LEN {
        out.push(at(
            H_HEADER_SIZE,
            TableDiagnosticKind::HeaderSize(t.header_size),
        ));
    }
    let layout = layout_size(counts);
    let actual = b.len();
    if u64::from(t.total_size) != layout || usize::try_from(t.total_size).ok() != Some(actual) {
        let kind = TableDiagnosticKind::TotalSize {
            field: t.total_size,
            layout,
            actual,
        };
        out.push(at(H_TOTAL_SIZE, kind));
    }
    let computed = table_crc(b);
    if computed != t.crc32 {
        let kind = TableDiagnosticKind::Crc {
            field: t.crc32,
            computed,
        };
        out.push(at(H_CRC, kind));
    }
    form::header(b, t, counts, out);
    let vl_ok = usize::try_from(t.vl_off).ok() == Some(HEADER_LEN);
    let port_off = counts
        .vls
        .checked_mul(VL_LEN)
        .and_then(|s| s.checked_add(HEADER_LEN));
    if !vl_ok || usize::try_from(t.port_off).ok() != port_off {
        let kind = TableDiagnosticKind::Layout {
            vl_off: t.vl_off,
            port_off: t.port_off,
        };
        out.push(at(H_VL_OFF, kind));
    }
}

/// The size of HLR-CFG-003 for these counts: 64 + 16 x VLs + 56 x ports + 8 x entries.
/// With the counts of the header's fields (u16, u16, u32) it is below 2^36, so the saturating
/// steps never saturate.
fn layout_size(counts: Counts) -> u64 {
    let part = |n: usize, len: usize| {
        u64::try_from(n)
            .unwrap_or(u64::MAX)
            .saturating_mul(u64::try_from(len).unwrap_or(u64::MAX))
    };
    part(counts.vls, VL_LEN)
        .saturating_add(part(counts.ports, PORT_LEN))
        .saturating_add(part(counts.entries, ENTRY_LEN))
        .saturating_add(part(1, HEADER_LEN))
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on constants"
)]
mod tests;
