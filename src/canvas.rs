//! A compact preview of a saved drawing. Each pad has its own axes, shared by all of its plots.
use crate::browser::Scales;
use crate::graph::graph_cells;
use crate::heatmap::{map_axes, map_grid, palette_level, Palette};
use crate::plot::{histogram_cells, one_axes, Axis};
use crate::reader::{Graph, Heatmap, Histogram};
use crate::ticks::{AxisStyle, Ruler};
use serde::Deserialize;
use unicode_width::UnicodeWidthStr;

#[derive(Deserialize)]
pub struct Canvas {
    pub pads: Vec<Pad>,
    pub omitted: Vec<String>,
}

#[derive(Deserialize)]
pub struct Pad {
    pub name: String,
    bounds: [f64; 4],
    log: [bool; 3],
    layers: Vec<Layer>,
    pub omitted: Vec<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Layer {
    Bars { name: String, histogram: Box<Histogram> },
    Map { heatmap: Box<Heatmap> },
    Points { name: String, graph: Box<Graph> },
    Line { line: [f64; 4] },
}

pub struct Region {
    pub left: usize,
    pub top: usize,
    pub width: usize,
    pub height: usize,
}

impl Canvas {
    pub fn layout(&self, width: usize, height: usize) -> Result<Vec<Region>, &'static str> {
        let mut regions: Vec<Region> = Vec::new();
        for pad in &self.pads {
            let [left, bottom, right, top] = pad.bounds;
            // ROOT uses the lower left corner. Round shared edges once in the same coordinate system.
            let col = |x: f64| (x.clamp(0., 1.) * width as f64).round() as usize;
            let row = |y: f64| ((1. - y.clamp(0., 1.)) * height as f64).round() as usize;
            let (left, right, top, bottom) = (col(left), col(right), row(top), row(bottom));
            if right < left + 15 || bottom < top + 7 {
                return Err("Enlarge the terminal or select an individual plot.");
            }
            if regions.iter().any(|r| left < r.left + r.width && right > r.left && top < r.top + r.height && bottom > r.top) {
                return Err("The pads overlap. Select an individual plot.");
            }
            regions.push(Region { left, top, width: right - left, height: bottom - top });
        }
        Ok(regions)
    }
}

pub struct PadChart {
    pub lines: Vec<String>,
    pub y_title: String,
    pub x_title: String,
    pub legend: Vec<String>,
    pub collisions: bool,
    pub omitted_line: bool,
}

struct Axes<'a> {
    x: Axis,
    y: Axis,
    styles: &'a [AxisStyle],
    x_label: &'a str,
    y_label: &'a str,
}

struct PadPlots<'a> {
    axes: Axes<'a>,
    map: Option<(&'a Heatmap, Axis)>,
    layers: Vec<&'a Layer>,
}

const MARKERS: &[u8] = b"*ox^sv0123456789";

impl Pad {
    // A saved canvas can be written before ROOT paints it. Its frame limits can still be 0..1.
    // Fit the axes to the union of all plotted data, including the errors of every graph.
    fn plots(&self) -> Result<PadPlots<'_>, &'static str> {
        let [x, y, z] = self.log;
        let scales = Scales { x, y, z };
        let mut axes: Option<Axes> = None;
        let mut map = None;
        let mut layers = Vec::with_capacity(self.layers.len());
        let mut first_error = None;
        for layer in &self.layers {
            let (limits, styles, x_label, y_label) = match layer {
                Layer::Bars { histogram: h, .. } => (one_axes(h, scales), &h.styles[..], &h.x_label, &h.y_label),
                Layer::Points { graph: g, .. } => (g.axes(scales), &g.styles[..], &g.x_label, &g.y_label),
                Layer::Map { heatmap: h } => {
                    let limits = map_axes(h, scales);
                    if let Ok((_, _, z)) = limits {
                        if map.is_some() { return Err("Multiple maps. Select a plot."); }
                        map = Some((h.as_ref(), z));
                    }
                    (limits.map(|(x, y, _)| (x, y)), &h.styles[..], &h.x_label, &h.y_label)
                }
                Layer::Line { .. } => {
                    layers.push(layer);
                    continue;
                }
            };
            // ROOT can use an empty histogram as a frame. On a log axis, omit it from the plot and the legend.
            let (x, y) = match limits {
                Ok(limits) => limits,
                Err(error) => {
                    first_error.get_or_insert(error);
                    continue;
                }
            };
            layers.push(layer);
            let shared = axes.get_or_insert(Axes { x, y, styles, x_label, y_label });
            // map_grid computes its stride from the map's own Y labels, even if a graph came first.
            if matches!(layer, Layer::Map { .. }) {
                shared.styles = styles;
                shared.x_label = x_label;
                shared.y_label = y_label;
            }
            shared.x.low = shared.x.low.min(x.low);
            shared.x.high = shared.x.high.max(x.high);
            shared.y.low = shared.y.low.min(y.low);
            shared.y.high = shared.y.high.max(y.high);
        }
        let axes = axes.ok_or(first_error.unwrap_or("No plot to preview."))?;
        Ok(PadPlots { axes, map, layers })
    }

