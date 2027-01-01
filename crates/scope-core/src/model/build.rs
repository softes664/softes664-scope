// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`Run::build`]: parses the channels, puts them on one axis and collects the facts of the frames.

use super::work::Work;
use super::{Aligned, Channel, Fact, FactKind, Meta, Net, RawChannel, Run, Table, speed_of};

/// Puts the stamps of all channels on interface 0's clock when the offset of every port clock is
/// known and can be right; else no stamp changes and there is no answer.
fn one_time_base(raw: &mut [RawChannel]) -> Option<Aligned> {
    let clocks: Vec<_> = raw.iter().map(|r| r.clock).collect::<Option<_>>()?;
    let moved = raw.iter().zip(&clocks).map(|(r, c)| r.on_common_clock(*c));
    let moved: Vec<_> = moved.collect::<Option<_>>()?;
    let errors: Option<Vec<i64>> = clocks.iter().map(|c| c.error_ns).collect();
    for ((r, clock), stamps) in raw.iter_mut().zip(clocks).zip(moved) {
        r.move_to_common_clock(stamps, clock);
    }
    Some(Aligned {
        error_ns: errors.and_then(|e| e.into_iter().max()),
    })
}

/// Whether frames that the host did not send were received on both networks.
fn received_on_both(channels: &[Channel]) -> bool {
    [Net::A, Net::B].iter().all(|&net| {
        let mut of_net = channels.iter().filter(|c| c.net == Some(net));
        of_net.any(|c| c.frames.iter().any(|f| !f.from_host))
    })
}

/// How often the link of `channel` was lost, when it was.
fn link_lost(channel: &Channel) -> Option<Fact> {
    // saturating: the counts are those of the file, right or not
    let losses = channel.link_losses.iter();
    let n = losses.fold(0_u64, |sum, l| sum.saturating_add(l.n));
    (n > 0).then(|| Fact::of_net(FactKind::LinkLost { n }, channel.net))
}

impl Run {
    /// Parses the frames and judges nothing. A channel is on the network its file names, whatever its
    /// frames name, else on that of [`RawChannel::find_net`].
    #[must_use]
    pub fn build(meta: Meta, table: Option<Table>, mut raw: Vec<RawChannel>) -> Self {
        let speed = speed_of(table.as_ref(), &meta);
        let left_out = raw.iter_mut().map(RawChannel::drop_implausible_stamps);
        let left_out: u64 = left_out.sum();
        let aligned = one_time_base(&mut raw);
        let mut facts = Vec::new();
        if raw.iter().all(|r| r.stamps.is_empty()) {
            facts.push(Fact::of_run(FactKind::NoFrames));
        }
        if left_out > 0 {
            facts.push(Fact::of_run(FactKind::StampsDropped { n: left_out }));
        }
        let parse = |mut r: RawChannel| {
            r.find_net();
            Work::parse(r, speed, table.as_ref())
        };
        let mut work: Vec<Work> = raw.into_iter().map(parse).collect();
        work.sort_by_key(|w| (w.net.is_none(), w.net)); // stable: A first, an unknown one last
        let firsts = work.iter().filter_map(|w| w.frames.first());
        let origin = firsts.map(|f| f.t_ns).min().unwrap_or(0);
        let channels = work.into_iter().map(|w| w.into_channel(origin));
        let channels: Vec<Channel> = channels.collect();
        facts.extend(channels.iter().filter_map(link_lost));
        let on_both = received_on_both(&channels);
        if on_both && aligned.is_none() {
            facts.push(Fact::of_run(FactKind::ClocksApart));
        }
        Self {
            meta,
            table,
            channels,
            facts,
            aligned: aligned.filter(|_| on_both),
            stats: None,
            table_file: None,
            table_sha256: None,
        }
    }
}
