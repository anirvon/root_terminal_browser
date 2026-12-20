// SPDX-License-Identifier: LGPL-2.1-or-later
// Copyright (C) 1995-2000, Rene Brun and Fons Rademakers. All rights reserved.
// Rust adaptation and changes, 2026-12-07, Anirvan Shukla.
// Numeric axis rules from ROOT's THLimitsFinder and TGaxis. See ../LICENSE.

mod axis;
pub use axis::{tick, Axis};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Deserialize, Serialize)]
pub struct AxisStyle {
    pub divisions: i32,
    pub more_log: bool,
    pub plain_log: bool,
}

impl Default for AxisStyle {
    fn default() -> Self { Self { divisions: 510, more_log: false, plain_log: false } }
}

impl AxisStyle {
    // TPaletteAxis passes the primary division count to TGaxis.
    pub fn palette(self) -> Self {
        Self { divisions: self.divisions / 1_000_000 * 1_000_000 + self.divisions % 100, ..self }
    }

    pub fn exponent(self, axis: Axis) -> i32 {
        if axis.log || axis.low == axis.high || self.plain_log || axis.offset() != 0.0 { return 0; }
        let max = axis.low.abs().max(axis.high.abs());
        if max == 0.0 { return 0; }
        let digits = self.divisions.unsigned_abs() / 1_000_000;
        let digits = if digits == 0 { 5 } else { digits.min(14) as i32 };
        let log = max.log10() + 1e-9;
        let n = (self.divisions.unsigned_abs() % 100).max(1) as f64;
        let step = axis.high / n - axis.low / n;
        let exponent = if step < 10f64.powi(-digits) && log < 0.0 {
            -3 * ((-(log as i32) + 2) / 3)
        } else if (log as i32) + 1 > digits {
            3 * ((log - f64::from(digits - 1) - 1e-8) / 3.0).ceil() as i32
        } else if max < 1.0 && ((log - 4.0) as i32) + 1 < -digits {
            -3 * ((-f64::from(digits - 2) - log) / 3.0).ceil() as i32
        } else { 0 };
        exponent.clamp(-306, 306)
    }

    pub fn tick_note(self, axis: Axis, letter: char) -> Option<String> {
        if axis.offset() != 0.0 { return Some(format!("{letter} offset {:e}", axis.low)); }
        let exponent = self.exponent(axis);
        (exponent != 0).then(|| format!("{letter} ticks x10^{exponent}"))
    }
}

#[derive(Serialize)]
pub struct Tick {
    pub value: f64,
    pub level: u8,
    pub label: Option<String>,
}

// Numeric (non-time) divisions from THLimitsFinder::Optimize. TGaxis optimizes
// each division level separately, then extends minor ticks to the frame edges.
fn optimized_step(low: f64, high: f64, count: usize) -> (f64, f64, usize) {
    let mut target = count.max(2);
    loop {
        let raw = if (high - low).is_finite() { (high - low) / target as f64 } else { high / target as f64 - low / target as f64 };
        let power = 10f64.powf(raw.log10().floor());
        if power == 0.0 || !power.is_finite() { return (low, raw, count); }
        let mantissa = raw / power - 1e-10;
        let factor = if mantissa <= 1.0 { 1.0 } else if mantissa <= 2.0 { 2.0 } else if mantissa <= 5.0 { 5.0 } else { 10.0 };
        let step = power * factor;
        if !step.is_finite() || (low / step).abs() > 1e9 { return (low, raw, count); }
        let lower = (low / step).trunc() - f64::from(u8::from(low < 0.0));
        let upper = (high / step + 1.00001).floor();
        if count > 5 && 2.0 * (upper - lower) == count as f64 {
            target += 1;
            continue;
        }
        let first = (low / step - 0.0001).ceil();
        let last = (high / step + 0.0001).floor();
        return (first * step, step, (last - first).max(1.0) as usize);
    }
}

