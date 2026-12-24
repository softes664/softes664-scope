// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Touchpad test bed: a logic-analyzer timeline in egui, to judge its smoothness on a `MacBook`
//! touchpad.
//!
//! `cargo run --release --example touch_spike`
//!
//! 3 rows of about 3,500 synthetic boxes over 5 s. Pinch zooms at the pointer, ⌘+wheel zooms at
//! the pointer, a sideways swipe pans, a vertical swipe moves the rows. The top bar shows the
//! frame time.

use std::time::Instant;

use eframe::egui;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use scope_core::view::ViewWindow;

const RUN_NS: i64 = 5_000_000_000;
const ROWS: usize = 3;
const BOXES_PER_ROW: i64 = 3_500;
const ROW_HEIGHT: f32 = 220.0;
const BOX_HEIGHT: f32 = 40.0;
const LABEL_WIDTH: f32 = 90.0;

/// One synthetic frame: start and length on the wire, ns.
#[derive(Clone, Copy)]
struct Item {
    t_ns: i64,
    len_ns: i64,
    sn: u8,
}

struct Spike {
    rows: Vec<Vec<Item>>,
    view: ViewWindow,
    scroll_y: f32,
    /// Smoothed CPU time of one `ui` call, ms.
    cpu_ms: f32,
    /// Smoothed time between frames, ms.
    dt_ms: f32,
    last_zoom: f32,
    last_scroll: Vec2,
    drawn: usize,
    continuous: bool,
}

impl Spike {
    fn new() -> Self {
        Self {
            rows: (0..ROWS).map(make_row).collect(),
            view: ViewWindow {
                v0_ns: 0,
                span_ns: RUN_NS,
            },
            scroll_y: 0.0,
            cpu_ms: 0.0,
            dt_ms: 0.0,
            last_zoom: 1.0,
            last_scroll: Vec2::ZERO,
            drawn: 0,
            continuous: false,
        }
    }

    /// Draws the top bar: timings, the view window, the last gesture and the controls.
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "ui {:.2} ms | frame {:.1} ms ({:.0} fps) | drawn {} boxes",
                    self.cpu_ms,
                    self.dt_ms,
                    if self.dt_ms > 0.0 {
                        1000.0 / self.dt_ms
                    } else {
                        0.0
                    },
                    self.drawn
                ));
                ui.separator();
                ui.label(format!(
                    "view {} @ {:.6} s",
                    fmt_span(self.view.span_ns),
                    self.view.v0_ns as f64 / 1e9
                ));
                ui.separator();
                ui.label(format!(
                    "zoom {:.3} scroll ({:.1}, {:.1})",
                    self.last_zoom, self.last_scroll.x, self.last_scroll.y
                ));
                ui.separator();
                ui.checkbox(&mut self.continuous, "continuous repaint");
                if ui.button("Reset").clicked() {
                    self.view = ViewWindow {
                        v0_ns: 0,
                        span_ns: RUN_NS,
                    };
                    self.scroll_y = 0.0;
                }
            });
        });
    }
}

/// Boxes spread over 5 s at an average gap of 5 s / 3,500 with a deterministic jitter; wire
/// lengths 6.7 us to 123 us (60 B to 1514 B at 100 Mb/s).
fn make_row(row: usize) -> Vec<Item> {
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15 ^ (row as u64 + 1);
    let mut next = move || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        seed >> 33
    };
    let gap = RUN_NS / BOXES_PER_ROW;
    (0..BOXES_PER_ROW)
        .map(|i| {
            let jitter = (next() % 200_000).cast_signed();
            let len_ns = 6_720 + (next() % 116_320).cast_signed();
            Item {
                t_ns: i * gap + jitter,
                len_ns,
                sn: (i % 255 + 1) as u8,
            }
        })
        .collect()
}

fn fmt_span(ns: i64) -> String {
    if ns >= 1_000_000 {
        format!("{:.3} ms", ns as f64 / 1e6)
    } else {
        format!("{:.3} us", ns as f64 / 1e3)
    }
}

impl eframe::App for Spike {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let started = Instant::now();
        let dt = ui.input(|i| i.unstable_dt);
        self.dt_ms = self.dt_ms * 0.9 + dt * 1000.0 * 0.1;

        self.top_bar(ui);

