use crate::browser::Scales;
use crate::plot::Axis;
use crate::ticks::{ruler, Ruler};
use crate::reader::Heatmap;
use crossterm::style::{Color, ResetColor, SetBackgroundColor, SetForegroundColor};
use std::{env, fmt::Write, process::Command};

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
    pub width: usize,
    pub levels: Vec<Option<u8>>,
    pub filled: Vec<bool>,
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
    let (x, y, z) = map_axes(map, scales)?;
    Ok(map_grid(map, width, height, x, y, z))
}

pub fn map_grid(map: &Heatmap, width: usize, height: usize, x: Axis, y: Axis, z: Axis) -> MapGrid {
    let y_ruler = Ruler::y_axis(y, map.styles[1], height);
    let z_ruler = ruler(z, map.styles[2].palette(), height, false);
    let gutter = y_ruler.label_width() + 2;
    let palette_width = z_ruler.label_width() + 4;
    let width = width.saturating_sub(gutter + palette_width).max(1);
    let xs: Vec<_> = map.x_edges.windows(2).map(|e| x.span(e[0], e[1], width)).collect();
    let ys: Vec<_> = map.y_edges.windows(2).map(|e| y.span(e[0], e[1], height)).collect();
    let mut peaks = vec![None::<f64>; height * width];
    let mut filled = vec![false; height * width];
    let signed = !z.log && map.values.iter().any(|&v| v < 0.0);
    let mut zeros = map.occupied_zeros.iter().copied().peekable();
    for (iy, yr) in ys.iter().enumerate().filter(|(_, r)| !r.is_empty()) {
        for (ix, xr) in xs.iter().enumerate().filter(|(_, r)| !r.is_empty()) {
            let index = iy * xs.len() + ix;
            let v = map.values[index];
            if z.log && v <= 0.0 { continue; }
            let has_data = v != 0.0 || {
                // Both the visible bin indices and the stored zero-bin indices increase.
                while zeros.next_if(|&zero| zero < index).is_some() {}
                zeros.next_if_eq(&index).is_some()
            };
            if !has_data && !signed { continue; }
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
    MapGrid { y_ruler, z_ruler, gutter, width, levels, filled }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            occupied_zeros: vec![], zero_errors: vec![], styles: Default::default(), stats: [None; 2],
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
        assert!(log.levels[4 * log.width].is_none() && log.levels[5 * log.width].is_some());
        let (_, _, z) = map_axes(&map, scales).unwrap();
        assert_eq!((z.low, z.high), (1., 100.));
        let half = log.width / 2;
        assert_eq!(log.levels[..log.width], [vec![None; half], vec![Some(7); log.width - half]].concat());
        assert_eq!(log.levels[9 * log.width..], [vec![Some(0); log.width - half], vec![None; half]].concat());
        assert!((z.at(0.5) - 10.).abs() < 1e-12);
        map.values.fill(0.0);
        map.occupied_zeros = vec![0];
        let empty = grid(&map, 25, 10, Scales::default()).unwrap();
        assert!(empty.levels[9 * empty.width].is_some() && empty.levels[0].is_none());
        assert!(empty.filled[9 * empty.width] && !empty.filled[0]);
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
