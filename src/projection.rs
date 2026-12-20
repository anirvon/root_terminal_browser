use crate::reader::{AxisStats, Graph, Heatmap, Histogram, ProfileInfo};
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

// A band starts at a zero-based regular bin. At the upper edge, ROOT shortens the band.
fn band_end(map: &Heatmap, direction: Direction, first: usize, width: usize) -> Result<usize, &'static str> {
    let nx = map.x_edges.len().saturating_sub(1);
    let ny = map.y_edges.len().saturating_sub(1);
    if nx == 0 || ny == 0 || nx.checked_mul(ny) != Some(map.values.len())
        || (!map.flows.is_empty() && map.flows.len() != 2 * (nx + ny))
        || (!map.sumw2.is_empty() && (nx + 2).checked_mul(ny + 2) != Some(map.sumw2.len())) {
        return Err("The projection data do not match the bin counts.");
    }
    let count = direction.edges(map).len() - 1;
    if first >= count || width == 0 { return Err("Select at least one regular bin."); }
    Ok(first.saturating_add(width).min(count))
}

fn band_title(kind: &str, map: &Heatmap, direction: Direction, first: usize, end: usize) -> String {
    let range = if end == first + 1 { format!("bin {end}") } else { format!("bins {}-{end}", first + 1) };
    format!("{kind} {} | {} {range} | {}", direction.axis(), direction.summed_axis(), map.title)
}

pub fn project(map: &Heatmap, direction: Direction, first: usize, width: usize) -> Result<Histogram, &'static str> {
    let end = band_end(map, direction, first, width)?;
    let nx = map.x_edges.len() - 1;
    let count = direction.edges(map).len() - 1;
    let (edges, label, style, offset) = match direction {
        Direction::X => (&map.x_edges, &map.x_label, 0, 2 * nx),
        Direction::Y => (&map.y_edges, &map.y_label, 1, 0),
    };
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
    Ok(Histogram {
        title: band_title("Projection", map, direction, first, end),
        x_label: label.clone(), y_label: map.z_label.clone(), styles: [map.styles[style], map.styles[2]],
        edges: edges.clone(), values, entries, stats, underflow, overflow, sumw2, ..Histogram::default()
    })
}

// Subtract the first occupied center before summing. This keeps the spread exactly zero for a single contributing bin.
#[derive(Default)]
struct Moments {
    origin: Option<f64>,
    sum: f64,
    sum2: f64,
}

impl Moments {
    fn add(&mut self, value: f64, weight: f64) {
        let delta = value - *self.origin.get_or_insert(value);
        self.sum += weight * delta;
        self.sum2 += weight * delta * delta;
    }

    fn mean_variance(&self, weight: f64) -> (f64, f64) {
        if weight == 0. { return (0., 0.); }
        let offset = self.sum / weight;
        (self.origin.unwrap_or(0.) + offset, self.sum2 / weight - offset * offset)
    }

    fn stats(&self, weight: f64) -> Option<AxisStats> {
        let (mean, variance) = self.mean_variance(weight);
        (mean.is_finite() && variance.is_finite()).then(|| AxisStats { mean, std_dev: variance.max(0.).sqrt() })
    }
}