    fn legend(layers: &[&Layer], width: usize, markers: &[u8], show_single: bool) -> Result<Vec<String>, &'static str> {
        let names: Vec<_> = layers.iter().filter_map(|layer| match layer {
            Layer::Bars { name, .. } | Layer::Points { name, .. } => Some(name),
            _ => None,
        }).collect();
        if names.len() > markers.len() { return Err("Too many plots to overlay."); }
        if names.len() < 2 && !show_single { return Ok(vec![]); }
        let mut legend: Vec<String> = Vec::new();
        for (name, &marker) in names.into_iter().zip(markers) {
            let label = format!("{} {name}", marker as char);
            if let Some(line) = legend.last_mut().filter(|line| line.width() + 2 + label.width() <= width) {
                line.push_str("  ");
                line.push_str(&label);
            } else {
                legend.push(label);
            }
        }
        Ok(legend)
    }

    pub fn chart(&self, width: usize, height: usize, palette: Palette) -> Result<PadChart, &'static str> {
        let PadPlots { axes, map, layers } = self.plots()?;
        let Axes { x, y, styles, x_label, y_label } = axes;
        // The map already uses '*' for one color level.
        let markers = &MARKERS[usize::from(map.is_some())..];
        let legend = Self::legend(&layers, width, markers, map.is_some() || layers.len() < self.layers.len())?;
        if height < 5 + legend.len() { return Err("Enlarge the terminal."); }
        let titles = height >= 10 + legend.len() && x_label.width() + 3 <= width && y_label.width() + 3 <= width;
        let rows = height - 3 - legend.len() - 2 * usize::from(titles);
        let yr = Ruler::y_axis(y, styles[1], rows);
        let gutter = yr.label_width() + 2;
        let grid = map.map(|(h, z)| map_grid(h, width, rows, (x, y, z), false));
        let strip = grid.as_ref().map_or(0, |g| g.z_ruler.label_width() + 4);
        if width < gutter + 4 + strip { return Err("Enlarge the terminal."); }
        let columns = width - gutter - strip;
        let mut cells = vec![b' '; columns * rows];
        let mut markers = markers.iter().copied();
        let mut omitted_line = false;
        for layer in layers {
            let (glyph, data) = match layer {
                Layer::Bars { histogram, .. } => {
                    let mut data = histogram_cells(histogram, columns, rows, x, y);
                    if !legend.is_empty() { outline(&mut data, columns, y, rows); }
                    (if !legend.is_empty() { markers.next().unwrap() } else { b'#' }, data)
                }
                Layer::Points { graph, .. } => (markers.next().unwrap(), graph_cells(graph, columns, rows, x, y).0),
                Layer::Map { .. } => continue,
                Layer::Line { line } => {
                    omitted_line |= !reference_line(&mut cells, columns, rows, x, y, *line);
                    continue;
                }
            };
            for (target, source) in cells.iter_mut().zip(data) {
                if source == b'*' || source == b'#' {
                    *target = if MARKERS.contains(target) || *target == b'%' { b'%' } else { glyph };
                } else if *target == b' ' {
                    *target = match (map.is_some(), source) { (true, b'-') => b'_', (true, b'+') => b'~', _ => source };
                }
            }
        }
        let mut lines = Vec::with_capacity(rows + 2);
        for (i, data) in cells.chunks_exact(columns).enumerate() {
            let mut line = yr.y_prefix(i, gutter);
            if let (Some(grid), Some((_, z))) = (&grid, map) {
                let levels = &grid.levels[i * columns..(i + 1) * columns];
                line.push_str(&palette.paint_overlay(levels, data));
                let fraction = if z.low == z.high { 0.5 } else { 1. - i as f64 / (rows - 1) as f64 };
                line.push(' ');
                line.push_str(&palette.paint(&[Some(palette_level(fraction)); 2]));
                line.push(grid.z_ruler.marks[i]);
                line.push_str(&grid.z_ruler.labels[i]);
            } else {
                line.push_str(std::str::from_utf8(data).unwrap());
            }
            lines.push(line);
        }
        lines.extend(yr.baseline(x, styles[0], columns, gutter));
        let mut notes = vec![];
        for ((axis, style), letter) in [Some(x), Some(y), map.map(|(_, z)| z)].into_iter().zip(styles).zip("xyz".chars()) {
            let style = if letter == 'z' { style.palette() } else { *style };
            if let Some(note) = axis.and_then(|a| style.tick_note(a, letter)) { notes.push(note); }
        }
        let x_title = if !notes.is_empty() {
            if !titles || notes.join("  ").width() > width { return Err("Select plot for axis scales."); }
            notes.join("  ")
        } else if titles { format!("x  {x_label}") } else { String::new() };
        let y_title = if titles { format!("y  {y_label}") } else { String::new() };
        Ok(PadChart { lines, x_title, y_title, legend, collisions: cells.contains(&b'%'), omitted_line })
    }
}

