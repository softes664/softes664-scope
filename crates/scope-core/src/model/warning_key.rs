// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A stable machine key per warning kind, for JSON output, and what a kind names.

use super::{Net, WarningKind};
use crate::table::{FormatError, TableError};

impl WarningKind {
    /// One value of every kind, in declaration order, with zero or empty payloads (`TableUnusable`:
    /// the file is no table); for lists by kind, such as keys or what a kind names.
    pub const ALL: [Self; 38] = [
        Self::NetworkFromInterface,
        Self::NetworksMixed { frames: 0 },
        Self::PortNetworkDiffers { port: Net::A },
        Self::IncompleteMessage,
        Self::SpeedUnknown,
        Self::ConsoleUnusable,
        Self::NoFit,
        Self::PhaseAmbiguous,
        Self::CopyMissing,
        Self::CopySkew,
        Self::CopySnDiffers,
        Self::SnRejected { psn: 0 },
        Self::SnRestart,
        Self::FrameShort,
        Self::FrameLong { lmax: 0 },
        Self::SourceMac { mac: [0; 6] },
        Self::IpChecksum {
            found: 0,
            expected: 0,
        },
        Self::IpLength { total: 0, room: 0 },
        Self::IpDestination { addr: [0; 4] },
        Self::UdpPorts,
        Self::Missing,
        Self::Unmatched,
        Self::Late,
        Self::Unparsed,
        Self::Other,
        Self::HostFrame,
        Self::NoTable,
        Self::TableUnusable(TableError::Format(FormatError::NotTable)),
        Self::NoConsole,
        Self::PeriodsDropped {
            periods: 0,
            limit: 0,
        },
        Self::FileTruncated { frames: 0 },
        Self::Drops { n: 0 },
        Self::DropsUnknown { partly: false },
        Self::StampsDropped { n: 0 },
        Self::ClockOffsetUnusable { error_ns: 0 },
        Self::CopySkewUnchecked,
        Self::LimitsImplausible,
        Self::NoFrames { periods: None },
    ];

    /// Whether a warning of this kind names a frame or a slot (`late`, `missing`); `false` for
    /// one about the whole run, a channel or a network (`no_table`, `drops`), which no search
    /// can match.
    #[must_use]
    pub fn names_target(self) -> bool {
        match self {
            Self::NetworkFromInterface
            | Self::NetworksMixed { .. }
            | Self::IncompleteMessage
            | Self::CopyMissing
            | Self::CopySkew
            | Self::CopySnDiffers
            | Self::SnRejected { .. }
            | Self::SnRestart
            | Self::FrameShort
            | Self::FrameLong { .. }
            | Self::SourceMac { .. }
            | Self::IpChecksum { .. }
            | Self::IpLength { .. }
            | Self::IpDestination { .. }
            | Self::UdpPorts
            | Self::Missing
            | Self::Unmatched
            | Self::Late
            | Self::Unparsed
            | Self::Other
            | Self::HostFrame => true,
            Self::PortNetworkDiffers { .. }
            | Self::SpeedUnknown
            | Self::ConsoleUnusable
            | Self::NoFit
            | Self::PhaseAmbiguous
            | Self::NoTable
            | Self::TableUnusable(_)
            | Self::NoConsole
            | Self::PeriodsDropped { .. }
            | Self::FileTruncated { .. }
            | Self::Drops { .. }
            | Self::DropsUnknown { .. }
            | Self::StampsDropped { .. }
            | Self::ClockOffsetUnusable { .. }
            | Self::CopySkewUnchecked
            | Self::LimitsImplausible
            | Self::NoFrames { .. } => false,
        }
    }

    /// Whether a warning of this kind is a frame check: a wrong length or header field of a VL data
    /// frame (`frame_short`, `udp_ports`).
    #[must_use]
    pub fn is_frame_check(self) -> bool {
        matches!(
            self,
            Self::FrameShort
                | Self::FrameLong { .. }
                | Self::SourceMac { .. }
                | Self::IpChecksum { .. }
                | Self::IpLength { .. }
                | Self::IpDestination { .. }
                | Self::UdpPorts
        )
    }

