// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Which frame recorded is which frame sent.
//!
//! The two sequences are laid over each other so that as many frames as possible match in order (the
//! longest common subsequence, found by the way of Hunt and Szymanski: nearly every frame sent is
//! one of a kind). So one frame out of its place is told from all that it passed.

use std::ops::Range;

use crate::recording::Got;
use crate::sent::{Print, Sent};

/// How many frames not found are looked at for the one a recorded frame may have been.
const LOOK: usize = 64;

/// What a recorded frame is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Is {
    /// The frame sent with this index, in order.
    Sent(usize),
    /// That frame, out of its order.
    OutOfOrder(usize),
    /// That frame, some of its bytes changed.
    Changed(usize),
    /// A frame that is there already.
    Twice,
    /// No frame that was sent.
    Foreign,
}

/// The two sequences laid over each other.
#[derive(Debug)]
pub struct Matching {
    /// What each recorded frame is.
    pub recorded: Vec<Is>,
    /// Whether each frame sent was found, in whatever state.
    pub found: Vec<bool>,
}

impl Matching {
    pub fn new(sent: &[Sent], recorded: &[Got]) -> Self {
        let places = Places::new(sent);
        let mut found = vec![false; sent.len()];
        let mut is = vec![Is::Foreign; recorded.len()];
        let pairs = in_order(&places, recorded);
        for &(r, s) in &pairs {
            is[r] = Is::Sent(s);
            found[s] = true;
        }
        // Those out of order first, so that none of them is taken for changed.
        for (r, got) in recorded.iter().enumerate() {
            if is[r] == Is::Foreign {
                let places = places.of(&got.print);
                if let Some(&s) = places.iter().find(|&&s| !found[s as usize]) {
                    is[r] = Is::OutOfOrder(s as usize);
                    found[s as usize] = true;
                } else if !places.is_empty() {
                    is[r] = Is::Twice;
                }
            }
        }
        let mut m = Self {
            recorded: is,
            found,
        };
        let (mut r0, mut s0) = (0, 0);
        for (r, s) in pairs.into_iter().chain([(recorded.len(), sent.len())]) {
            m.find_changed(sent, recorded, r0..r, s0..s);
            (r0, s0) = (r + 1, s + 1);
        }
        m
    }

    /// Takes a foreign frame among the recorded frames `rs` for a changed one when a frame like it is
    /// missing among the frames sent `gap`. Both lie between the same two frames in order.
    fn find_changed(
        &mut self,
        sent: &[Sent],
        recorded: &[Got],
        rs: Range<usize>,
        gap: Range<usize>,
    ) {
        let mut from = gap.start;
        for r in rs {
            if self.recorded[r] != Is::Foreign {
                continue;
            }
            while from < gap.end && self.found[from] {
                from += 1;
            }
            let like = (from..gap.end)
                .filter(|&s| !self.found[s])
                .take(LOOK)
                .find(|&s| sent[s].print.is_like(&recorded[r].print));
            if let Some(s) = like {
                self.recorded[r] = Is::Changed(s);
                self.found[s] = true;
            }
        }
    }
}

/// Where each frame was sent, by its print.
struct Places {
    prints: Vec<Print>,
    /// Index of the frame sent, in the order of `prints`.
    at: Vec<u32>,
}

impl Places {
    fn new(sent: &[Sent]) -> Self {
        let mut by: Vec<(Print, u32)> = (0u32..).zip(sent).map(|(i, s)| (s.print, i)).collect();
        by.sort_unstable();
        let (prints, at) = by.into_iter().unzip();
        Self { prints, at }
    }

    /// The indices of the frames with this print, rising.
    fn of(&self, print: &Print) -> &[u32] {
        let start = self.prints.partition_point(|p| p < print);
        let len = self.prints[start..].partition_point(|p| p == print);
        &self.at[start..start + len]
    }
}

/// The longest sequence of recorded frames that were sent in this order: index of the recorded frame
/// and of the one sent.
fn in_order(places: &Places, recorded: &[Got]) -> Vec<(usize, usize)> {
    /// A frame that ends a sequence, and the one before it there.
    struct Node {
        r: usize,
        s: u32,
        before: Option<usize>,
    }
    let mut nodes: Vec<Node> = Vec::with_capacity(recorded.len());
    // For each length the sequence of that length that ends at the earliest frame sent.
    let mut ends: Vec<usize> = Vec::with_capacity(recorded.len());
    for (r, got) in recorded.iter().enumerate() {
        // From the last place down, so that a recorded frame is used once in a sequence.
        for &s in places.of(&got.print).iter().rev() {
            let shorter = ends.partition_point(|&n| nodes[n].s < s);
            let node = nodes.len();
            nodes.push(Node {
                r,
                s,
                before: shorter.checked_sub(1).map(|i| ends[i]),
            });
            if shorter == ends.len() {
                ends.push(node);
            } else {
                ends[shorter] = node;
            }
        }
    }
    let mut pairs = Vec::with_capacity(ends.len());
    let mut at = ends.last().copied();
    while let Some(n) = at {
        pairs.push((nodes[n].r, nodes[n].s as usize));
        at = nodes[n].before;
    }
    pairs.reverse();
    pairs
}
