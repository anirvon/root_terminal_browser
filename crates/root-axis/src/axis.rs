use std::ops::Range;

pub fn tick(value: f64) -> String {
    if value == 0.0 {
        "0".into()
    } else if !(0.001..100_000.0).contains(&value.abs()) {
        format!("{value:.3e}")
    } else {
        format!("{value:.3}").trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn fraction(value: f64, left: f64, right: f64) -> f64 {
    if (right - left).is_finite() {
        (value - left) / (right - left)
    } else {
        (value * 0.5 - left * 0.5) / (right * 0.5 - left * 0.5)
    }
}

#[derive(Clone, Copy, serde::Serialize)]
pub struct Axis {
    pub low: f64,
    pub high: f64,
    pub log: bool,
}

fn log_distance(low: f64, high: f64) -> f64 {
    if high * 0.5 <= low {
        ((high - low) / low).ln_1p()
    } else {
        high.ln() - low.ln()
    }
}

impl Axis {
    pub fn edges(edges: &[f64], log: bool) -> Option<Self> {
        let mut low = edges[0];
        let high = *edges.last()?;
        if log && low <= 0.0 {
            let first = edges.iter().copied().find(|&edge| edge > 0.0)?;
            low = (first * 0.1).max(f64::from_bits(1));
        }
        (high > low).then_some(Self { low, high, log })
    }

    pub fn position(self, value: f64) -> f64 {
        if self.low == self.high { return 0.5; }
        if value <= self.low { return 0.0; }
        if value >= self.high { return 1.0; }
        if self.log { log_distance(self.low, value) / log_distance(self.low, self.high) } else { fraction(value, self.low, self.high) }
    }

    pub fn at(self, t: f64) -> f64 {
        if t <= 0.0 || self.low == self.high { return self.low; }
        if t >= 1.0 { return self.high; }
        if self.log {
            if self.high * 0.5 <= self.low {
                self.low + self.low * (t * log_distance(self.low, self.high)).exp_m1()
            } else {
                ((1.0 - t) * self.low.ln() + t * self.high.ln()).exp()
            }
        } else {
            (1.0 - t) * self.low + t * self.high
        }
    }

    // A decimal bin edge can land a few ulps above a cell center, for example at 6.500000000000003.
    // Count centers strictly below the edge. Treat ties within a billionth of a cell as exact.
    pub fn boundary(self, value: f64, cells: usize) -> usize {
        (self.position(value) * cells as f64 - 0.5 - 1e-9).ceil() as usize
    }

    pub fn span(self, low: f64, high: f64, cells: usize) -> Range<usize> {
        if cells == 0 || high <= self.low || low >= self.high { return 0..0; }
        // Assign cell centers to [low, high). Both bins use the same boundary at a shared edge.
        let start = self.boundary(low, cells);
        let end = self.boundary(high, cells);
        if start < end { return start..end; }
        // A narrow bin can fall between centers. Keep its peak in the nearest cell.
        let center = ((self.position(low) + self.position(high)) * 0.5 * cells as f64) as usize;
        let center = center.min(cells - 1);
        center..center + 1
    }

    pub fn offset(self) -> f64 {
        let span = self.high - self.low;
        if span > 0.0 && (span < self.low.abs() * 0.001 || tick(self.low) == tick(self.high)) { self.low } else { 0.0 }
    }

    pub fn short_log_range(self) -> bool {
        self.log && (self.high / self.low <= 10.0 || self.low.log10().ceil() >= self.high.log10().floor())
    }
}