fn linear_ticks(axis: Axis, divisions: i32) -> Vec<Tick> {
    let magnitude = axis.low.abs().max(axis.high.abs());
    if magnitude > 1e300 || magnitude < 1e-300 {
        let scale = if magnitude > 1.0 { 1e300 } else { 1e-300 };
        let normalized = Axis { low: axis.low / scale, high: axis.high / scale, log: false };
        let mut result = linear_ticks(normalized, divisions);
        for t in &mut result {
            t.value = (t.value * scale).clamp(axis.low, axis.high);
            if t.label.is_some() { t.label = Some(tick(t.value - axis.offset())); }
        }
        return result;
    }
    let code = divisions.unsigned_abs() as usize;
    let major = code % 100;
    if major == 0 { return vec![]; }
    let mut secondary = (code / 100 % 100).max(1);
    let mut tertiary = (code / 10000 % 100).max(1);
    let (start, step) = if divisions < 0 || major == 1 {
        (axis.low, (axis.high - axis.low) / major as f64)
    } else {
        let (start, width, _) = optimized_step(axis.low, axis.high, major);
        let (sub_start, sub_width, sub_count) = optimized_step(start, start + width, secondary);
        if secondary > 1 { secondary = sub_count; }
        if tertiary > 1 { tertiary = optimized_step(sub_start, sub_start + sub_width, tertiary).2; }
        (start, width)
    };
    let per_major = secondary * tertiary;
    let spacing = step / per_major as f64;
    if spacing <= 0.0 || !spacing.is_finite() { return vec![]; }
    let first = ((axis.low - start) / spacing - 1e-7).ceil() as i64;
    let last = ((axis.high - start) / spacing + 1e-7).floor() as i64;
    let offset = axis.offset();
    (first..=last).map(|i| {
        let level = if i % per_major as i64 == 0 { 0 } else if i % tertiary as i64 == 0 { 1 } else { 2 };
        let value = (start + i as f64 * spacing).clamp(axis.low, axis.high);
        let displayed = if (value - offset).abs() < step * 1e-9 { 0.0 } else { value - offset };
        Tick { value, level, label: (level == 0).then(|| tick(displayed)) }
    }).collect()
}

// Use the spacing between labels to keep neighboring tick values distinct, including after an axis offset.
fn numeric_label(value: f64, spacing: f64) -> String {
    if value == 0.0 || (spacing.is_finite() && value.abs() < spacing * 1e-9) { return "0".into(); }
    let order = value.abs().log10().floor();
    let decimals = (1.0 - spacing.log10().floor()).max(1.0 - order).max(0.0);
    if decimals > 14.0 {
        let precision = (order + decimals).clamp(3.0, 14.0) as usize;
        return format!("{value:.precision$e}");
    }
    let decimals = decimals as usize;
    let mut text = format!("{value:.decimals$}");
    if decimals > 0 { text.truncate(text.trim_end_matches('0').trim_end_matches('.').len()); }
    text
}