    /// Whether `self` and `other` are of one kind, whatever their payloads: they have one
    /// [`key`](Self::key).
    #[must_use]
    pub fn same_kind(self, other: Self) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }

    /// The `snake_case` key of the kind (`late`, `table_unusable`), one per variant whatever its
    /// payload; `info --json` counts warnings by it (`docs/info-json.md`).
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::NetworkFromInterface => "network_from_interface",
            Self::NetworksMixed { .. } => "networks_mixed",
            Self::PortNetworkDiffers { .. } => "port_network_differs",
            Self::IncompleteMessage => "incomplete_message",
            Self::SpeedUnknown => "speed_unknown",
            Self::ConsoleUnusable => "console_unusable",
            Self::NoFit => "no_fit",
            Self::PhaseAmbiguous => "phase_ambiguous",
            Self::CopyMissing => "copy_missing",
            Self::CopySkew => "copy_skew",
            Self::CopySnDiffers => "copy_sn_differs",
            Self::SnRejected { .. } => "sn_rejected",
            Self::SnRestart => "sn_restart",
            Self::FrameShort => "frame_short",
            Self::FrameLong { .. } => "frame_long",
            Self::SourceMac { .. } => "source_mac",
            Self::IpChecksum { .. } => "ip_checksum",
            Self::IpLength { .. } => "ip_length",
            Self::IpDestination { .. } => "ip_destination",
            Self::UdpPorts => "udp_ports",
            Self::Missing => "missing",
            Self::Unmatched => "unmatched",
            Self::Late => "late",
            Self::Unparsed => "unparsed",
            Self::Other => "other",
            Self::HostFrame => "host_frame",
            Self::NoTable => "no_table",
            Self::TableUnusable(_) => "table_unusable",
            Self::NoConsole => "no_console",
            Self::PeriodsDropped { .. } => "periods_dropped",
            Self::FileTruncated { .. } => "file_truncated",
            Self::Drops { .. } => "drops",
            Self::DropsUnknown { .. } => "drops_unknown",
            Self::StampsDropped { .. } => "stamps_dropped",
            Self::ClockOffsetUnusable { .. } => "clock_offset_unusable",
            Self::CopySkewUnchecked => "copy_skew_unchecked",
            Self::LimitsImplausible => "limits_implausible",
            Self::NoFrames { .. } => "no_frames",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`WarningKind::ALL`], checked to hold every variant once. The match below stops compiling
    /// when a variant is added: a reminder to list it in `ALL` too; the test below checks the keys
    /// are distinct, so a variant listed twice fails.
    fn all() -> Vec<WarningKind> {
        use WarningKind as K;
        for k in K::ALL {
            match k {
                K::NetworkFromInterface
                | K::NetworksMixed { .. }
                | K::PortNetworkDiffers { .. }
                | K::IncompleteMessage
                | K::SpeedUnknown
                | K::ConsoleUnusable
                | K::NoFit
                | K::PhaseAmbiguous
                | K::CopyMissing
                | K::CopySkew
                | K::CopySnDiffers
                | K::SnRejected { .. }
                | K::SnRestart
                | K::FrameShort
                | K::FrameLong { .. }
                | K::SourceMac { .. }
                | K::IpChecksum { .. }
                | K::IpLength { .. }
                | K::IpDestination { .. }
                | K::UdpPorts
                | K::Missing
                | K::Unmatched
                | K::Late
                | K::Unparsed
                | K::Other
                | K::HostFrame
                | K::NoTable
                | K::TableUnusable(_)
                | K::NoConsole
                | K::PeriodsDropped { .. }
                | K::FileTruncated { .. }
                | K::Drops { .. }
                | K::DropsUnknown { .. }
                | K::StampsDropped { .. }
                | K::ClockOffsetUnusable { .. }
                | K::CopySkewUnchecked
                | K::LimitsImplausible
                | K::NoFrames { .. } => {}
            }
        }
        K::ALL.to_vec()
    }

    #[test]
    fn every_kind_has_a_distinct_snake_case_key() {
        let keys: Vec<&str> = all().into_iter().map(WarningKind::key).collect();
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), keys.len(), "{keys:?}");
        for k in keys {
            assert!(k.chars().all(|c| c.is_ascii_lowercase() || c == '_'), "{k}");
        }
    }

    #[test]
    fn the_key_ignores_the_payload() {
        assert_eq!(
            WarningKind::NoFrames { periods: Some(4) }.key(),
            WarningKind::NoFrames { periods: None }.key()
        );
        assert_eq!(WarningKind::Drops { n: 0 }.key(), "drops");
        assert_eq!(
            WarningKind::TableUnusable(FormatError::Version(3).into()).key(),
            "table_unusable"
        );
    }

    #[test]
    fn one_kind_is_one_key_whatever_the_payload() {
        for a in all() {
            for b in all() {
                assert_eq!(
                    a.same_kind(b),
                    a.key() == b.key(),
                    "{} {}",
                    a.key(),
                    b.key()
                );
            }
        }
        assert!(WarningKind::SnRejected { psn: 20 }.same_kind(WarningKind::SnRejected { psn: 31 }));
    }

    #[test]
    fn frame_and_slot_kinds_name_a_target_and_run_kinds_do_not() {
        let named: Vec<&str> = all()
            .into_iter()
            .filter(|k| k.names_target())
            .map(WarningKind::key)
            .collect();
        assert_eq!(
            named,
            [
                "network_from_interface",
                "networks_mixed",
                "incomplete_message",
                "copy_missing",
                "copy_skew",
                "copy_sn_differs",
                "sn_rejected",
                "sn_restart",
                "frame_short",
                "frame_long",
                "source_mac",
                "ip_checksum",
                "ip_length",
                "ip_destination",
                "udp_ports",
                "missing",
                "unmatched",
                "late",
                "unparsed",
                "other",
                "host_frame"
            ]
        );
    }

    #[test]
    fn the_frame_checks_are_the_seven_header_and_length_kinds() {
        let checks: Vec<&str> = all()
            .into_iter()
            .filter(|k| k.is_frame_check())
            .map(WarningKind::key)
            .collect();
        assert_eq!(
            checks,
            [
                "frame_short",
                "frame_long",
                "source_mac",
                "ip_checksum",
                "ip_length",
                "ip_destination",
                "udp_ports"
            ]
        );
    }
}
