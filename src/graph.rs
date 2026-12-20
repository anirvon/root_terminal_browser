use crate::browser::Scales;
use crate::plot::Axis;
use crate::reader::Graph;
use crate::ticks::Ruler;

type Point = (f64, f64);

struct Bounds {
    low: f64,
    high: f64,
    crosses_zero: bool,
    log: bool,
}

impl Bounds {
    fn new(log: bool) -> Self {
        Self { low: f64::INFINITY, high: f64::NEG_INFINITY, crosses_zero: false, log }
    }

    fn include(&mut self, value: f64) {
        if self.log && value <= 0.0 {
            self.crosses_zero = true;
        } else {
            self.low = self.low.min(value.max(-f64::MAX));
            self.high = self.high.max(value.min(f64::MAX));
        }
    }

    fn axis(self) -> Axis {
        let (low, high) = if self.log {
            let factor = if self.low == self.high { 2.0 } else { ((self.high.ln() - self.low.ln()) * 0.05).exp() };
            let low = self.low / if self.crosses_zero { factor.max(10.0) } else { factor };
            (low.max(f64::from_bits(1)), (self.high * factor).min(f64::MAX))
        } else {
            // Scale before subtraction so opposite extremes still have a finite margin.
            let pad = if self.low == self.high { (self.low.abs() * 0.05).max(0.5) } else { self.high * 0.05 - self.low * 0.05 };
            ((self.low - pad).max(-f64::MAX), (self.high + pad).min(f64::MAX))
        };
        Axis { low, high, log: self.log }
    }
}

impl Graph {
    fn points(&self, log_x: bool, log_y: bool) -> impl Iterator<Item = (usize, Point)> + '_ {
        self.x.iter().copied().zip(self.y.iter().copied()).enumerate().filter(move |&(_, (x, y))| (!log_x || x > 0.0) && (!log_y || y > 0.0))
    }

    fn error_limits(&self, i: usize, (x, y): Point) -> (Point, Point) {
        ((x - self.ex_low[i], x + self.ex_high[i]), (y - self.ey_low[i], y + self.ey_high[i]))
    }

    pub fn axes(&self, scales: Scales) -> Result<(Axis, Axis), &'static str> {
        if self.profile.is_some() && self.x.is_empty() { return Err("No defined bin means."); }
        let (mut x, mut y) = (Bounds::new(scales.x), Bounds::new(scales.y));
        for (i, point) in self.points(scales.x, scales.y) {
            x.include(point.0);
            y.include(point.1);
            if !self.ex_low.is_empty() {
                let ((left, right), (bottom, top)) = self.error_limits(i, point);
                x.include(left);
                x.include(right);
                y.include(bottom);
                y.include(top);
            }
        }
        if x.low > x.high {
            return Err(match (scales.x, scales.y) {
                (true, true) => "Log X and Y need a point with both coordinates positive.",
                (true, false) => "Log X needs a positive X coordinate.",
                (false, true) => "Log Y needs a positive Y coordinate.",
                _ => "This graph has no points.",
            });
        }
        let x_axis = match &self.profile {
            Some(p) => {
                let mut axis = Axis::edges(&p.edges, scales.x).ok_or("Log X needs a positive range.")?;
                // A bin that crosses zero can have a small positive center below the default log limit.
                if scales.x { axis.low = axis.low.min(x.low); }
                axis
            }
            None => x.axis(),
        };
        Ok((x_axis, y.axis()))
    }
}

pub struct GraphChart {
    pub lines: Vec<String>,
    pub gutter: usize,
    pub filled: Vec<bool>,
    pub visible: usize,
}

pub fn graph_cells(graph: &Graph, columns: usize, height: usize, x: Axis, y: Axis) -> (Vec<u8>, usize) {
    let mut cells = vec![b' '; columns * height];
    // The first X tick and the lowest Y tick are on the axis spines. Keep markers inside the data area.
    let col = |value| ((x.position(value) * columns as f64).round() as usize).saturating_sub(1).min(columns - 1);
    // Round from the bottom before reversing the rows, as the Y ruler does at half-cell ties.
    let row = |value| height.saturating_sub((y.position(value) * height as f64).round() as usize).min(height - 1);
    let mut visible = 0;
    for (i, point) in graph.points(x.log, y.log) {
        visible += 1;
        let (cx, cy) = (col(point.0), row(point.1));
        if !graph.ex_low.is_empty() {
            let ((left, right), (bottom, top)) = graph.error_limits(i, point);
            for cell in &mut cells[cy * columns + col(left)..=cy * columns + col(right)] {
                *cell = match *cell { b' ' => b'-', b'|' => b'+', other => other };
            }
            for r in row(top)..=row(bottom) {
                let cell = &mut cells[r * columns + cx];
                *cell = match *cell { b' ' => b'|', b'-' => b'+', other => other };
            }
        }
        cells[cy * columns + cx] = b'*';
    }
    (cells, visible)
}

