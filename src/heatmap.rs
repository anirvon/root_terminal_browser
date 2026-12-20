use crate::browser::Scales;
use crate::live::Band;
use crate::plot::Axis;
use crate::projection::Direction;
use crate::ticks::{ruler, Ruler};
use crate::reader::Heatmap;
use crossterm::style::{Color, ResetColor, SetBackgroundColor, SetForegroundColor};
use std::{env, fmt::Write, ops::Range, process::Command};

const GLYPHS: &[u8; 8] = b".:-=+*#@";
// Eight equally spaced samples of Cividis, from low to high luminance. See THIRD_PARTY_NOTICES.md.
const CIVIDIS: [[u8; 3]; 8] = [
    [0, 34, 78], [33, 59, 110], [76, 85, 108], [108, 110, 114],
    [142, 137, 120], [177, 165, 112], [217, 197, 92], [254, 232, 56],
];
const INDEXED: [u8; 8] = [17, 23, 240, 242, 102, 143, 185, 221];

pub fn palette_level(fraction: f64) -> u8 {
    // ROOT's COLZ painter adds 0.01 to the contour index before truncation.
    ((fraction * CIVIDIS.len() as f64 + 0.01) as u8).min((CIVIDIS.len() - 1) as u8)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Palette { Mono, Basic, Indexed, Rgb }

impl Palette {
    pub fn detect() -> Self {
        let term = env::var("TERM").unwrap_or_default();
        if term == "dumb" || env::var_os("NO_COLOR").is_some_and(|s| !s.is_empty()) {
            return Self::Mono;
        }
        if matches!(env::var("COLORTERM").as_deref(), Ok("truecolor" | "24bit")) || term.ends_with("-direct") {
            return Self::Rgb;
        }
        if term.contains("256color") { return Self::Indexed; }
        let colors = Command::new("tput").arg("colors").output().ok().filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok()).and_then(|s| s.trim().parse::<i32>().ok()).unwrap_or(0);
        match colors { 16777216.. => Self::Rgb, 256.. => Self::Indexed, 8.. => Self::Basic, _ => Self::Mono }
    }

    // Highlight the selected cells without changing the glyphs that encode their contents.
    pub fn highlight(self, cells: &[Option<u8>]) -> String {
        let mut text = String::new();
        let mut previous = None;
        for &cell in cells {
            if previous != Some(cell) {
                match self {
                    Self::Rgb => {
                        // Blend the color scale with the selection so a wide band still shows relative intensity.
                        let [r, g, b] = cell.map_or([63, 186, 204], |level| {
                            let [r, g, b] = CIVIDIS[level as usize];
                            [r / 2 + 44, g / 2 + 110, b / 2 + 118]
                        });
                        write!(text, "\x1b[38;2;8;27;38;48;2;{r};{g};{b}m").unwrap();
                    }
                    Self::Indexed => text.push_str("\x1b[38;5;16;48;5;80m"),
                    Self::Basic => text.push_str("\x1b[30;47m"),
                    Self::Mono => text.push_str("\x1b[7m"),
                }
                previous = Some(cell);
            }
            text.push(cell.map_or(' ', |v| GLYPHS[v as usize] as char));
        }
        text.push_str("\x1b[0m");
        text
    }

    // Only palette indices and fixed glyphs enter this string. File labels use the screen's text path.
    pub fn paint(self, cells: &[Option<u8>]) -> String {
        let mut text = String::new();
        let mut previous = None;
        for &cell in cells {
            if self != Self::Mono && cell != previous {
                if let Some(level) = cell {
                    let i = usize::from(level);
                    if self == Self::Basic {
                        let (fg, bg) = match i { 0..=2 => (37, 44), 3..=5 => (30, 46), _ => (30, 43) };
                        write!(text, "\x1b[{fg};{bg}m").unwrap();
                    } else {
                        let [r, g, b] = CIVIDIS[i];
                        let bg = if self == Self::Rgb { Color::Rgb { r, g, b } } else { Color::AnsiValue(INDEXED[i]) };
                        write!(text, "{}", SetBackgroundColor(bg)).unwrap();
                        if previous.map(|level| level < 4) != Some(i < 4) {
                            let fg = if i < 4 { Color::White } else { Color::Black };
                            write!(text, "{}", SetForegroundColor(fg)).unwrap();
                        }
                    }
                } else {
                    write!(text, "{ResetColor}").unwrap();
                }
            }
            text.push(cell.map_or(' ', |v| GLYPHS[v as usize] as char));
            previous = cell;
        }
        if self != Self::Mono && previous.is_some() { write!(text, "{ResetColor}").unwrap(); }
        text
    }
}

