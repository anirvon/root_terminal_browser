use crate::browser::Scales;
use crate::reader::Histogram;
use crate::ticks::Ruler;
pub use root_axis::Axis;

fn columns(hist: &Histogram, width: usize, axis: Axis) -> Vec<(f64, f64)> {
    let mut peaks = vec![(0.0_f64, 0.0_f64); width];
    for (bin, &value) in hist.edges.windows(2).zip(&hist.values) {
        for (low, high) in &mut peaks[axis.span(bin[0], bin[1], width)] {
            *low = low.min(value);
            *high = high.max(value);
        }
    }
    peaks
}

pub fn one_axes(hist: &Histogram, scales: Scales) -> Result<(Axis, Axis), &'static str> {
    let x = Axis::edges(&hist.edges, scales.x).ok_or("Log X needs a positive range.")?;
    let first = hist.edges[1..].partition_point(|&edge| edge <= x.low);
    let visible = &hist.values[first..];
    let min = visible.iter().copied().fold(0.0, f64::min);
    let max = visible.iter().copied().fold(0.0, f64::max);
    let extent = min.abs().max(max);
    let (low, high) = if scales.y {
        let least = visible.iter().copied().filter(|v| *v > 0.0).reduce(f64::min).ok_or("Log Y needs positive bins.")?;
        ((least * 0.5).max(f64::from_bits(1)), max)
    } else if extent == 0.0 { (0.0, 1.0) }
    else { (if min < 0.0 { -extent } else { 0.0 }, if max > 0.0 { extent } else { 0.0 }) };
    Ok((x, Axis { low, high, log: scales.y }))
}

pub fn histogram_cells(hist: &Histogram, cells: usize, height: usize, x: Axis, y: Axis) -> Vec<u8> {
    let peaks = columns(hist, cells, x);
    let base = (y.position(if y.log { y.low } else { 0.0 }) * height as f64).round() as usize;
    let mut data = Vec::with_capacity(height * cells);
    for row in 0..height {
        let step = height - row;
        for &(low, high) in &peaks {
            let top = (y.position(high) * height as f64).round() as usize;
            let bottom = (y.position(low) * height as f64).round() as usize;
            let above = high > 0.0 && step > base && step <= top.max(base + 1);
            let below = !y.log && low < 0.0 && step <= base && step > bottom.min(base.saturating_sub(1));
            data.push(if above || below { b'#' } else if step == base { b'-' } else { b' ' });
        }
    }
    data
}

pub fn chart(hist: &Histogram, width: usize, height: usize, x: Axis, y: Axis) -> (Vec<String>, usize) {
    let yr = Ruler::y_axis(y, hist.styles[1], height);
    let gutter = yr.label_width() + 2;
    let cells = width.saturating_sub(gutter).max(1);
    let data = histogram_cells(hist, cells, height, x, y);
    let mut lines = Vec::with_capacity(height + 2);
    for (row, cells) in data.chunks_exact(cells).enumerate() {
        let mut line = yr.y_prefix(row, gutter);
        line.push_str(std::str::from_utf8(cells).unwrap());
        lines.push(line);
    }
    lines.extend(yr.baseline(x, hist.styles[0], cells, gutter));
    (lines, gutter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn histogram(edges: &[f64], values: &[f64]) -> Histogram {
        Histogram { edges: edges.to_vec(), values: values.to_vec(), ..Default::default() }
    }

    #[test]
    fn shared_bin_edges_do_not_spread_peaks_into_empty_columns() {
        for (edges, log) in [([0., 1., 2., 3., 4.], false), ([1., 10., 100., 1000., 10000.], true)] {
            let h = histogram(&edges, &[0., 7., 0., -3.]);
            let x = Axis::edges(&edges, log).unwrap();
            for width in 4..=160 {
                let peaks = columns(&h, width, x);
                for (i, &peak) in peaks.iter().enumerate() {
                    let value = h.values[(2 * i + 1) * 2 / width];
                    assert_eq!(peak, (value.min(0.), value.max(0.)), "width {width}, column {i}, log {log}");
                }
            }
        }
    }

    #[test]
    fn variable_width_and_signed_bins_survive_column_collisions() {
        let hist = histogram(&[0., 1., 2., 8.], &[-2., 4., 1.]);
        assert_eq!(columns(&hist, 4, Axis::edges(&hist.edges, false).unwrap()), vec![(-2., 4.), (0., 1.), (0., 1.), (0., 1.)]);
        let (x, y) = one_axes(&hist, Scales::default()).unwrap();
        let (narrow, gutter) = chart(&hist, 1, 3, x, y);
        assert_eq!(narrow[0].len(), gutter + 1);
        let (lines, _) = chart(&hist, 30, 11, x, y);
        assert!(lines[0].contains('#'));
        assert!(lines[5].contains('+'));
        assert!(lines[7].contains('#'));
        assert!(!lines[10].contains('#'));
    }

    #[test]
    fn all_y_ticks_use_the_same_axis_column() {
        let mut h = histogram(&[0., 1.], &[1.]);
        h.styles[1].divisions = -205;
        let (x, y) = one_axes(&h, Scales::default()).unwrap();
        let (lines, gutter) = chart(&h, 30, 20, x, y);
        let spine = gutter - 1;
        for (row, label, mark) in [(0, "1", '+'), (1, "", '|'), (2, "", ':'), (12, "0.4", '+'), (20, "0", '+')] {
            assert_eq!(lines[row][..spine].trim(), label);
            assert_eq!(lines[row].as_bytes()[spine], mark as u8);
        }
        assert_eq!(lines[21].as_bytes()[spine], b'0'); // X minimum directly below the corner.
        assert!(lines[..20].iter().all(|line| line[gutter..].starts_with('#')));
        assert!(lines.iter().all(|line| line.len() == 30));
    }

    #[test]
    fn log_axes_map_decades_and_clip_nonpositive_bins() {
        let axis = Axis::edges(&[-2., 0., 1., 10., 100.], true).unwrap();
        assert_eq!(axis.low, 0.1);
        assert!(axis.span(-2., 0., 30).is_empty());
        assert!((axis.position(10.) - 2. / 3.).abs() < 1e-12);
        let hist = histogram(&[-2., 0., 1., 10., 100.], &[1000., -1., 1., 100.]);
        let scales = Scales { x: true, y: true, z: false };
        let (x, y) = one_axes(&hist, scales).unwrap();
        let (lines, gutter) = chart(&hist, 50, 11, x, y);
        assert_eq!(lines[0][..gutter].trim_start(), "10^2 +");
        assert_eq!(lines[11].as_bytes()[gutter - 1], b'+');
        assert!(!lines[0][gutter..].starts_with('#'));
        assert!(one_axes(&histogram(&[-2., -1.], &[1.]), scales).is_err());
        assert!(one_axes(&histogram(&[1., 2.], &[-1.]), scales).is_err());
    }
}