/// Compute TH2::ProfileX or ProfileY from the bin centers and cell weights in the selected band.
pub fn profile(map: &Heatmap, direction: Direction, first: usize, width: usize) -> Result<Graph, &'static str> {
    let end = band_end(map, direction, first, width)?;
    let nx = map.x_edges.len() - 1;
    let across = direction.edges(map);
    let (edges, label, mean_label, style) = match direction {
        Direction::X => (&map.x_edges, &map.x_label, &map.y_label, 0),
        Direction::Y => (&map.y_edges, &map.y_label, &map.x_label, 1),
    };
    let mut graph = Graph {
        classname: "TProfile".into(), title: band_title("Profile", map, direction, first, end),
        x_label: label.clone(), y_label: format!("Mean {mean_label}"), styles: [map.styles[style], map.styles[1 - style]],
        ..Graph::default()
    };
    let (mut x_stats, mut y_stats) = (Moments::default(), Moments::default());
    let (mut total, mut total_w2) = (0., 0.);
    let weighted = !map.sumw2.is_empty();
    for (out, pair) in edges.windows(2).enumerate() {
        let mut bin = Moments::default();
        let (mut sum, mut sumw2) = (0., 0.);
        for i in first..end {
            let (x, y) = if direction == Direction::X { (out, i) } else { (i, out) };
            let weight = map.values[y * nx + x];
            // TH2::DoProfile skips a cell with zero content even if it has a stored variance.
            if weight == 0. { continue; }
            if weighted {
                let variance = map.sumw2[(y + 1) * (nx + 2) + x + 1];
                if variance < 0. || !variance.is_finite() { return Err("A selected bin has an invalid variance."); }
                sumw2 += variance;
            }
            let center = across[i] * 0.5 + across[i + 1] * 0.5;
            bin.add(center, weight);
            y_stats.add(center, weight);
            sum += weight;
        }
        total_w2 += sumw2;
        if sum == 0. { continue; }
        let center = pair[0] * 0.5 + pair[1] * 0.5;
        let (mean, variance) = bin.mean_variance(sum);
        // TProfile uses the absolute variance for the bin error, even with signed weights.
        let effective = if weighted { sum * sum / sumw2 } else { sum };
        let error = variance.abs().sqrt() / effective.sqrt();
        if !effective.is_finite() || !mean.is_finite() || !error.is_finite() {
            return Err("This profile has a non-finite weight, mean or error.");
        }
        total += sum;
        x_stats.add(center, sum);
        graph.x.push(center);
        graph.y.push(mean);
        graph.ey_low.push(error);
    }
    let entries = if weighted && total_w2 > 0. { total * total / total_w2 } else { total };
    if !entries.is_finite() || !total_w2.is_finite() { return Err("The profile entry count is outside the numeric range."); }
    graph.profile = Some(ProfileInfo { edges: edges.clone(), entries });
    graph.stats = [x_stats.stats(total), y_stats.stats(total)];
    graph.ex_low = vec![0.; graph.x.len()];
    graph.ex_high = vec![0.; graph.x.len()];
    graph.ey_high = graph.ey_low.clone();
    Ok(graph)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    // Reference values from TH2D::ProfileX and ProfileY with the same regular cells, flow bins and Sumw2.
    #[test]
    fn weighted_x_profile_preserves_the_axis_and_uses_effective_entries() {
        let mut map = example();
        map.styles[0].divisions = -508;
        map.sumw2[8] = 900.; // A zero-content cell does not contribute, even with a stored variance.
        let g = profile(&map, Direction::X, 0, 2).unwrap();
        assert!(g.title.contains("Profile X | Y bins 1-2"));
        assert_eq!(g.classname, "TProfile");
        assert_eq!(g.x_label, "Energy");
        assert_eq!(g.y_label, "Mean Time");
        assert_eq!(g.styles[0].divisions, -508);
        let info = g.profile.unwrap();
        assert_eq!(info.edges, map.x_edges);
        assert_eq!(info.entries, 64. / 30.);
        assert_eq!(g.x, [1., 3.5, 7.]);
        assert_eq!(g.y, [-4., 3., -0.5]);
        assert_eq!(g.ex_low, [0.; 3]);
        assert_eq!(g.ex_low, g.ex_high);
        assert_eq!(g.ey_low, g.ey_high);
        assert!((g.ey_low[1] - 11.067971810589327).abs() < 1e-12);
        let (x, y) = (g.stats[0].unwrap(), g.stats[1].unwrap());
        assert_eq!((x.mean, y.mean), (4.3125, -1.375));
        assert!((x.std_dev - 2.7943861132635197).abs() < 1e-12);
        assert!((y.std_dev - 1.5155444566227676).abs() < 1e-12);
    }

    #[test]
    fn y_profile_integrates_only_the_selected_columns() {
        let mut map = example();
        let g = profile(&map, Direction::Y, 0, 2).unwrap();
        assert_eq!(g.x_label, "Time");
        assert_eq!(g.y_label, "Mean Energy");
        let info = g.profile.unwrap();
        assert_eq!(info.edges, map.y_edges);
        assert_eq!(info.entries, 16. / 14.);
        assert_eq!(g.x, [-4., -0.5]);
        assert_eq!(g.y, [-0.25, 3.5]);
        assert!((g.ey_low[0] - 3.4232659844072884).abs() < 1e-12);
        assert_eq!(g.ey_low[1], 0.);
        assert_eq!((g.stats[0].unwrap().mean, g.stats[1].unwrap().mean), (-2.25, 1.625));

        let last = profile(&map, Direction::Y, 2, usize::MAX).unwrap();
        assert!(last.title.contains("Profile Y | X bin 3"));
        assert_eq!(last.x, [-0.5]);
        assert_eq!(last.y, [7.]);
        assert_eq!(last.ey_low, [0.]);
        map.sumw2.clear();
        let plain = profile(&map, Direction::Y, 0, 2).unwrap();
        assert_eq!(plain.profile.unwrap().entries, 4.);
        assert_eq!(plain.y, g.y);
        assert!((plain.ey_low[0] - 1.5309310892394863).abs() < 1e-12);
    }

    #[test]
    fn profiles_omit_undefined_bins_but_keep_a_real_zero_mean() {
        let mut map = example();
        map.y_edges = vec![-2., 0., 2.];
        map.values = vec![3., -2., 0., 3., 2., 0.];
        map.sumw2[11] = 9.;
        let g = profile(&map, Direction::X, 0, 2).unwrap();
        assert_eq!(g.x, [1.]);
        assert_eq!(g.y, [0.]);
        assert!((g.ey_low[0] - 1. / 2f64.sqrt()).abs() < 1e-12);
        assert_eq!(g.profile.unwrap().entries, 36. / 23.);
        assert!((g.stats[1].unwrap().mean - 4. / 6.).abs() < 1e-12);
        let empty = profile(&map, Direction::Y, 2, 1).unwrap();
        assert!(empty.x.is_empty() && empty.y.is_empty() && empty.ey_high.is_empty());
        assert_eq!(empty.profile.unwrap().entries, 0.);
        assert_eq!(empty.stats[1].unwrap().mean, 0.);
    }

    #[test]
    fn narrow_profiles_have_no_spurious_error_and_bad_data_stay_local() {
        let mut map = example();
        map.y_edges = vec![3.2, 3.4, 3.6];
        map.sumw2[12] = -1.;
        let first = profile(&map, Direction::X, 0, 1).unwrap();
        assert_eq!(first.ey_low, [0., 0.]);
        assert!(profile(&map, Direction::X, 1, 1).is_err());
        map.sumw2[6] = 0.;
        assert!(profile(&map, Direction::X, 0, 1).is_err());
        assert!(profile(&map, Direction::Y, 3, 1).is_err());
        assert!(profile(&map, Direction::Y, 0, 0).is_err());
        map.values.pop();
        assert!(profile(&map, Direction::X, 0, 1).is_err());
    }
}