pub struct MapGrid {
    pub y_ruler: Ruler,
    pub z_ruler: Ruler,
    pub gutter: usize,
    pub x: MapAxis,
    pub y: MapAxis,
    pub levels: Vec<Option<u8>>,
    pub filled: Vec<bool>,
}

#[derive(Clone, Copy)]
pub struct MapAxis {
    scale: Axis,
    pub cells: usize,
    uniform: bool,
}

impl MapAxis {
    fn new(scale: Axis, edges: &[f64], cells: usize, fit: bool) -> Self {
        let bins = edges.len() - 1;
        let uniform = !scale.log && edges.iter().enumerate().all(|(i, &v)| (scale.position(v) * bins as f64 - i as f64).abs() < 1e-8);
        // When space permits, give each equal bin a whole number of terminal cells.
        let cells = if fit && uniform && bins <= cells { cells / bins * bins } else { cells };
        Self { scale, cells, uniform }
    }

    pub fn bin_at(self, edges: &[f64], cell: usize) -> usize {
        edges[1..].partition_point(|&v| self.scale.boundary(v, self.cells) <= cell).min(edges.len() - 2)
    }

    fn band(self, edges: &[f64], bins: Range<usize>) -> Range<usize> {
        if !self.uniform { return self.scale.span(edges[bins.start], edges[bins.end], self.cells); }
        // Round the physical width once. Rounding both ends separately makes a moving strip flicker.
        let total = edges.len() - 1;
        let width = ((bins.len() * self.cells + total / 2) / total).max(1);
        let start = self.scale.span(edges[bins.start], edges[bins.start + 1], self.cells).start.min(self.cells - width);
        start..start + width
    }
}

pub struct MapBand {
    pub left: usize,
    pub top: usize,
    pub width: usize,
    pub levels: Vec<Option<u8>>,
}

pub fn stats_corner(filled: &[bool], stride: usize, width: usize, height: usize) -> (usize, usize) {
    let right = stride - width;
    let bottom = filled.len() / stride - height;
    // min_by_key keeps the first corner in a tie.
    [(right, 0), (0, 0), (0, bottom), (right, bottom)].into_iter().min_by_key(|&(x, y)| {
        filled[y * stride..(y + height) * stride].chunks_exact(stride).map(|row| row[x..x + width].iter().filter(|&&cell| cell).count()).sum::<usize>()
    }).unwrap()
}

pub fn map_axes(map: &Heatmap, scales: Scales) -> Result<(Axis, Axis, Axis), &'static str> {
    let x = Axis::edges(&map.x_edges, scales.x).ok_or("Log X needs a positive range.")?;
    let y = Axis::edges(&map.y_edges, scales.y).ok_or("Log Y needs a positive range.")?;
    let first_x = map.x_edges[1..].partition_point(|v| *v <= x.low);
    let first_y = map.y_edges[1..].partition_point(|v| *v <= y.low);
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    for row in map.values.chunks_exact(map.x_edges.len() - 1).skip(first_y) {
        for &v in &row[first_x..] {
            if !scales.z || v > 0.0 { low = low.min(v); high = high.max(v); }
        }
    }
    if low > high { return Err("Log Z needs positive bins."); }
    Ok((x, y, Axis { low, high, log: scales.z }))
}

#[cfg(test)]
fn grid(map: &Heatmap, width: usize, height: usize, scales: Scales) -> Result<MapGrid, &'static str> {
    Ok(map_grid(map, width, height, map_axes(map, scales)?, false))
}

pub fn map_grid(map: &Heatmap, width: usize, height: usize, (x, y, z): (Axis, Axis, Axis), fit: bool) -> MapGrid {
    let y = MapAxis::new(y, &map.y_edges, height, fit);
    let y_ruler = Ruler::y_axis(y.scale, map.styles[1], y.cells);
    let z_ruler = ruler(z, map.styles[2].palette(), y.cells, false);
    let gutter = y_ruler.label_width() + 2;
    let palette_width = z_ruler.label_width() + 4;
    let width = width.saturating_sub(gutter + palette_width).max(1);
    let x = MapAxis::new(x, &map.x_edges, width, fit);
    let xs = BinSpans::new(x, &map.x_edges, None);
    let ys = BinSpans::new(y, &map.y_edges, None);
    let signed = !z.log && map.values.iter().any(|&v| v < 0.0);
    let (levels, filled) = raster(map, &xs, &ys, z, signed);
    MapGrid { y_ruler, z_ruler, gutter, x, y, levels, filled }
}

