//! The two pictures in the side panel: ping times, and when a device was here.
use crate::look::colours;
use crate::store::{Device, History, Visit};
use crate::time;
use eframe::egui::{self, vec2, Align2, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind};
use std::collections::VecDeque;

/// A round number at or above the highest ping, for the top of the graph.
fn top_of(highest: f32) -> f32 {
    [2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0].into_iter().find(|t| *t >= highest).unwrap_or(1000.0)
}

pub struct Summary {
    pub best: f32,
    pub usual: f32,
    pub worst: f32,
    pub lost: usize,
}

/// `usual` is the median: one slow answer does not move it, as it would an average.
pub fn summary(pings: &VecDeque<Option<f32>>) -> Option<Summary> {
    let mut times: Vec<f32> = pings.iter().flatten().copied().collect();
    times.sort_by(f32::total_cmp);
    Some(Summary { best: *times.first()?, usual: times[times.len() / 2], worst: *times.last()?, lost: pings.len() - times.len() })
}

pub fn ping(ui: &mut egui::Ui, pings: &VecDeque<Option<f32>>, most: usize) {
    let c = colours(ui);
    let (outer, response) = ui.allocate_exact_size(vec2(ui.available_width(), 110.0), Sense::hover());
    let paint = ui.painter_at(outer);
    let font = FontId::proportional(12.0);
    let rect = Rect::from_min_max(outer.min + vec2(46.0, 6.0), outer.max - vec2(1.0, 18.0));
    let top = top_of(pings.iter().flatten().copied().fold(0.0, f32::max));
    for (share, label) in [(0.0, "0".to_string()), (0.5, format!("{}", top / 2.0)), (1.0, format!("{top} ms"))] {
        let y = rect.bottom() - share * rect.height();
        paint.hline(rect.x_range(), y, Stroke::new(1.0, c.edge));
        paint.text(Pos2::new(rect.left() - 5.0, y), Align2::RIGHT_CENTER, label, font.clone(), c.dim);
    }
    // the newest is at the right edge, so the line moves left as time passes
    let x = |i: usize| rect.right() - (pings.len() - 1 - i) as f32 * rect.width() / (most - 1) as f32;
    let mut line = Vec::new();
    let flush = |line: &mut Vec<Pos2>| match line.len() {
        0 => {}
        1 => _ = paint.circle_filled(line[0], 1.5, c.here),
        _ => _ = paint.add(Shape::line(std::mem::take(line), Stroke::new(1.5, c.here))),
    };
    for (i, ms) in pings.iter().enumerate() {
        match ms {
            Some(ms) => line.push(Pos2::new(x(i), rect.bottom() - (ms / top).min(1.0) * rect.height())),
            None => {
                flush(&mut line);
                line.clear();
                paint.vline(x(i), rect.y_range(), Stroke::new(1.5, c.bad));
            }
        }
    }
    flush(&mut line);
    paint.text(rect.left_bottom() + vec2(0.0, 4.0), Align2::LEFT_TOP, "5 min ago", font.clone(), c.dim);
    paint.text(rect.right_bottom() + vec2(0.0, 4.0), Align2::RIGHT_TOP, "now", font, c.dim);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Image, true, "Graph of ping times over the last five minutes"));
}

/// The part of a visit that falls inside from..to, as shares of that span.
fn part(visit: &Visit, from: i64, to: i64) -> Option<(f32, f32)> {
    let span = (to - from) as f32;
    (visit.to >= from && visit.from <= to).then(|| ((visit.from.max(from) - from) as f32 / span, (visit.to.min(to) - from) as f32 / span))
}

/// Times to label: every 6 hours for a day, midnights for a week. Local time.
fn ticks(from: i64, to: i64) -> Vec<(i64, String)> {
    let step = if to - from > 2 * 86_400 { 24 } else { 6 };
    // the first full hour after `from` whose clock shows a multiple of the step
    let hour = |at: i64| time::clock(at)[..2].parse::<i64>().unwrap_or(0);
    let minutes = time::clock(from)[3..].parse::<i64>().unwrap_or(0);
    (1..=(to - from) / 3600)
        .map(|n| from - minutes * 60 + n * 3600)
        .filter(|at| hour(*at) % step == 0 && *at <= to)
        .map(|at| (at, if step == 24 { time::date(at)[5..].to_string() } else { time::clock(at) }))
        .collect()
}

pub fn presence(ui: &mut egui::Ui, history: &History, device: &Device, hours: i64) {
    let c = colours(ui);
    let to = history.last_scan();
    let from = to - hours * 3600;
    let (outer, response) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
    let paint = ui.painter_at(outer);
    let rect = Rect::from_min_max(outer.min + vec2(1.0, 1.0), outer.max - vec2(1.0, 18.0));
    let bar = |(a, b): (f32, f32), top: f32, colour| {
        // a single sighting is a moment, but it must still be visible, also at the very end
        let left = rect.left() + a.min(1.0 - 3.0 / rect.width()) * rect.width();
        let right = (rect.left() + b * rect.width()).max(left + 3.0);
        paint.rect_filled(Rect::from_min_max(Pos2::new(left, rect.top() + top), Pos2::new(right, rect.bottom())), 0.0, colour);
    };
    for part in history.watched.iter().filter_map(|w| part(w, from, to)) {
        bar(part, 0.0, c.bar);
    }
    for part in device.visits.iter().filter_map(|v| part(v, from, to)) {
        bar(part, 6.0, c.here);
    }
    paint.rect_stroke(rect, 0.0, Stroke::new(1.0, c.edge), StrokeKind::Inside);
    for (at, label) in ticks(from, to) {
        let x = rect.left() + (at - from) as f32 / (to - from) as f32 * rect.width();
        paint.vline(x, rect.bottom()..=rect.bottom() + 4.0, Stroke::new(1.0, c.edge));
        if x < rect.left() + 18.0 || x > rect.right() - 18.0 {
            continue; // the label would be cut off
        }
        paint.text(Pos2::new(x, rect.bottom() + 4.0), Align2::CENTER_TOP, label, FontId::proportional(12.0), c.dim);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Image, true, format!("Bar showing when this device was here in the last {hours} hours")));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_summary() {
        let s = summary(&[Some(3.0), None, Some(90.0), Some(4.0)].into()).unwrap();
        assert_eq!((s.best, s.usual, s.worst, s.lost), (3.0, 4.0, 90.0, 1));
        assert!(summary(&[None, None].into()).is_none());
        assert_eq!((top_of(0.0), top_of(5.0), top_of(5.1)), (2.0, 5.0, 10.0));
    }

    #[test]
    fn visits_are_cut_to_the_bar() {
        assert_eq!(part(&Visit { from: 0, to: 150 }, 100, 200), Some((0.0, 0.5)));
        assert_eq!(part(&Visit { from: 0, to: 50 }, 100, 200), None);
    }

    #[test]
    fn tick_times() {
        // 2026-12-31 13:20 UTC, and a day back from there
        let to = 1_798_723_200;
        let labels = |hours: i64| ticks(to - hours * 3600, to).into_iter().map(|t| t.1).collect::<Vec<_>>();
        assert_eq!(labels(24), ["18:00", "00:00", "06:00", "12:00"]);
        assert_eq!(labels(168).len(), 7);
        assert_eq!(labels(168)[6], "12-31");
    }
}