pub fn ticks(axis: Axis, style: AxisStyle) -> Vec<Tick> {
    if style.divisions == 0 { return vec![]; }
    if axis.low == axis.high { return vec![Tick { value: axis.low, level: 0, label: Some(tick(axis.low)) }]; }
    if !axis.log {
        let mut result = linear_ticks(axis, style.divisions);
        let unit = 10f64.powi(style.exponent(axis));
        let offset = axis.offset();
        let mut majors = result.iter().filter(|t| t.level == 0);
        let step = majors.next().zip(majors.next()).map_or(axis.high / unit - axis.low / unit, |(a, b)| (b.value - a.value).abs() / unit);
        for t in result.iter_mut().filter(|t| t.level == 0) {
            t.label = Some(numeric_label((t.value - offset) / unit, step));
        }
        return result;
    }
    let primary = (style.divisions.unsigned_abs() % 100).max(1) as i32;
    let end_decade = |v: f64| { let e = v.log10(); (e + 1e-6f64.copysign(if e == 0.0 { -1.0 } else { e })) as i32 };
    let first = end_decade(axis.low) - 1;
    let last = end_decade(axis.high);
    let count = last - first + 1;
    let short = axis.short_log_range();
    let mut result = Vec::new();
    for exponent in first..=last {
        for multiple in 1..10 {
            if !short && multiple != 1 && count > 2 * primary && multiple != 5 { continue; }
            let value = if exponent < -308 { (multiple as f64 * 1e-16) * 10f64.powi(exponent + 16) }
                        else { multiple as f64 * 10f64.powf(exponent as f64) };
            if !value.is_finite() { continue; }
            // Decimal multiples can land one ULP outside an endpoint, for example 3 * 0.1.
            if axis.low - value > f64::EPSILON * axis.low || value - axis.high > f64::EPSILON * axis.high { continue; }
            let value = value.clamp(axis.low, axis.high);
            let j = exponent - first + 1;
            let labeled = if multiple == 1 { short || j == 1 || j == count || j % (count / primary).max(1) == 0 } else { short || style.more_log };
            let label = labeled.then(|| {
                if axis.offset() != 0.0 { numeric_label(value - axis.offset(), axis.high - axis.low) }
                else if short && (-3..=4).contains(&exponent) { tick(value) }
                else if style.plain_log {
                    match exponent {
                        -12..=-1 => format!("0.{}{multiple}", "0".repeat((-exponent - 1) as usize)),
                        0..=12 => format!("{multiple}{}", "0".repeat(exponent as usize)),
                        _ => tick(value),
                    }
                }
                else if exponent == 0 || exponent == 1 { format!("{}", multiple * 10i32.pow(exponent as u32)) }
                else if multiple == 1 { format!("10^{exponent}") }
                else { format!("{multiple}x10^{exponent}") }
            });
            result.push(Tick { value, level: u8::from(multiple != 1), label });
        }
    }
    // A zoomed range can lie entirely between two consecutive log ticks.
    if short && result.len() < 2 {
        for value in [axis.low, axis.high] {
            if !result.iter().any(|t| t.value == value) {
                let spacing = result.first().map_or(axis.high - axis.low, |t| (value - t.value).abs());
                result.push(Tick { value, level: 0, label: Some(numeric_label(value - axis.offset(), spacing)) });
            }
        }
        result.sort_by(|a, b| a.value.total_cmp(&b.value));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_and_offset_ticks_keep_their_scale() {
        let style = AxisStyle::default();
        let single = ticks(Axis { low: 0.012, high: 0.025, log: false }, AxisStyle { divisions: 2, ..style });
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].label.as_deref(), Some("0.02"));
        let axis = Axis { low: 1e-12, high: 1.000001e-12, log: false };
        assert_eq!(axis.offset(), axis.low);
        let labels: Vec<f64> = ticks(axis, style).into_iter().filter_map(|t| t.label).map(|s| s.parse().unwrap()).collect();
        assert!(labels.len() > 2 && labels.windows(2).all(|pair| pair[0] < pair[1]));
        for (low, high) in [(0.0024, 0.0026), (0.00094, 0.00101), (1.99997, 2.35)] {
            for t in ticks(Axis { low, high, log: true }, style) {
                assert_eq!(t.label.unwrap().parse::<f64>().unwrap(), t.value);
            }
        }
    }

    #[test]
    fn plain_log_decades_use_decimal_multiples() {
        let style = AxisStyle { more_log: true, plain_log: true, ..AxisStyle::default() };
        let labels: Vec<_> = ticks(Axis { low: 0.01, high: 100., log: true }, style).into_iter().filter_map(|t| t.label).collect();
        assert_eq!(&labels[..9], &["0.01", "0.02", "0.03", "0.04", "0.05", "0.06", "0.07", "0.08", "0.09"]);
        assert_eq!(&labels[9..18], &["0.1", "0.2", "0.3", "0.4", "0.5", "0.6", "0.7", "0.8", "0.9"]);
        assert_eq!(labels.last().unwrap(), "100");
    }

    #[test]
    fn optimized_steps_match_root_640() {
        for (lo, hi, n, first, count, width) in [
            (1., 9., 10, 1., 8, 1.), (0., 23., 10, 0., 11, 2.), (-3.2, 6.7, 10, -3., 9, 1.),
            (0.11, 0.91, 8, 0.2, 7, 0.1), (0., 2., 5, 0., 4, 0.5), (0., 1., 5, 0., 5, 0.2),
        ] {
            let (start, step, bins) = optimized_step(lo, hi, n);
            assert_eq!(bins, count);
            assert!((step - width).abs() < 1e-12 && (start - first).abs() < 1e-12);
        }
    }

    #[test]
    fn forced_divisions_and_log_flags() {
        let axis = Axis { low: 1., high: 100., log: true };
        let style = AxisStyle::default();
        let log = ticks(axis, style);
        assert_eq!(log.iter().filter(|t| t.level == 0).map(|t| t.value).collect::<Vec<_>>(), [1., 10., 100.]);
        assert_eq!(log.iter().filter(|t| t.level == 1 && t.label.is_none()).count(), 16);
        assert_eq!(ticks(axis, AxisStyle { more_log: true, ..style }).iter().filter(|t| t.label.is_some()).count(), 19);
        let linear = Axis { low: 1., high: 9., log: false };
        let forced = ticks(linear, AxisStyle { divisions: -204, ..style });
        assert_eq!(forced.iter().map(|t| (t.value as i32,t.level)).collect::<Vec<_>>(),
                   [(1,0),(2,1),(3,0),(4,1),(5,0),(6,1),(7,0),(8,1),(9,0)]);
        let huge = ticks(Axis { low: -1.7e308, high: 1.7e308, log: false }, style);
        assert!(!huge.is_empty() && huge.len() < 1000 && huge.iter().all(|t| t.value.is_finite()));
    }
}