pub fn graph_chart(graph: &Graph, width: usize, height: usize, x: Axis, y: Axis) -> GraphChart {
    let yr = Ruler::y_axis(y, graph.styles[1], height);
    let gutter = yr.label_width() + 2;
    let columns = width.saturating_sub(gutter).max(1);
    let (cells, visible) = graph_cells(graph, columns, height, x, y);
    let filled = cells.iter().map(|&cell| cell != b' ').collect();
    let mut lines = Vec::with_capacity(height + 2);
    for (row, data) in cells.chunks_exact(columns).enumerate() {
        let mut line = yr.y_prefix(row, gutter);
        line.push_str(std::str::from_utf8(data).unwrap());
        lines.push(line);
    }
    lines.extend(yr.baseline(x, graph.styles[0], columns, gutter));
    GraphChart { lines, gutter, filled, visible }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_keeps_empty_outer_bins_and_draws_a_zero_mean() {
        let graph = Graph {
            profile: Some(crate::reader::ProfileInfo { edges: vec![0., 1., 2., 3., 4., 5.], entries: 4. }),
            x: vec![1.5, 3.5], y: vec![0., 2.], ex_low: vec![0.; 2], ex_high: vec![0.; 2],
            ey_low: vec![1., 0.5], ey_high: vec![1., 0.5], ..Default::default()
        };
        let (x, y) = graph.axes(Scales::default()).unwrap();
        assert_eq!((x.low, x.high), (0., 5.));
        assert!(y.low < -1. && y.high > 2.5);
        let chart = graph_chart(&graph, 60, 20, x, y);
        assert_eq!(chart.visible, 2);
        let data: String = chart.lines[..20].iter().map(|line| &line[chart.gutter..]).collect();
        assert_eq!(data.matches('*').count(), 2);
        assert!(data.contains('|') && !data.contains('-'));
        let (x, y) = graph.axes(Scales { x: false, y: true, z: false }).unwrap();
        assert_eq!(graph_chart(&graph, 60, 20, x, y).visible, 1);
    }

    #[test]
    fn markers_and_error_endpoints_align_with_y_ticks_at_half_rows() {
        let x = Axis { low: 0., high: 10., log: false };
        for (axis, mid) in [(x, 5.), (Axis { low: 1., high: 100., log: true }, 10.)] {
            let mut graph = Graph {
                x: vec![2., 5., 8.], y: vec![axis.low, mid, axis.high],
                ex_low: vec![0.; 3], ex_high: vec![0.; 3], ey_low: vec![0., 0., axis.high - mid], ey_high: vec![mid - axis.low, 0., 0.],
                ..Default::default()
            };
            graph.styles[1].divisions = -2;
            for height in [7, 8, 9, 17] {
                let chart = graph_chart(&graph, 30, height, x, axis);
                let row = height / 2;
                assert_eq!(chart.lines[row].as_bytes()[chart.gutter - 1], b'+');
                let marks = |r: usize| chart.lines[r][chart.gutter..].replace(' ', "");
                assert_eq!(marks(row), "|*|");
                assert_eq!(marks(row - 1), "|");
                assert_eq!(marks(row + 1), "|");
            }
        }
    }

    #[test]
    fn unsorted_points_and_overlapping_error_bars_keep_the_markers() {
        let g = Graph {
            x: vec![5., 2., 5.], y: vec![8., 5., 5.], ex_low: vec![0., 0., 4.], ex_high: vec![0., 0., 2.],
            ey_low: vec![0., 0., 1.], ey_high: vec![0., 0., 4.], ..Default::default()
        };
        let (x, y) = g.axes(Scales::default()).unwrap();
        assert!(x.low < 1. && x.high > 7. && y.low < 4. && y.high > 9.);
        let axis = Axis { low: 0., high: 10., log: false };
        let view = graph_chart(&g, 14, 10, axis, axis);
        assert_eq!(&view.lines[5][view.gutter..], "-*--*--   ");
        let column: String = view.lines[..10].iter().map(|line| line.as_bytes()[view.gutter + 4] as char).collect();
        assert_eq!(column, " |*||*|   ");
    }

    #[test]
    fn log_range_uses_visible_pairs_and_clips_bars_that_cross_zero() {
        let mut g = Graph {
            x: vec![-2., 500., 2.], y: vec![100., -1., 3.], ex_low: vec![0., 0., 3.], ex_high: vec![0., 0., 2.],
            ey_low: vec![0., 0., 4.], ey_high: vec![0., 0., 0.], ..Default::default()
        };
        let scales = Scales { x: true, y: true, z: false };
        let (x, y) = g.axes(scales).unwrap();
        assert!(x.low > 0. && x.low < 2. && x.high > 4. && x.high < 500.);
        assert!(y.low > 0. && y.low < 3. && y.high > 3. && y.high < 100.);
        let chart = graph_chart(&g, 40, 16, x, y);
        assert_eq!(chart.visible, 1);
        assert!(chart.lines[..16].iter().any(|line| line[chart.gutter..].starts_with('-')));
        assert!(chart.lines[15][chart.gutter..].contains('|'));
        g.y[2] = 0.;
        assert!(g.axes(scales).is_err());
    }

    #[test]
    fn singleton_and_constant_axes_have_a_finite_range() {
        for v in [0., -32., f64::MAX, f64::from_bits(1)] {
            let g = Graph { x: vec![v], y: vec![v], ..Default::default() };
            for log in [false, true] {
                let axes = g.axes(Scales { x: log, y: log, z: false });
                if log && v <= 0. { assert!(axes.is_err()); continue; }
                let (x, y) = axes.unwrap();
                assert!(x.low.is_finite() && x.high.is_finite() && x.low < x.high && x.low <= v && x.high >= v);
                let chart = graph_chart(&g, 30, 2, x, y);
                assert_eq!(chart.filled.iter().filter(|&&cell| cell).count(), 1);
            }
        }
    }
}
