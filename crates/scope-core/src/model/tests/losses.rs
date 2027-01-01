// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The link losses a recording marks, from the stamps of the file to the axis of the run.
use super::*;

/// A channel with a frame per stamp of `stamps`.
fn channel(src: u8, stamps: &[i64]) -> RawChannel {
    let mut raw = RawChannel::new("cap0", None);
    for (&stamp, sn) in stamps.iter().zip(1..) {
        raw.push(stamp, &frame(17, src, sn));
    }
    raw
}

fn loss(from_ns: Option<i64>, to_ns: Option<i64>, n: u64) -> LinkLoss {
    LinkLoss { from_ns, to_ns, n }
}

/// The losses of the run's channels.
fn losses(raw: Vec<RawChannel>) -> Vec<Vec<LinkLoss>> {
    let run = Run::build(meta(), None, raw);
    run.channels.into_iter().map(|c| c.link_losses).collect()
}

#[test]
fn losses_lie_between_the_frames_beside_them() {
    let mut raw = channel(SRC_NET_A, &[10 * MS, 11 * MS, 12 * MS]);
    raw.losses = vec![(Some(10 * MS), 1), (Some(12 * MS), 2), (None, 3)];
    let want = vec![
        loss(None, Some(0), 1),
        loss(Some(MS), Some(2 * MS), 2),
        loss(Some(2 * MS), None, 3),
    ];
    assert_eq!(losses(vec![raw]), [want]);
}

#[test]
fn a_loss_on_a_channel_without_frames_has_no_times() {
    let mut raw = channel(SRC_NET_A, &[]);
    raw.losses = vec![(None, 1)];
    assert_eq!(losses(vec![raw]), [[loss(None, None, 1)]]);
}

#[test]
fn losses_move_with_the_stamps_to_the_common_clock() {
    let ahead = 5 * MS;
    let mut raw = [
        channel(SRC_NET_A, &[10 * MS, 12 * MS]),
        channel(SRC_NET_B, &[10 * MS + ahead, 12 * MS + ahead]),
    ];
    for (r, offset_ns) in raw.iter_mut().zip([0, ahead]) {
        r.losses = vec![(Some(12 * MS + offset_ns), 1)];
        r.clock = Some(ClockOffset {
            offset_ns,
            error_ns: Some(0),
        });
    }
    let want = vec![loss(Some(0), Some(2 * MS), 1)];
    assert_eq!(losses(raw.to_vec()), [want.clone(), want]);
}

#[test]
fn the_mark_of_a_loss_goes_with_a_frame_left_out() {
    let stamps = [MS, i64::MAX, 4 * MS, 5 * MS, i64::MIN];
    let mut raw = channel(SRC_NET_A, &stamps);
    raw.losses = vec![
        (Some(i64::MAX), 1),
        (Some(4 * MS), 2),
        (Some(i64::MIN), 4),
        (None, 8),
    ];
    let want = vec![loss(Some(0), Some(3 * MS), 2), loss(Some(4 * MS), None, 8)];
    assert_eq!(losses(vec![raw]), [want]);
}