        egui::CentralPanel::default().show(ui, |ui| {
            let size = ui.available_size();
            let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
            let tl = Rect::from_min_max(Pos2::new(rect.left() + LABEL_WIDTH, rect.top()), rect.max);
            let width = tl.width();
            let run = (0, RUN_NS);

            // Gestures: only while the pointer is over the timeline.
            if response.hovered() {
                let (zoom, scroll, pointer) = ui.input(|i| {
                    (
                        i.zoom_delta(),
                        i.smooth_scroll_delta(),
                        i.pointer.hover_pos(),
                    )
                });
                self.last_zoom = zoom;
                self.last_scroll = scroll;
                let px = pointer.map_or(width / 2.0, |p| p.x - tl.left());
                #[expect(
                    clippy::float_cmp,
                    reason = "egui reports exactly 1.0 when there is no zoom"
                )]
                if zoom != 1.0 {
                    self.view = self.view.zoom_at(px, width, zoom, run);
                }
                if scroll.x != 0.0 {
                    self.view = self.view.pan(scroll.x, width, run);
                }
                let content = ROWS as f32 * ROW_HEIGHT;
                let max_scroll = (content - rect.height()).max(0.0);
                self.scroll_y = (self.scroll_y - scroll.y).clamp(0.0, max_scroll);
            }

            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_gray(250));
            let mut drawn = 0;
            for (r, items) in self.rows.iter().enumerate() {
                let top = rect.top() + r as f32 * ROW_HEIGHT - self.scroll_y;
                let row_rect = Rect::from_min_size(
                    Pos2::new(rect.left(), top),
                    Vec2::new(rect.width(), ROW_HEIGHT),
                );
                if !row_rect.intersects(rect) {
                    continue;
                }
                painter.line_segment(
                    [row_rect.left_bottom(), row_rect.right_bottom()],
                    Stroke::new(1.0, Color32::from_gray(200)),
                );
                painter.text(
                    Pos2::new(rect.left() + 8.0, top + ROW_HEIGHT / 2.0),
                    Align2::LEFT_CENTER,
                    format!("row {}", r + 1),
                    FontId::proportional(14.0),
                    Color32::DARK_GRAY,
                );
                drawn += draw_row(&painter, items, self.view, tl, top + ROW_HEIGHT / 2.0);
            }
            self.drawn = drawn;
        });

        if self.continuous {
            ui.ctx().request_repaint();
        }
        let cpu = started.elapsed().as_secs_f32() * 1000.0;
        self.cpu_ms = self.cpu_ms * 0.9 + cpu * 0.1;
    }
}

/// Draws the boxes of one row that fall into the view; at most one box per pixel column.
fn draw_row(
    painter: &egui::Painter,
    items: &[Item],
    view: ViewWindow,
    tl: Rect,
    mid_y: f32,
) -> usize {
    const MAX_LEN_NS: i64 = 123_040;
    let width = tl.width();
    let end = view.v0_ns + view.span_ns;
    let first = items.partition_point(|it| it.t_ns + MAX_LEN_NS < view.v0_ns);
    let mut last_px = f32::NEG_INFINITY;
    let mut drawn = 0;
    for it in &items[first..] {
        if it.t_ns >= end {
            break;
        }
        let x0 = view.x_of(it.t_ns, width);
        let x1 = view.x_of(it.t_ns + it.len_ns, width).max(x0 + 1.0);
        if x1 < last_px + 1.0 {
            continue;
        }
        last_px = x1;
        let r = Rect::from_min_max(
            Pos2::new(tl.left() + x0.max(-1.0), mid_y - BOX_HEIGHT / 2.0),
            Pos2::new(tl.left() + x1.min(width + 1.0), mid_y + BOX_HEIGHT / 2.0),
        );
        painter.rect_filled(r, CornerRadius::ZERO, Color32::from_rgb(40, 90, 160));
        if r.width() > 30.0 {
            painter.text(
                r.center(),
                Align2::CENTER_CENTER,
                it.sn.to_string(),
                FontId::monospace(12.0),
                Color32::WHITE,
            );
        }
        drawn += 1;
    }
    drawn
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1400.0, 600.0])
            .with_title("touch spike"),
        ..Default::default()
    };
    eframe::run_native(
        "touch_spike",
        options,
        Box::new(|_cc| Ok(Box::new(Spike::new()))),
    )
}
