use crate::reader::{Heatmap, Histogram};
use crate::rebin::binned_statistics;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction { X, Y }

// Both grids store X as the fastest index. The variance grid also has the ROOT flow bins on all four sides.
fn sum_band(grid: &[f64], columns: usize, direction: Direction, band: Range<usize>, variances: bool) -> Result<Vec<f64>, &'static str> {
    let rows = grid.len() / columns;
    let (xs, ys, count) = match direction {
        Direction::X => (0..columns, band, columns),
        Direction::Y => (band, 0..rows, rows),
    };
    let mut sums = vec![0.; count];
    for y in ys {
        let cells = &grid[y * columns + xs.start..y * columns + xs.end];
        if variances && cells.iter().any(|&v| v < 0.) { return Err("A selected bin has a negative variance."); }
        match direction {
            Direction::X => {
                for (sum, cell) in sums.iter_mut().zip(cells) { *sum += cell; }
            }
            Direction::Y => sums[y] = cells.iter().sum(),
        }
    }
    if sums.iter().any(|v| !v.is_finite()) { return Err("The projected bin sum is outside the numeric range."); }
    Ok(sums)
}

/// Sum a band of regular bins. The first bin is zero-based. At the upper edge, ROOT shortens the band.
pub fn project(map: &Heatmap, direction: Direction, first: usize, width: usize) -> Result<Histogram, &'static str> {
    let nx = map.x_edges.len().saturating_sub(1);
    let ny = map.y_edges.len().saturating_sub(1);
    if nx == 0 || ny == 0 || nx.checked_mul(ny) != Some(map.values.len())
        || (!map.flows.is_empty() && map.flows.len() != 2 * (nx + ny))
        || (!map.sumw2.is_empty() && (nx + 2).checked_mul(ny + 2) != Some(map.sumw2.len())) {
        return Err("The projection data do not match the bin counts.");
    }
    let (axis, across, count, edges, label, style, offset) = match direction {
        Direction::X => ("X", "Y", ny, &map.x_edges, &map.x_label, 0, 2 * nx),
        Direction::Y => ("Y", "X", nx, &map.y_edges, &map.y_label, 1, 0),
    };
    if first >= count || width == 0 { return Err("Select at least one regular bin."); }
    let end = first.saturating_add(width).min(count);
    let values = sum_band(&map.values, nx, direction, first..end, false)?;
    let sumw2 = if map.sumw2.is_empty() { Vec::new() } else {
        sum_band(&map.sumw2, nx + 2, direction, first + 1..end + 1, true)?
    };
    let flow = |start: usize| -> f64 {
        if map.flows.is_empty() { 0. } else { map.flows[start + first..start + end].iter().sum() }
    };
    let (underflow, overflow) = (flow(offset), flow(offset + count));
    let total = values.iter().fold(underflow, |sum, v| sum + v) + overflow;
    if !total.is_finite() { return Err("The projected total is outside the numeric range."); }

    // TH2::DoProjection preserves the original moments for the full axis or a band with the same total weight.
    let tolerance = if map.is_float { 1e-6 } else { 1e-12 };
    let full = first == 0 && end == count;
    let stored = map.total_weight.filter(|w| w.is_finite() && *w != 0. && (full || (total - w).abs() < w.abs() * tolerance));
    let saved_stats = if full || stored.is_some() { map.stats[style] } else { None };
    let stats = saved_stats.or_else(|| binned_statistics(&values, edges));

    // ROOT includes the output flow bins in the unweighted count. Effective entries use regular bins only.
    let entries = if sumw2.is_empty() {
        (total + 0.5).floor()
    } else {
        let (w, w2) = stored.zip(map.total_weight_squared).unwrap_or_else(|| {
            (values.iter().sum(), sumw2[1..sumw2.len() - 1].iter().sum())
        });
        if !w2.is_finite() || w2 < 0. { return Err("The projected variance is invalid."); }
        if w2 == 0. { w.abs() } else { w * w / w2 }
    };
    if !entries.is_finite() { return Err("The projected entry count is outside the numeric range."); }
    let range = if end == first + 1 { format!("bin {end}") } else { format!("bins {}-{end}", first + 1) };
    Ok(Histogram {
        title: format!("Projection {axis} | {across} {range} | {}", map.title),
        x_label: label.clone(), y_label: map.z_label.clone(), styles: [map.styles[style], map.styles[2]],
        edges: edges.clone(), values, entries, stats, underflow, overflow, sumw2, ..Histogram::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::AxisStats;

    // Three nonuniform X bins and two Y bins. These values and expected statistics come from TH2D projections.
    fn example() -> Heatmap {
        Heatmap {
            x_label: "Energy".into(), y_label: "Time".into(), z_label: "Weight".into(),
            x_edges: vec![0., 2., 5., 9.], y_edges: vec![-6., -2., 1.],
            values: vec![3., -1., 0., 0., 2., 4.],
            flows: vec![0., 0., 8., 0., 9., 0., 5., 6., 7., 0.],
            sumw2: vec![0., 0., 0., 64., 0., 25., 9., 1., 0., 49., 36., 0., 4., 16., 0., 0., 0., 81., 0., 0.],
            total_weight: Some(8.), total_weight_squared: Some(30.),
            stats: [Some(AxisStats { mean: 5.1875, std_dev: 2.9679275176459416 }), Some(AxisStats { mean: -1.875, std_dev: 2.0879116360612584 })],
            ..Heatmap::default()
        }
    }

    #[test]
    fn x_band_sums_rows_and_shortens_at_the_upper_edge() {
        let map = example();
        let first = project(&map, Direction::X, 0, 1).unwrap();
        assert_eq!(first.edges, map.x_edges);
        assert_eq!(first.values, [3., -1., 0.]);
        assert_eq!((first.underflow, first.overflow), (5., 7.));
        assert_eq!(first.sumw2, [25., 9., 1., 0., 49.]);
        assert_eq!(first.entries, 0.4);
        assert_eq!(first.stats.unwrap().mean, -0.25);
        let last = project(&map, Direction::X, 1, usize::MAX).unwrap();
        assert_eq!(last.values, [0., 2., 4.]);
        assert!(last.title.contains("Y bin 2"));
        let full = project(&map, Direction::X, 0, 2).unwrap();
        assert_eq!(full.values, [3., 1., 4.]);
        assert_eq!(full.sumw2, [61., 9., 5., 16., 49.]);
        assert_eq!(full.stats.unwrap().mean, 5.1875);
        assert_eq!(full.entries, 64. / 30.);
    }

    #[test]
    fn y_band_sums_columns_and_preserves_axis_metadata() {
        let mut map = example();
        map.styles[1].divisions = -504;
        let h = project(&map, Direction::Y, 0, 2).unwrap();
        assert_eq!(h.edges, map.y_edges);
        assert_eq!(h.styles[0].divisions, -504);
        assert_eq!((h.x_label, h.y_label), (map.y_label, map.z_label));
        assert_eq!(h.values, [2., 2.]);
        assert_eq!((h.underflow, h.overflow), (0., 9.));
        assert_eq!(h.sumw2, [0., 10., 4., 81.]);
        assert_eq!(h.entries, 16. / 14.);
        assert_eq!((h.stats.unwrap().mean, h.stats.unwrap().std_dev), (-2.25, 1.75));
    }

    #[test]
    fn unweighted_entries_include_flows_and_matching_totals_reuse_moments() {
        let mut map = example();
        map.sumw2.clear();
        map.values = vec![1., 1., 0., 0., 1., 1.];
        map.flows = vec![0., 0., 1., 0., 1., 0., 1., 1., 1., 0.];
        map.total_weight = Some(4.);
        map.stats[0] = Some(AxisStats { mean: 4.125, std_dev: 2.407670035532278 });
        let first = project(&map, Direction::X, 0, 1).unwrap();
        assert_eq!(first.entries, 4.);
        assert!(first.sumw2.is_empty());
        assert_eq!(first.stats.unwrap().mean, 4.125);
        let full = project(&map, Direction::X, 0, 2).unwrap();
        assert_eq!(full.entries, 7.);
        map.flows.clear();
        assert_eq!(project(&map, Direction::X, 0, 2).unwrap().entries, 4.);
    }

    #[test]
    fn reject_invalid_bands_and_corrupt_cells_only_when_selected() {
        let mut map = example();
        assert!(project(&map, Direction::Y, 3, 1).is_err());
        assert!(project(&map, Direction::X, 0, 0).is_err());
        map.flows[7] = f64::NAN;
        map.sumw2[11] = -1.;
        assert!(project(&map, Direction::X, 0, 1).is_ok());
        assert!(project(&map, Direction::X, 1, 1).is_err());
        assert!(project(&map, Direction::Y, 0, 1).is_err());
        map.sumw2.clear();
        assert!(project(&map, Direction::X, 1, 1).is_err());
        map.flows.clear();
        map.values[1] = f64::MAX;
        map.values[4] = f64::MAX;
        assert!(project(&map, Direction::X, 0, 2).is_err());
    }
}