// With several histograms, draw the visible edge of each bar so a tall bar cannot hide a short one.
fn outline(data: &mut [u8], columns: usize, y: Axis, rows: usize) {
    let base = rows - (y.position(if y.log { y.low } else { 0. }) * rows as f64).round() as usize;
    for col in 0..columns {
        for row in (1..base).rev() {
            if data[(row - 1) * columns + col] == b'#' { data[row * columns + col] = b' '; }
        }
        for row in base..rows - 1 {
            if data[(row + 1) * columns + col] == b'#' { data[row * columns + col] = b' '; }
        }
    }
}

fn reference_line(data: &mut [u8], columns: usize, rows: usize, x: Axis, y: Axis, [x1, y1, x2, y2]: [f64; 4]) -> bool {
    if x1.min(x2) < x.low || x1.max(x2) > x.high || y1.min(y2) < y.low || y1.max(y2) > y.high {
        return false;
    }
    let dx = (x.position(x2) - x.position(x1)) * columns as f64;
    let dy = (y.position(y2) - y.position(y1)) * rows as f64;
    let steps = dx.abs().max(dy.abs()).ceil().max(1.) as usize;
    let glyph = if dx.abs() < 0.5 { b'|' } else if dy.abs() < 0.5 { b'-' } else if dx * dy > 0. { b'/' } else { b'\\' };
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let col = ((x.position(x1) * columns as f64 + t * dx).round() as usize).saturating_sub(1).min(columns - 1);
        let row = rows.saturating_sub((y.position(y1) * rows as f64 + t * dy).round() as usize).min(rows - 1);
        let cell = &mut data[row * columns + col];
        if *cell == b' ' { *cell = glyph; }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(layers: Vec<Layer>) -> Pad {
        Pad { name: "test".into(), bounds: [0., 0., 1., 1.], log: [false; 3], layers, omitted: vec![] }
    }

    #[test]
    fn empty_layers_do_not_hide_other_plots_on_log_axes() {
        let bars = |v| Layer::Bars {
            name: "bars".into(), histogram: Box::new(Histogram { edges: vec![1., 2.], values: vec![v], ..Default::default() }),
        };
        let points = |v| Layer::Points {
            name: "scan".into(), graph: Box::new(Graph { x: vec![1.5], y: vec![v], ..Default::default() }),
        };
        for mask in 0u32..16 {
            let value = |bit| if mask & bit != 0 { 5. } else { -1. };
            let mut p = pad(vec![bars(value(1)), points(value(2)), bars(value(4)), points(value(8))]);
            p.log[1] = true;
            let result = p.chart(60, 20, Palette::Mono);
            if mask == 0 {
                assert_eq!(result.err(), Some("Log Y needs positive bins."));
            } else {
                let chart = result.unwrap();
                assert_eq!(chart.legend.join(" ").split_whitespace().count(), 2 * mask.count_ones() as usize, "layers {mask:04b}");
            }
        }

        // ROOT can save an empty histogram for the frame. Hidden layers must not use up the available markers.
        let mut p = pad((0..MARKERS.len()).map(|_| bars(0.)).collect());
        p.log[1] = true;
        p.layers.push(points(5.));
        let chart = p.chart(60, 20, Palette::Mono).unwrap();
        assert_eq!(chart.legend, ["* scan"]);
        assert_eq!(chart.lines.concat().matches('*').count(), 1);
    }

    #[test]
    fn log_z_ignores_only_maps_without_positive_bins() {
        let map = |v| Layer::Map { heatmap: Box::new(Heatmap {
            x_edges: vec![0., 1.], y_edges: vec![0., 1.], values: vec![v], ..Default::default()
        }) };
        let mut p = pad(vec![map(-1.)]);
        p.log[2] = true;
        assert_eq!(p.chart(60, 20, Palette::Mono).err(), Some("Log Z needs positive bins."));
        p.layers.push(map(1.));
        p.layers.push(map(0.));
        assert!(p.chart(60, 20, Palette::Mono).is_ok());
        p.layers.push(map(2.));
        assert_eq!(p.chart(60, 20, Palette::Mono).err(), Some("Multiple maps. Select a plot."));
    }

    #[test]
    fn map_and_graph_keep_the_same_grid_with_different_tick_styles() {
        let mut graph = Graph { x: vec![2.], y: vec![500.], ..Default::default() };
        graph.styles[1].divisions = 0;
        let map = Heatmap { x_edges: vec![0., 1., 3.], y_edges: vec![0., 200., 1000.], values: vec![0., 1., 2., 3.], ..Default::default() };
        let pad = pad(vec![
            Layer::Points { name: "data".into(), graph: Box::new(graph) },
            Layer::Map { heatmap: Box::new(map) },
            Layer::Line { line: [0., 0., 5., 1.] },
        ]);
        for width in 20..60 {
            let chart = pad.chart(width, 17, Palette::Mono).unwrap();
            assert!(chart.lines.iter().all(|line| line.len() <= width));
            assert_eq!(chart.legend, ["o data"]);
            assert_eq!(chart.lines.concat().matches('o').count(), 1);
            assert!(chart.omitted_line);
        }
    }

    #[test]
    fn histogram_overlays_show_both_signs_and_shared_cells() {
        let bars = |name: &str, values| Layer::Bars {
            name: name.into(), histogram: Box::new(Histogram { edges: vec![0., 1., 2., 3.], values, ..Default::default() }),
        };
        let pad = pad(vec![bars("A", vec![1., -2., 3.]), bars("B", vec![4., -1., 3.])]);
        let chart = pad.chart(44, 23, Palette::Mono).unwrap();
        assert!(chart.collisions);
        let rows = &chart.lines[..chart.lines.len() - 2];
        let row = |ch| rows.iter().position(|line| line.contains(ch)).unwrap();
        assert!(row('o') < row('%') && row('%') < row('*'));
        assert!(rows.iter().rposition(|l| l.contains('*')) > rows.iter().rposition(|l| l.contains('o')));
    }
}
