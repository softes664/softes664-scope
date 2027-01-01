// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The summary of a run. Pure; `app.rs` lays it out.

use std::collections::BTreeSet;

use scope_core::frame::net_name;
use scope_core::model::{BoardTime, Channel, Net, Run};
use scope_core::text::fmt_diff;

/// One item of the summary: a small key over its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub key: String,
    pub value: String,
}

fn item(key: &str, value: String) -> Item {
    Item {
        key: key.to_owned(),
        value,
    }
}

/// The known networks of the run's channels, A first, each once.
fn nets(run: &Run) -> Vec<Net> {
    let mut n: Vec<Net> = run.channels.iter().filter_map(|c| c.net).collect();
    n.sort();
    n.dedup();
    n
}

/// `A 195.000 us · B 38.000 us` for the run's networks, `—` where the file has no value; `None` when
/// no network has one.
fn per_net(run: &Run, value: impl Fn(Net) -> Option<BoardTime>) -> Option<String> {
    let values: Vec<(Net, Option<BoardTime>)> =
        nets(run).into_iter().map(|n| (n, value(n))).collect();
    values.iter().any(|(_, v)| v.is_some()).then(|| {
        values
            .iter()
            .map(|(net, v)| {
                let text = v.map_or_else(|| "—".to_owned(), |t| t.text(fmt_diff));
                format!("{net:?} {text}")
            })
            .collect::<Vec<_>>()
            .join(" · ")
    })
}

/// One part of a value per channel of the run, joined; `None` without a channel.
fn per_channel(run: &Run, part: impl Fn(&Channel) -> String) -> Option<String> {
    let parts: Vec<String> = run.channels.iter().map(part).collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The summary of a run: End System, channels, link, frames, drops and losses of the link, how well the
/// clocks of A and B agree, and of an old file the board's Lb and `late_max` and the note. A field
/// without any value is left out; one that has a value on one network only is not.
#[must_use]
pub fn summary(run: &Run) -> Vec<Item> {
    let text = |t: &Option<String>| t.clone().filter(|t| !t.is_empty());
    [
        ("End System", text(&run.meta.board)),
        (
            "Channels",
            per_channel(run, |c| format!("{}: {}", net_name(c.net), c.iface)),
        ),
        ("Link", Some(link_text(run))),
        (run.meta.lb_name(), per_net(run, |n| run.meta.lb(n))),
        ("late_max (board)", per_net(run, |n| run.meta.late_max(n))),
        (
            "Frames",
            per_channel(run, |c| {
                let name = c.net.map_or(c.iface.as_str(), |net| net.name());
                format!("{name} {}", c.frames.len())
            }),
        ),
        ("Drops", run.stats.as_ref().map(|st| st.drops_text(" · "))),
        (
            "Link lost",
            run.stats.as_ref().and_then(|st| st.link_text(" · ")),
        ),
        ("Clocks of A and B", run.aligned.map(|a| a.to_string())),
        ("Note", text(&run.meta.note)),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some(item(key, value?)))
    .collect()
}

/// `100 Mb/s · 3 TX VLs`, `speed unknown · no table`: the link speed and the VLs the table sends.
fn link_text(run: &Run) -> String {
    let speed = run
        .speed_mbps()
        .map_or_else(|| "speed unknown".to_owned(), |s| format!("{s} Mb/s"));
    let Some(table) = &run.table else {
        return format!("{speed} · no table");
    };
    let sent: BTreeSet<u16> = table.tx_entries().map(|(_, e)| e.vl).collect();
    format!("{speed} · {} TX VLs", sent.len())
}

#[cfg(test)]
mod tests;