struct BinSpans {
    first: usize,
    cells: Range<usize>,
    spans: Vec<Range<usize>>,
}

impl BinSpans {
    fn new(axis: MapAxis, edges: &[f64], selection: Option<Range<usize>>) -> Self {
        let cells = selection.clone().map_or(0..axis.cells, |bins| axis.band(edges, bins));
        let bins = selection.unwrap_or(0..edges.len() - 1);
        let spans = edges[bins.start..=bins.end].windows(2).map(|e| {
            let span = axis.scale.span(e[0], e[1], axis.cells);
            if span.is_empty() { return 0..0; }
            // Compress a boundary bin into the nearest cell of the strip instead of dropping it.
            let start = span.start.clamp(cells.start, cells.end - 1) - cells.start;
            let end = span.end.clamp(cells.start + 1, cells.end) - cells.start;
            start..end
        }).collect();
        Self { first: bins.start, cells, spans }
    }
}

// A cached map cell can contain a peak from outside the selected bins. Repaint only the strip from the original data.
pub fn map_band(map: &Heatmap, band: Band, x: MapAxis, y: MapAxis, z: Axis) -> MapBand {
    let bins = band.first..band.end(map);
    let xs = BinSpans::new(x, &map.x_edges, (band.direction == Direction::Y).then_some(bins.clone()));
    let ys = BinSpans::new(y, &map.y_edges, (band.direction == Direction::X).then_some(bins));
    let (levels, _) = raster(map, &xs, &ys, z, false);
    MapBand { left: xs.cells.start, top: y.cells - ys.cells.end, width: xs.cells.len(), levels }
}

