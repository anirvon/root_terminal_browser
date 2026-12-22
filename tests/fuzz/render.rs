use crate::browser::Scales;
use crate::canvas::Pad;
use crate::graph::graph_chart;
use crate::heatmap::{map_axes, map_band, map_grid, Palette};
use crate::live::Band;
use crate::plot::{chart, one_axes};
use crate::projection::{profile, project, Direction};
use crate::reader::{Graph, Heatmap, Histogram};
use crate::ticks::AxisStyle;
use std::env;

// SplitMix64 keeps each generated case repeatable without a build dependency.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut n = self.0;
        n = (n ^ (n >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        n = (n ^ (n >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((n ^ (n >> 31)) % limit as u64) as usize
    }

    fn edges(&mut self, bins: usize) -> Vec<f64> {
        let scale = 10.0_f64.powi(self.below(25) as i32 - 12);
        let mut position = self.below(32) as i32 - 24;
        let mut edges = vec![f64::from(position) * scale];
        for _ in 0..bins {
            position += 1 + self.below(9) as i32;
            edges.push(f64::from(position) * scale);
        }
        edges
    }

    fn value(&mut self) -> f64 {
        f64::from(self.below(41) as i32 - 20)
    }

    fn style(&mut self) -> AxisStyle {
        AxisStyle { divisions: [0, 1, 5, 510, -504, 20510][self.below(6)], more_log: self.below(2) == 1, plain_log: self.below(2) == 1 }
    }
}

fn check_case(seed: u64) {
    let mut rng = Random(seed);
    let nx = 1 + rng.below(32);
    let ny = 1 + rng.below(12);
    let width = 30 + rng.below(121);
    let height = 2 + rng.below(40);
    let scales = Scales { x: rng.below(2) == 1, y: rng.below(2) == 1, z: rng.below(2) == 1 };
    let hist = Histogram {
        edges: rng.edges(nx), values: (0..nx).map(|_| rng.value()).collect(),
        sumw2: (0..nx + 2).map(|_| rng.value().abs()).collect(), underflow: rng.value(), overflow: rng.value(),
        styles: [rng.style(), rng.style()], ..Default::default()
    };
    let factor = rng.below(nx + 3);
    let grouped = hist.rebin(factor);
    if factor == 0 || factor > nx {
        assert!(grouped.is_err());
    } else {
        let result = grouped.unwrap();
        assert_eq!(result.values.len(), nx / factor);
        assert_eq!(result.edges, hist.edges.iter().step_by(factor).copied().collect::<Vec<_>>());
        assert_eq!(result.underflow, hist.underflow);
        assert_eq!(result.values.iter().sum::<f64>() + result.overflow, hist.values.iter().sum::<f64>() + hist.overflow);
        assert_eq!(result.sumw2.len(), result.values.len() + 2);
        assert_eq!(result.sumw2.iter().sum::<f64>(), hist.sumw2.iter().sum::<f64>());
    }
    let has_x = !scales.x || hist.edges[nx] > 0.0;
    let has_y = hist.values.iter().zip(&hist.edges[1..]).any(|(&v, &edge)| v > 0.0 && (!scales.x || edge > 0.0));
    let axes = one_axes(&hist, scales);
    let visible_histogram = has_x && (!scales.y || has_y);
    assert_eq!(axes.is_ok(), visible_histogram);
    if let Ok((x, y)) = axes {
        let (lines, gutter) = chart(&hist, width, height, x, y);
        assert_eq!(lines.len(), height + 2);
        assert!(lines.iter().all(|line| line.len() == width));
        assert!(lines[..height].iter().all(|line| b"|+:.".contains(&line.as_bytes()[gutter - 1])));
        assert_eq!(lines[height].as_bytes()[gutter - 1], b'+');
    }
    let map = Heatmap {
        title: String::new(), x_label: String::new(), y_label: String::new(), z_label: String::new(),
        x_edges: hist.edges.clone(), y_edges: rng.edges(ny), values: (0..nx * ny).map(|_| rng.value()).collect(),
        styles: [rng.style(), rng.style(), rng.style()], sumw2: vec![1.; (nx + 2) * (ny + 2)], ..Heatmap::default()
    };
    // Sum individual source cells as a reference, including bands clipped at the top or right.
    for (direction, length, across) in [(Direction::X, nx, ny), (Direction::Y, ny, nx)] {
        let first = seed as usize % across;
        let band = 1 + (seed >> 32) as usize % across;
        let projection = project(&map, direction, first, band).unwrap();
        let centers = direction.edges(&map);
        let mut expected = vec![0.; length];
        let mut weighted = vec![0.; length];
        for (i, &value) in map.values.iter().enumerate() {
            let (x, y) = (i % nx, i / nx);
            let (bin, row) = if direction == Direction::X { (x, y) } else { (y, x) };
            if (first..first + band).contains(&row) {
                expected[bin] += value;
                weighted[bin] += value * (centers[row] + centers[row + 1]) / 2.;
            }
        }
        assert_eq!(projection.values, expected);
        let g = profile(&map, direction, first, band).unwrap();
        assert_eq!(g.profile.as_ref().unwrap().edges, projection.edges);
        let occupied = expected.iter().enumerate().filter(|(_, w)| **w != 0.);
        assert_eq!(g.x.len(), occupied.clone().count());
        let scale = centers[0].abs().max(centers[across].abs());
        for (point, (bin, &w)) in occupied.enumerate() {
            assert_eq!(g.x[point], (projection.edges[bin] + projection.edges[bin + 1]) / 2.);
            assert!((g.y[point] - weighted[bin] / w).abs() <= scale * 1e-10);
            assert!(g.ey_low[point].is_finite() && g.ey_low[point] >= 0.);
        }
        let scales = direction.projected_scales(scales);
        if let Ok((x, y)) = g.axes(scales) {
            let chart = graph_chart(&g, width, height, x, y);
            assert!(chart.visible > 0 && chart.visible <= g.x.len());
            assert!(chart.lines.iter().all(|line| line.len() == width));
        }
    }
    let has_z = map.values.iter().enumerate().any(|(i, &v)| v > 0.0 && (!scales.x || map.x_edges[i % nx + 1] > 0.0)
                                                                       && (!scales.y || map.y_edges[i / nx + 1] > 0.0));
    let axes = map_axes(&map, scales);
    let visible_map = has_x && (!scales.y || map.y_edges[ny] > 0.0) && (!scales.z || has_z);
    assert_eq!(axes.is_ok(), visible_map);
    if let Ok((x, y, z)) = axes {
        let grid = map_grid(&map, width, height, (x, y, z), false);
        let columns = width - grid.gutter - grid.z_ruler.label_width() - 4;
        assert_eq!(grid.x.cells, columns);
        assert_eq!(grid.levels.len(), height * columns);
        assert_eq!(grid.filled.len(), height * columns);
        assert!(grid.levels.iter().flatten().all(|&level| level <= 7));
        for (direction, axis) in [(Direction::X, grid.y), (Direction::Y, grid.x)] {
            let edges = direction.edges(&map);
            let cell = seed as usize % axis.cells;
            let first = axis.bin_at(edges, cell);
            let band = Band { direction, first, width: 1 + (seed >> 8) as usize % (edges.len() - 1) };
            let (strip, _) = map_band(&map, band, grid.x, grid.y, z);
            let rows = strip.levels.len() / strip.width;
            assert!(strip.left + strip.width <= columns && strip.top + rows <= height);
            let pointer = if direction == Direction::X { height - 1 - cell } else { cell };
            let start = if direction == Direction::X { strip.top } else { strip.left };
            assert!((start..start + if direction == Direction::X { rows } else { strip.width }).contains(&pointer));
            let occupied = map.values.iter().enumerate().any(|(i, &value)| {
                let bin = if direction == Direction::X { i / nx } else { i % nx };
                (first..band.end(&map)).contains(&bin) && map.x_edges[i % nx + 1] > x.low && map.y_edges[i / nx + 1] > y.low
                    && (value > 0. || (!z.log && value < 0.))
            });
            assert_eq!(strip.levels.iter().any(Option::is_some), occupied);
        }
    }

    let mut graph = Graph {
        x: (0..nx).map(|_| rng.value()).collect(), y: (0..nx).map(|_| rng.value()).collect(),
        styles: [rng.style(), rng.style()], ..Default::default()
    };
    if rng.below(2) == 1 {
        for errors in [&mut graph.ex_low, &mut graph.ex_high, &mut graph.ey_low, &mut graph.ey_high] {
            errors.extend((0..nx).map(|_| rng.value().abs()));
        }
    }
    let visible = (0..nx).filter(|&i| (!scales.x || graph.x[i] > 0.) && (!scales.y || graph.y[i] > 0.)).count();
    let axes = graph.axes(scales);
    assert_eq!(axes.is_ok(), visible > 0);
    if let Ok((x, y)) = axes {
        let chart = graph_chart(&graph, width, height, x, y);
        assert_eq!(chart.visible, visible);
        assert_eq!(chart.filled.len(), height * (width - chart.gutter));
        assert!(chart.lines.iter().all(|line| line.len() == width));
        let markers = chart.lines[..height].iter().map(|line| line[chart.gutter..].matches('*').count()).sum::<usize>();
        assert!((1..=visible).contains(&markers));
    }

    // Leave enough space for all labels. Any visible layer must give the pad a usable range.
    let mut data = serde_json::json!({
        "name": "overlay", "bounds": [0., 0., 1., 1.], "log": [scales.x, scales.y, scales.z], "omitted": [],
        "layers": [{"name": "bars", "histogram": hist}, {"name": "points", "graph": graph}, {"heatmap": map}]
    });
    data["layers"].as_array_mut().unwrap().rotate_left(rng.below(3));
    let pad: Pad = serde_json::from_value(data).unwrap();
    let chart = pad.chart(100, 24, Palette::Mono);
    assert_eq!(chart.is_ok(), visible_histogram || visible_map || visible > 0);
}

#[test]
#[ignore = "Run the release fuzz target to select a seed and case count."]
fn generated_plots() {
    let seed: u64 = env::var("ROOT_BROWSER_FUZZ_SEED").unwrap_or_else(|_| "1729".into()).parse().expect("Invalid fuzz seed");
    let cases: u64 = env::var("ROOT_BROWSER_FUZZ_CASES").unwrap_or_else(|_| "10000".into()).parse().expect("Invalid case count");
    assert!(cases > 0);
    for index in 0..cases {
        let case_seed = seed.wrapping_add(index);
        if std::panic::catch_unwind(|| check_case(case_seed)).is_err() {
            panic!("Failed case {index}. Repeat with ROOT_BROWSER_FUZZ_SEED={case_seed} and ROOT_BROWSER_FUZZ_CASES=1.");
        }
    }
}
