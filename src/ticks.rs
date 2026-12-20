use root_axis::{tick, ticks, Axis, Tick};
pub use root_axis::AxisStyle;

pub struct Ruler {
    pub marks: Vec<char>,
    pub labels: Vec<String>,
}

impl Ruler {
    pub fn label_width(&self) -> usize { self.labels.iter().map(String::len).max().unwrap_or(0) }

    pub fn y_axis(axis: Axis, style: AxisStyle, rows: usize) -> Self {
        // N data rows have N + 1 boundaries. The lowest boundary lies on the X axis.
        ruler(axis, style, rows + 1, false)
    }

    pub fn y_prefix(&self, row: usize, gutter: usize) -> String {
        let mark = match self.marks[row] { ' ' => '|', tick => tick };
        format!("{:>w$} {mark}", self.labels[row], w = gutter - 2)
    }

    pub fn baseline(&self, x: Axis, style: AxisStyle, columns: usize, gutter: usize) -> [String; 2] {
        let (mut marks, labels) = horizontal(x, style, columns + 1);
        marks.replace_range(..1, "+");
        let y_label = self.labels.last().unwrap();
        [format!("{y_label:>w$} {marks}", w = gutter - 2), format!("{:w$}{labels}", "", w = gutter - 1)]
    }
}

// Horizontal labels occupy several columns. Each vertical label fits on a single row.
fn thin_horizontal_labels(ticks: &mut [Tick], axis: Axis, cells: usize) {
    let mut majors: Vec<_> = ticks.iter_mut().filter(|t| t.level == 0 && t.label.is_some()).collect();
    if majors.len() < 3 { return; }
    let mut spans = Vec::with_capacity(majors.len());
    for t in &majors {
        let width = t.label.as_ref().unwrap().len();
        if width > cells { return; }
        let cell = (axis.position(t.value) * (cells - 1) as f64).round() as usize;
        let start = cell.saturating_sub(width / 2).min(cells - width);
        spans.push(start..start + width);
    }
    let mut stride = 1;
    let mut decade = 1;
    loop {
        let mut next_free = 0;
        if spans.iter().step_by(stride).all(|span| {
            let fits = span.start >= next_free;
            next_free = span.end + 1;
            fits
        }) { break; }
        stride = if stride == decade { 2 * decade } else if stride == 2 * decade { 5 * decade } else { decade *= 10; decade };
    }
    // A regular stride can skip every label except the first, even when both ends fit.
    if stride >= majors.len() && spans[0].end < spans.last().unwrap().start { stride = majors.len() - 1; }
    for (i, t) in majors.iter_mut().enumerate() {
        if i % stride != 0 { t.label = None; }
    }
}