fn raster(map: &Heatmap, xs: &BinSpans, ys: &BinSpans, z: Axis, show_zeros: bool) -> (Vec<Option<u8>>, Vec<bool>) {
    let (width, height) = (xs.cells.len(), ys.cells.len());
    let mut peaks = vec![None::<f64>; height * width];
    let mut filled = vec![false; height * width];
    let stride = map.x_edges.len() - 1;
    let first = ys.first * stride + xs.first;
    let mut zeros = map.occupied_zeros[map.occupied_zeros.partition_point(|&i| i < first)..].iter().copied().peekable();
    for (iy, yr) in ys.spans.iter().enumerate().filter(|(_, r)| !r.is_empty()) {
        for (ix, xr) in xs.spans.iter().enumerate().filter(|(_, r)| !r.is_empty()) {
            let index = (ys.first + iy) * stride + xs.first + ix;
            let v = map.values[index];
            if z.log && v <= 0.0 { continue; }
            let has_data = v != 0.0 || {
                // Both the visible bin indices and the stored zero-bin indices increase.
                while zeros.next_if(|&zero| zero < index).is_some() {}
                zeros.next_if_eq(&index).is_some()
            };
            if !has_data && !show_zeros { continue; }
            for row in height - yr.end..height - yr.start {
                let cells = row * width + xr.start..row * width + xr.end;
                if has_data { filled[cells.clone()].fill(true); }
                for peak in &mut peaks[cells] {
                    *peak = Some(peak.map_or(v, |old| old.max(v)));
                }
            }
        }
    }
    let levels = peaks.into_iter().map(|value| value.map(|v| palette_level(z.position(v)))).collect();
    (levels, filled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regular_bands_have_constant_thickness_and_follow_the_pointer() {
        let edges: Vec<_> = (0..=40).map(|i| 1.0 + i as f64 * 0.2).collect();
        let axis = Axis::edges(&edges, false).unwrap();
        for size in [1, 11, 20, 39, 40, 52, 83, 120] {
            let grid = MapAxis::new(axis, &edges, size, true);
            if size >= 40 { assert_eq!(grid.cells % 40, 0); }
            for width in 1..=40 {
                let expected = (width * grid.cells + 20) / 40;
                for first in 0..=40 - width {
                    let band = grid.band(&edges, first..first + width);
                    assert_eq!(band.len(), expected.max(1));
                    if size >= 40 { assert_eq!(band.start, first * grid.cells / 40); }
                }
            }
            for cell in 0..grid.cells {
                let first = grid.bin_at(&edges, cell);
                assert!(grid.band(&edges, first..first + 1).contains(&cell));
            }
        }
    }

    #[test]
    fn compressed_band_excludes_neighbors_but_keeps_selected_weighted_zeros() {
        let mut map = Heatmap {
            x_edges: vec![0., 1., 2.], y_edges: vec![0., 1., 2., 3., 4.],
            values: vec![0., 0., 9., 0., 0., -4., 0., 0.], ..Heatmap::default()
        };
        let axes = map_axes(&map, Scales::default()).unwrap();
        let view = map_grid(&map, 25, 2, axes, true);
        let empty = Band { direction: Direction::X, first: 0, width: 1 };
        let strip = map_band(&map, empty, view.x, view.y, axes.2);
        assert!(strip.levels.iter().all(Option::is_none));
        let next = map_band(&map, Band { first: 1, ..empty }, view.x, view.y, axes.2);
        assert_eq!(strip.top, next.top);
        assert_eq!(next.levels[0], Some(7));
        map.occupied_zeros = vec![1];
        let weighted = map_band(&map, empty, view.x, view.y, axes.2);
        assert!(weighted.levels[0].is_none() && weighted.levels.last().unwrap().is_some());
    }

    #[test]
    fn contour_boundaries_match_root_and_include_the_upper_endpoint() {
        for (fraction, level) in [(0.0, 0), (0.10, 0), (0.123, 0), (0.1249, 1), (0.125, 1), (0.50, 4), (0.872, 6), (0.875, 7), (1.0, 7)] {
            assert_eq!(palette_level(fraction), level);
        }
    }

    #[test]
    fn statistics_choose_least_covered_corner_in_counterclockwise_order() {
        let mut filled = vec![false; 12 * 8];
        for (x, y) in [(9, 0), (0, 0), (0, 6), (9, 6)] {
            assert_eq!(stats_corner(&filled, 12, 3, 2), (x, y));
            filled[y * 12 + x] = true;
        }
        assert_eq!(stats_corner(&filled, 12, 3, 2), (9, 0));
        filled[10] = true;
        assert_eq!(stats_corner(&filled, 12, 3, 2), (0, 0));
    }

    #[test]
    fn colz_uses_physical_edges_signed_contents_and_an_ordered_legend() {
        let mut map = Heatmap {
            title: String::new(), x_label: String::new(), y_label: String::new(), z_label: String::new(),
            x_edges: vec![1., 10., 100.], y_edges: vec![1., 10., 100.], values: vec![1., 0., -2., 100.], entries: 99.,
            ..Heatmap::default()
        };
        let linear = grid(&map, 25, 10, Scales::default()).unwrap();
        let (_, _, z) = map_axes(&map, Scales::default()).unwrap();
        assert_eq!((z.low, z.high), (-2., 100.));
        assert_eq!(linear.levels[0], Some(0));
        assert_eq!(linear.levels[4], Some(7));
        let scales = Scales { x: true, y: true, z: true };
        let log = grid(&map, 25, 10, scales).unwrap();
        // The decade at 10 is the edge between the upper and lower five rows.
        assert_eq!(log.y_ruler.labels[5], "10");
        assert_eq!(log.y_ruler.marks[5], '+');
        assert_eq!(log.y_ruler.labels[10], "1");
        assert!(log.levels[4 * log.x.cells].is_none() && log.levels[5 * log.x.cells].is_some());
        let (_, _, z) = map_axes(&map, scales).unwrap();
        assert_eq!((z.low, z.high), (1., 100.));
        // Both rows must use the same boundary, even for an odd number of columns.
        let half = log.x.cells / 2;
        assert_eq!(log.levels[..log.x.cells], [vec![None; half], vec![Some(7); log.x.cells - half]].concat());
        assert_eq!(log.levels[9 * log.x.cells..], [vec![Some(0); half], vec![None; log.x.cells - half]].concat());
        assert!((z.at(0.5) - 10.).abs() < 1e-12);
        map.values.fill(0.0);
        map.occupied_zeros = vec![0];
        let empty = grid(&map, 25, 10, Scales::default()).unwrap();
        assert!(empty.levels[9 * empty.x.cells].is_some() && empty.levels[0].is_none());
        assert!(empty.filled[9 * empty.x.cells] && !empty.filled[0]);
        assert!(grid(&map, 25, 10, scales).is_err());
        map.values[0] = -1.;
        let signed = grid(&map, 25, 10, Scales::default()).unwrap();
        assert!(signed.levels[4].is_some() && !signed.filled[4]);
        let levels: Vec<_> = (0..8).map(Some).collect();
        assert_eq!(Palette::Mono.paint(&levels), ".:-=+*#@");
        for palette in [Palette::Basic, Palette::Indexed, Palette::Rgb] {
            assert!(palette.paint(&levels).contains('\x1b'));
        }
    }
}