// Resolve cell collisions in favor of major ticks. Keep the full numeric
// tick list for export, where the available pixel resolution is higher.
pub fn ruler(axis: Axis, style: AxisStyle, cells: usize, horizontal: bool) -> Ruler {
    let mut marks = vec![' '; cells];
    let mut labels = vec![String::new(); cells];
    let mut occupied = vec![false; cells];
    let mut candidates = ticks(axis, style);
    if horizontal && !axis.log { thin_horizontal_labels(&mut candidates, axis, cells); }
    let short = axis.short_log_range();
    let priority = |t: &Tick| {
        let position = axis.position(t.value) * cells.saturating_sub(1) as f64;
        (t.level, t.value != axis.low && t.value != axis.high, ((position - position.round()).abs() * 1e6) as usize)
    };
    candidates.sort_by_key(priority);
    for t in candidates {
        let mut cell = (axis.position(t.value) * cells.saturating_sub(1) as f64).round() as usize;
        if !horizontal { cell = cells - 1 - cell; }
        if marks[cell] == ' ' { marks[cell] = ['+', ':', '.'][t.level as usize]; }
        if let Some(mut text) = t.label {
            if !horizontal && text.len() > 10 {
                // Compact the formatted number without rounding distinct ticks to the same three decimals.
                if let Ok(value) = text.parse::<f64>() {
                    let compact = format!("{value:e}");
                    if compact.len() < text.len() { text = compact; }
                }
            }
            let width = if horizontal { text.len() } else { 1 };
            if width > cells { continue; }
            let start = cell.saturating_sub(width / 2).min(cells - width);
            let end = start + width;
            if occupied[start..end].iter().any(|&set| set) { continue; }
            let gap = usize::from(horizontal);
            occupied[start.saturating_sub(gap)..(end + gap).min(cells)].fill(true);
            labels[start] = text;
            if short { marks[cell] = '+'; }
        }
    }
    // A partial log decade can have no labeled ROOT tick. Annotate its bounds
    // in the terminal while leaving the tick positions intact.
    if style.divisions != 0 && labels.iter().all(String::is_empty) {
        for t in [0.0, 1.0] {
            let text = tick((axis.at(t) - axis.offset()) / 10f64.powi(style.exponent(axis)));
            if horizontal && text.len() > cells { continue; }
            let pos = if horizontal { if t == 0.0 { 0 } else { cells - text.len() } } else if t == 0.0 { cells - 1 } else { 0 };
            if horizontal && t == 1.0 && !labels[0].is_empty() && pos <= labels[0].len() { continue; }
            labels[pos] = text;
        }
    }
    Ruler { marks, labels }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crowded_linear_labels_keep_a_regular_stride() {
        let axis = Axis { low: 3., high: 7., log: false };
        let style = AxisStyle { divisions: -8, ..Default::default() };
        let (marks, labels) = horizontal(axis, style, 18);
        assert_eq!(labels.split_whitespace().collect::<Vec<_>>(), ["3", "4", "5", "6", "7"]);
        assert_eq!(marks.matches('+').count(), 9);
        let (_, labels) = horizontal(Axis { low: 0.1, high: 0.9, log: false }, AxisStyle::default(), 8);
        assert_eq!(labels.split_whitespace().collect::<Vec<_>>(), ["0.1", "0.9"]);
        let (_, labels) = horizontal(Axis { low: 100., high: 200., log: false }, AxisStyle { divisions: 100, ..style }, 6);
        assert_eq!(labels.trim(), "100");
    }

    #[test]
    fn compact_vertical_labels_keep_distinct_tick_values() {
        let axis = Axis { low: 1e-8, high: 1.002e-8, log: false };
        let style = AxisStyle { plain_log: true, ..Default::default() };
        let vertical = ruler(axis, style, 30, false);
        let labels: Vec<f64> = vertical.labels.iter().filter(|s| !s.is_empty()).map(|s| s.parse().unwrap()).collect();
        assert_eq!(labels.len(), 11);
        assert!(labels.windows(2).all(|pair| pair[0] > pair[1]));
    }

    #[test]
    fn labels_mark_their_log_positions_on_a_short_axis() {
        let axis = Axis { low: 1., high: 9., log: true };
        let style = AxisStyle::default();
        let (marks, labels) = horizontal(axis, style, 145);
        assert_eq!(labels.split_whitespace().collect::<String>(), "123456789");
        for value in 1..=9 {
            let column = (f64::from(value).ln() / 9.0f64.ln() * 144.0).round() as usize;
            assert_eq!(marks.as_bytes()[column], b'+');
            assert_eq!(labels.as_bytes()[column], b'0' + value);
        }
        let vertical = ruler(axis, style, 30, false);
        assert_eq!(vertical.labels[0], "9");
        assert_eq!(vertical.labels[29], "1");
        let (compact, labels) = horizontal(axis, style, 8);
        assert_eq!(labels.split_whitespace().next(), Some("1"));
        assert_eq!(labels.split_whitespace().last(), Some("9"));
        assert!(compact.contains(':'));
        let fractional = Axis { low: 2.2, high: 2.8, log: true };
        let (marks, labels) = horizontal(fractional, style, 32);
        assert_eq!(labels.split_whitespace().collect::<Vec<_>>(), ["2.2", "2.8"]);
        assert!(marks.starts_with('+') && marks.ends_with('+'));
        let (_, labels) = horizontal(Axis { low: 0.1, high: 0.3, log: true }, style, 48);
        assert_eq!(labels.split_whitespace().collect::<Vec<_>>(), ["0.1", "0.2", "0.3"]);
    }
}

pub fn horizontal(axis: Axis, style: AxisStyle, cells: usize) -> (String, String) {
    let r = ruler(axis, style, cells, true);
    let marks = r.marks.iter().map(|c| if *c == ' ' { '-' } else { *c }).collect();
    let mut labels = vec![b' '; cells];
    for (i, text) in r.labels.iter().enumerate() { labels[i..i + text.len()].copy_from_slice(text.as_bytes()); }
    (marks, String::from_utf8(labels).unwrap())
}
