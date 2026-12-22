use crate::browser::{entry_count, Browser, Scales, StatsBox, View};
use crate::export::{Frame, PngAspect, SaveMode};
use crate::graph::graph_chart;
use crate::heatmap::{map_axes, map_band, map_grid, palette_level, stats_corner, MapAxis, Palette};
use crate::live::{Band, Operation};
use crate::projection::Direction;
use crate::plot::{chart, Axis};
use crate::ticks::{ruler, AxisStyle, Ruler};
use crate::reader::Kind;
use crate::viewport::Viewport;
use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{DisableMouseCapture, EnableMouseCapture, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use crossterm::style::{Attribute, Print, SetAttribute};
use crossterm::terminal::{self, BeginSynchronizedUpdate, Clear, ClearType, EndSynchronizedUpdate, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{execute, queue};
use std::io::{self, Write};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub struct Screen {
    out: Vec<u8>,
    palette: Palette,
    plot_bounds: Option<[usize; 4]>,
    aspect: Option<f64>,
    cell_aspect: f64,
    plot_cache: Option<CachedPlot>,
    map_area: Option<MapArea>,
    pub viewport: Viewport,
    terminal_size: Option<(u16, u16)>,
    focus: Option<(Focus, usize, usize)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Focus { Object(usize), Info, Prompt, Notice }

#[derive(PartialEq)]
struct PlotKey {
    revision: u64,
    scales: Scales,
    right: usize,
    width: usize,
    height: usize,
    per_row: Option<f64>,
}

struct CachedPlot {
    key: PlotKey,
    body: Vec<u8>,
    statistics: Vec<u8>,
}

struct MapArea {
    left: usize,
    top: usize,
    x: MapAxis,
    y: MapAxis,
    z: Axis,
}

static TERMINAL_ACTIVE: AtomicBool = AtomicBool::new(false);
static MOUSE_CAPTURED: AtomicBool = AtomicBool::new(false);

// Measure names in terminal cells. Replace control characters from file metadata before printing.
fn fit(text: &str, width: usize) -> String {
    let mut used = 0;
    let mut result = String::new();
    for ch in text.chars() {
        let ch = if ch.is_control() { ' ' } else { ch };
        let cells = ch.width().unwrap_or(0);
        if used + cells > width {
            break;
        }
        result.push(ch);
        used += cells;
    }
    result
}

// A clipped number can look like a different measurement. Shorten the labels before dropping a line.
fn summary(width: usize, fields: &[(&str, String)]) -> String {
    for (separator, compact) in [("   ", false), (" ", false), (" ", true)] {
        let mut line = String::new();
        for (label, value) in fields {
            if !line.is_empty() { line.push_str(separator); }
            let label = match (*label, compact) {
                ("Underflow", true) => "UF",
                ("Overflow", true) => "OF",
                ("Non-finite", true) => "NF",
                ("Visible", true) => "Vis",
                (label, _) => label,
            };
            if matches!(label, "bins" | "points") {
                let unit = if value == "1" { label.trim_end_matches('s') } else { label };
                line.push_str(&format!("{value} {unit}"));
            } else {
                line.push_str(&format!("{label} {value}"));
            }
        }
        if line.len() <= width { return line; }
    }
    "Widen for counts".into()
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut used = 0;
    for ch in text.chars() {
        let ch = if ch.is_control() { ' ' } else { ch };
        let cells = ch.width().unwrap_or(0);
        if used + cells > width { lines.push(String::new()); used = 0; }
        lines.last_mut().unwrap().push(ch);
        used += cells;
    }
    lines
}

// Keep the end of a long path, including its extension. Measure the visible suffix in terminal cells.
fn fit_path(text: &str, width: usize) -> String {
    let mut cells = 0;
    let mut suffix = text.len();
    for (i, ch) in text.char_indices().rev() {
        cells += if ch.is_control() { 1 } else { ch.width().unwrap_or(0) };
        if cells <= width.saturating_sub(3) { suffix = i; }
        if cells > width {
            return format!("{}{}", ".".repeat(3.min(width)), &text[suffix..]);
        }
    }
    text.into()
}

struct PlotTitles {
    lines: Vec<Vec<String>>,
    notes: Vec<String>,
    top: usize,
    rows: usize,
}

fn tick_notes(axes: &[Axis], styles: &[AxisStyle]) -> Vec<String> {
    axes.iter().zip(styles).zip("xyz".chars()).filter_map(|((&axis, &style), letter)| {
        let style = if letter == 'z' { style.palette() } else { style };
        style.tick_note(axis, letter)
    }).collect()
}

impl PlotTitles {
    fn new(names: &[String], tick_notes: &str, width: usize, height: usize) -> Self {
        let mut notes = if tick_notes.is_empty() { vec![] } else { wrap(tick_notes, width) };
        if notes.len() > height - 14 { notes = vec!["Tick notation: press I".into()]; }
        let mut lines: Vec<_> = names.iter().map(|s| {
            // In a narrow pane the axis name can fit if we omit its leading coordinate letter.
            if width < 29 && s.width() > width && s.width() <= width + 3 { wrap(&s[3..], width) } else { wrap(s, width) }
        }).collect();
        let mut spare = height.saturating_sub(15 + notes.len());
        for title in &mut lines {
            let extra = spare.min(title.len() - 1);
            title.truncate(1 + extra);
            spare -= extra;
        }
        let top = 4 + notes.len() + lines[0].len();
        // Below the titles are two control rows and either one map summary or two histogram summaries.
        let footer = if names.len() == 3 { 3 } else { 4 };
        let x_title_row = height - footer - lines[1..].iter().map(Vec::len).sum::<usize>();
        let rows = x_title_row - top - 2; // Reserve two rows for X ticks and labels.
        Self { lines, notes, top, rows }
    }

    fn fit_chart(&mut self, panel: Range<usize>, per_row: Option<f64>, y: (Axis, AxisStyle), z: Option<(Axis, AxisStyle)>) -> Range<usize> {
        let Some(per_row) = per_row else { return panel; };
        // Tick labels and the palette take space outside the requested data rectangle.
        let max_rows = self.rows;
        let mut rows = max_rows;
        loop {
            let gutter = Ruler::y_axis(y.0, y.1, rows).label_width() + 2;
            let strip = z.map_or(0, |(axis, style)| ruler(axis, style.palette(), rows, false).label_width() + 4);
            let available = panel.len().saturating_sub(gutter + strip);
            if available < 2 { return panel; }
            let columns = (per_row * rows as f64).round().max(2.0) as usize;
            if columns <= available || rows == 2 {
                let width = columns.min(available) + gutter + strip;
                self.rows = rows;
                self.top += (max_rows - rows) / 2;
                let left = panel.start + (panel.len() - width) / 2;
                return left..left + width;
            }
            rows = ((available as f64 / per_row).round() as usize).clamp(2, rows - 1);
        }
    }
}

impl Screen {
    pub fn enter() -> io::Result<Self> {
        let previous_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| { Self::restore(); previous_hook(info); }));
        let screen = Self { out: Vec::new(), palette: Palette::detect(), plot_bounds: None, aspect: None, cell_aspect: 0.5, plot_cache: None,
                            viewport: Viewport::default(), terminal_size: None, focus: None, map_area: None };
        terminal::enable_raw_mode()?;
        TERMINAL_ACTIVE.store(true, Ordering::Release);
        execute!(io::stdout(), EnterAlternateScreen, Hide)?;
        Ok(screen)
    }

    pub fn snapshot(&self, mode: SaveMode) -> Option<Frame> {
        let (columns, rows) = self.viewport.size();
        // A screenshot keeps the entire cell grid. The plot aspect ratio already affected the drawing.
        let (crop, aspect) = if mode == SaveMode::Screenshot {
            ([0, 0, usize::from(columns), usize::from(rows)], None)
        } else { (self.plot_bounds?, self.aspect) };
        let aspect = aspect.map(PngAspect::new);
        Some(Frame { columns, rows, ansi: String::from_utf8_lossy(&self.out).into_owned(), crop, aspect, cell_aspect: self.cell_aspect })
    }

    pub fn present(&self) -> io::Result<()> {
        let mut clipped = Vec::new();
        let frame = if self.viewport.clipped() {
            self.viewport.paint(&self.out, &mut clipped)?;
            &clipped
        } else { &self.out };
        let mut out = io::stdout().lock();
        queue!(out, BeginSynchronizedUpdate)?;
        let written = out.write_all(frame);
        let ended = execute!(out, EndSynchronizedUpdate);
        written.and(ended)
    }

    fn restore() {
        if TERMINAL_ACTIVE.swap(false, Ordering::AcqRel) {
            if MOUSE_CAPTURED.swap(false, Ordering::AcqRel) { let _ = execute!(io::stdout(), DisableMouseCapture); }
            let _ = execute!(io::stdout(), EndSynchronizedUpdate, SetAttribute(Attribute::Reset), Show, LeaveAlternateScreen);
            let _ = terminal::disable_raw_mode();
        }
    }

    fn follow(&mut self, focus: Focus, x: usize, y: usize) {
        if self.viewport.clipped() && self.focus != Some((focus, x, y)) {
            self.viewport.reveal((!matches!(focus, Focus::Object(_))).then_some(x), y);
        }
        self.focus = Some((focus, x, y));
    }

    fn text(&mut self, x: usize, y: usize, width: usize, value: &str) -> io::Result<()> {
        queue!(self.out, MoveTo(x as u16, y as u16), Print(fit(value, width)))
    }

    fn rule(&mut self, y: usize, split: usize, width: usize) -> io::Result<()> {
        self.text(0, y, width, &format!("{}+{}", "-".repeat(split), "-".repeat(width - split - 1)))
    }

    fn statistics(stats: &StatsBox, x: Range<usize>, y: Range<usize>, filled: &[bool], histogram: bool) -> io::Result<Vec<u8>> {
        let max_width = if histogram { (x.len() / 2).max(8) } else { x.len() * 2 / 3 }.min(34);
        if x.len() < 12 || y.len() < if histogram { 3 } else { 6 } { return Ok(Vec::new()); }
        let mut overlay = Vec::new();
        let fields_width = stats.fields.iter().map(|(label, value)| label.len() + value.len() + 3).max().unwrap_or(0);
        let inner = fields_width.min(max_width - 2);
        let width = inner + 2;
        let height = (stats.fields.len() + 2).min(y.len());
        let (dx, dy) = stats_corner(filled, x.len(), width, height);
        let left = x.start + dx;
        let border = format!("+{}+", "-".repeat(inner));
        let mut row = y.start + dy;
        queue!(overlay, MoveTo(left as u16, row as u16), Print(&border))?;
        row += 1;
        for (label, value) in stats.fields.iter().take(height - 2) {
            let label = if inner >= label.len() + value.len() + 1 { *label } else {
                match *label { "Entries" | "Points" => "N", "Std Dev" => "SD", "Std Dev x" => "SD x", "Std Dev y" => "SD y", other => other }
            };
            let value = if value.len() + label.len() + 1 > inner { "..." } else { value };
            let pad = if inner >= label.len() + value.len() + 3 { " " } else { "" };
            let content = inner - 2 * pad.len();
            let label = fit(label, content - value.len() - 1);
            let spaces = " ".repeat(content - value.len() - label.len());
            queue!(overlay, MoveTo(left as u16, row as u16), Print(format_args!("|{pad}{label}{spaces}{value}{pad}|")))?;
            row += 1;
        }
        queue!(overlay, MoveTo(left as u16, row as u16), Print(border))?;
        Ok(overlay)
    }

    fn key_accent(&self) -> &'static str {
        match self.palette {
            Palette::Rgb => "\x1b[38;2;82;135;153m",
            Palette::Indexed => "\x1b[38;5;67m",
            Palette::Basic => "\x1b[36m",
            Palette::Mono => "\x1b[1m",
        }
    }

    fn unsupported(&mut self, right: usize, width: usize, classname: &str) -> io::Result<()> {
        queue!(self.out, SetAttribute(Attribute::Bold))?;
        self.text(right, 4, width, classname)?;
        queue!(self.out, SetAttribute(Attribute::Reset))?;
        let message = "Display is not currently supported for this object.";
        let mut row = 6;
        if message.len() <= width {
            self.text(right, row, width, message)?;
        } else {
            self.text(right, row, width, "Display is not currently")?;
            row += 1;
            self.text(right, row, width, "supported for this object.")?;
        }
        self.text(right, row + 2, width, "Request support on GitHub")?;
        // The link target is fixed at build time. Never use file metadata in an OSC 8 sequence.
        let repo = env!("CARGO_PKG_REPOSITORY");
        let mut lines = vec![repo];
        if repo.len() > width {
            if let Some(slash) = repo.rfind('/') { lines = vec![&repo[..=slash], &repo[slash + 1..]]; }
        }
        let accent = self.key_accent();
        let hyperlink = !self.viewport.clipped() && self.palette != Palette::Mono;
        queue!(self.out, Print(accent), SetAttribute(Attribute::Underlined))?;
        for (i, line) in lines.into_iter().enumerate() {
            queue!(self.out, MoveTo(right as u16, (row + 3 + i) as u16))?;
            if hyperlink { write!(self.out, "\x1b]8;;{repo}\x1b\\")?; }
            queue!(self.out, Print(fit(line, width)))?;
            if hyperlink { write!(self.out, "\x1b]8;;\x1b\\")?; }
        }
        queue!(self.out, SetAttribute(Attribute::Reset))
    }

    fn keys(&mut self, y: usize, width: usize, bindings: &[(&str, &str)]) -> io::Result<()> {
        let gaps = bindings.len().saturating_sub(1);
        let pair_width = |(key, action): &(&str, &str)| key.width() + 1 + action.width();
        let full_width = bindings.iter().map(pair_width).sum::<usize>();
        let compact = full_width + gaps > width;
        let labels = bindings.iter().map(|&(key, action)| (key, match (compact, action) {
            (true, "aspect") => "ratio",
            (true, "linear") => "lin",
            _ => action,
        }));
        let pairs_width = labels.clone().map(|pair| pair_width(&pair)).sum::<usize>();
        let divider = if pairs_width + 3 * gaps + 2 <= width { " | " } else { "|" };
        let mut column = usize::from(pairs_width + divider.len() * gaps < width);
        let accent = self.key_accent();
        queue!(self.out, MoveTo(column as u16, y as u16))?;
        for (i, (key, action)) in labels.enumerate() {
            let separator = if i == 0 { "" } else { divider };
            column += separator.len() + pair_width(&(key, action));
            if column > width { break; }
            queue!(self.out, Print(separator), SetAttribute(Attribute::Bold), Print(accent), Print(key), SetAttribute(Attribute::Reset),
                   Print(" "), Print(action))?;
        }
        Ok(())
    }

    fn footer(&mut self, width: usize, height: usize, bindings: &[(&str, &str)]) -> io::Result<()> {
        let mut keys = bindings.to_vec();
        if width >= 60 { keys.push(("S", "screenshot")); }
        keys.push(("q", "quit"));
        self.keys(height - 1, width, &keys)
    }

    fn draw_titles(&mut self, titles: &PlotTitles, panel: Range<usize>, bins: Range<usize>) -> io::Result<()> {
        for (i, note) in titles.notes.iter().enumerate() { self.text(panel.start, 4 + i, panel.len(), note)?; }
        let mut row = titles.top - titles.lines[0].len();
        for (i, title) in titles.lines.iter().enumerate() {
            if i == 1 { row = titles.top + titles.rows + 2; }
            for line in title {
                let mut left = panel.start;
                if i == 1 {
                    let width = line.width().min(panel.len());
                    let centered = (bins.start + bins.end).saturating_sub(width) / 2;
                    left = centered.clamp(panel.start, panel.end - width);
                }
                self.text(left, row, panel.end - left, line)?;
                row += 1;
            }
        }
        Ok(())
    }

    pub fn draw(&mut self, app: &mut Browser, filename: &str, version: &str, size: (u16, u16)) -> io::Result<()> {
        if self.terminal_size != Some(size) {
            let was_clipped = self.viewport.clipped();
            let keep_position = was_clipped && self.focus.is_some_and(|(_, x, y)| !self.viewport.contains(x, y));
            self.viewport.resize(size);
            self.terminal_size = Some(size);
            if !keep_position { self.focus = None; }
        }
        let capture = self.viewport.clipped() || app.projection.is_some();
        if capture != MOUSE_CAPTURED.load(Ordering::Acquire) {
            if capture {
                MOUSE_CAPTURED.store(true, Ordering::Release);
                execute!(io::stdout(), EnableMouseCapture)?;
            } else {
                execute!(io::stdout(), DisableMouseCapture)?;
                MOUSE_CAPTURED.store(false, Ordering::Release);
            }
        }
        let (columns, rows) = self.viewport.size();
        let (width, height) = (usize::from(columns), usize::from(rows));
        self.out.clear();
        self.plot_bounds = None;
        self.aspect = app.aspect;
        if self.aspect.is_some() {
            self.cell_aspect = terminal::window_size().ok().filter(|s| s.width > 0 && s.height > 0 && s.rows > 0 && s.columns > 0)
                .map_or(0.5, |s| f64::from(s.width) * f64::from(s.rows) / (f64::from(s.height) * f64::from(s.columns)));
        }
        let per_row = self.aspect.map(|ratio| ratio / self.cell_aspect);
        queue!(self.out, Clear(ClearType::All))?;
        if let Some(offset) = &mut app.file_info {
            let mut lines = wrap(filename, width - 2);
            if let Some(info) = app.view.info(app.scales) {
                if let Ok(axes) = info.axes {
                    for note in tick_notes(&axes, info.styles) { lines.extend(wrap(&note, width - 2)); }
                }
                for (letter, name) in "xyz".chars().zip(info.labels) { lines.extend(wrap(&format!("{letter}  {name}"), width - 2)); }
            }
            *offset = (*offset).min(lines.len().saturating_sub(height - 4));
            self.text(1, 0, width - 2, &format!("ROOT file   |   Header version {version}"))?;
            for (i, line) in lines.iter().skip(*offset).take(height - 4).enumerate() { self.text(1, 2 + i, width - 2, line)?; }
            self.draw_controls(app, width, height)?;
            if app.save_input.is_none() && app.notice.is_empty() { self.follow(Focus::Info, 0, 0); }
            return self.present();
        }
        if app.projection.is_some() {
            self.draw_projection(app, width, height, per_row)?;
            self.draw_controls(app, width, height)?;
            return self.present();
        }
        let split = (width / 3).clamp(18, 50);
        let right = split + 2;
        let panel = width - right - 1;
        self.plot_bounds = Some([split + 1, 2, width, height - 2]);
        queue!(self.out, SetAttribute(Attribute::Bold))?;
        let banner = if self.viewport.clipped() { "Shift+arrows pan" } else { crate::BANNER };
        self.text(1, 0, width - 2, banner)?;
        if app.save_input.is_none() && app.rebin_input.is_none() && app.aspect_input.is_none() && app.projection_input.is_none()
            && !matches!(app.view, View::Unsupported(_)) && app.canvas().is_none() {
            let toggle = if app.show_stats { "[i] Hide stats" } else { "[i] Show stats" };
            let accent = self.key_accent();
            queue!(self.out, MoveTo((width - toggle.len() - 1) as u16, 0), Print(accent), Print(toggle), SetAttribute(Attribute::Reset),
                   SetAttribute(Attribute::Bold))?;
        }
        self.text(1, 2, split - 2, &format!("ROOT {version}"))?;
        self.text(right, 2, panel, &fit_path(&app.heading, panel))?;
        queue!(self.out, SetAttribute(Attribute::Reset))?;
        self.rule(1, split, width)?;
        self.rule(height - 2, split, width)?;
        let path_width = split - 2;
        let path = fit(filename, usize::MAX);
        let first = fit(&path, path_width);
        let mut end = first.len();
        let path_rows = if end == path.len() { 1 } else {
            if let Some(slash) = first.rfind('/') { end = slash + 1; }
            self.text(1, 4, path_width, &fit_path(&path[end..], path_width))?;
            2
        };
        self.text(1, 3, path_width, &path[..end])?;
        let list_top = 4 + path_rows;
        self.text(1, list_top - 1, split - 2, "Objects")?;
        let visible = height - 2 - list_top;
        app.page_rows = visible;
        app.scroll_into_view(visible);
        for y in 2..height - 2 {
            self.text(split, y, 1, "|")?;
        }
        for (offset, row) in app.rows.iter().skip(app.offset).take(visible).enumerate() {
            let selected = app.offset + offset == app.selected;
            let cursor = if selected { '>' } else { ' ' };
            let mark = match row.node.kind {
                Kind::Container if row.expanded => '-',
                Kind::Container => '+',
                Kind::Histogram => '#',
                Kind::Graph => '*',
                Kind::Branch => '.',
                Kind::Other => '?',
            };
            let indent = " ".repeat((2 * row.depth).min(split / 3));
            let mut label = format!("{cursor} {indent}{mark} {}", row.node.name);
            let count = row.node.object_count.map_or_else(String::new, |n| format!(" ({n})"));
            // On narrow terminals keep the directory count visible before adding the optional class name.
            if label.width() + row.node.classname.width() + 3 + count.len() < split {
                label.push_str(&format!(" [{}]", row.node.classname));
            } else if !count.is_empty() && label.width() + count.len() >= split && indent.len() + 5 + count.len() < split {
                label = fit(&label, split - count.len() - 2);
                label.push('…');
            }
            if label.width() + count.len() < split { label.push_str(&count); }
            if selected {
                queue!(self.out, SetAttribute(Attribute::Reverse))?;
            }
            self.text(0, offset + list_top, split - 1, &label)?;
            if selected {
                queue!(self.out, SetAttribute(Attribute::Reset))?;
            }
        }
        if let Some(canvas) = app.canvas() {
            self.draw_canvas(canvas, right, panel, height, app.rows[app.selected].node.classname == "TPad")?;
        } else {
            self.draw_plot(app, right, panel, height, per_row)?;
        }
        self.draw_controls(app, width, height)?;
        if app.save_input.is_none() && app.aspect_input.is_none() && app.rebin_input.is_none() && app.projection_input.is_none() {
            if app.notice.is_empty() { self.follow(Focus::Object(app.selected), 0, list_top + app.selected.saturating_sub(app.offset)); }
            else { self.follow(Focus::Notice, 0, height - 1); }
        }
        self.present()
    }

    fn draw_canvas(&mut self, canvas: &crate::canvas::Canvas, right: usize, width: usize, height: usize, pad_only: bool) -> io::Result<()> {
        let layout = match canvas.layout(width, height - 7) {
            Ok(regions) => regions,
            Err(message) => {
                for (i, line) in wrap(message, width).iter().enumerate() { self.text(right, 4 + i, width, line)?; }
                return Ok(());
            }
        };
        let accent = self.key_accent();
        let mut omitted = canvas.omitted.clone();
        let mut collisions = false;
        for (pad, region) in canvas.pads.iter().zip(layout) {
            let (left, top, w) = (right + region.left, 4 + region.top, region.width);
            queue!(self.out, SetAttribute(Attribute::Bold), Print(accent))?;
            self.text(left, top, w, &pad.name)?;
            queue!(self.out, SetAttribute(Attribute::Reset))?;
            omitted.extend_from_slice(&pad.omitted);
            let plot = match pad.chart(w, region.height, self.palette) {
                Ok(plot) => plot,
                Err(message) => {
                    for (i, line) in wrap(message, w).iter().take(region.height - 1).enumerate() { self.text(left, top + i + 1, w, line)?; }
                    continue;
                }
            };
            let mut row = top + 1;
            if !plot.y_title.is_empty() {
                self.text(left, row, w, &plot.y_title)?;
                row += 1;
            }
            for line in plot.lines {
                // The chart contains only axis numbers, plot symbols, and our palette codes.
                queue!(self.out, MoveTo(left as u16, row as u16), Print(line))?;
                row += 1;
            }
            if !plot.x_title.is_empty() {
                let offset = w.saturating_sub(plot.x_title.width()) / 2;
                self.text(left + offset, row, w - offset, &plot.x_title)?;
                row += 1;
            }
            for line in plot.legend {
                self.text(left, row, w, &line)?;
                row += 1;
            }
            if plot.omitted_line { omitted.push("TLine".into()); }
            collisions |= plot.collisions;
        }
        let mut status = String::from(if pad_only { "Pad preview" } else { "Canvas preview" });
        if !omitted.is_empty() {
            omitted.sort();
            omitted.dedup();
            status.push_str(&format!("   |   Omitted {}", omitted.join(", ")));
        }
        if collisions { status.push_str("   |   % means a shared cell"); }
        self.text(right, height - 3, width, &status)
    }

    fn draw_plot(&mut self, app: &Browser, right: usize, panel: usize, height: usize, per_row: Option<f64>) -> io::Result<()> {
        let key = PlotKey { revision: app.plot_revision, scales: app.scales, right, width: panel, height, per_row };
        let show_stats = app.show_stats && app.projection.is_none();
        if let Some(cache) = &self.plot_cache {
            if app.view.is_plot() && cache.key == key {
                self.out.extend_from_slice(&cache.body);
                if show_stats { self.out.extend_from_slice(&cache.statistics); }
                return Ok(());
            }
        }
        self.plot_cache = None;
        self.map_area = None;
        let start = self.out.len();
        let statistics = self.draw_view(&app.view, app.scales, right..right + panel, height, per_row, app.projection.is_some(), None)?;
        if app.view.is_plot() {
            let body = self.out[start..].to_vec();
            if show_stats { self.out.extend_from_slice(&statistics); }
            self.plot_cache = Some(CachedPlot { key, body, statistics });
        }
        Ok(())
    }

    fn draw_view(&mut self, view: &View, scales: Scales, area: Range<usize>, height: usize,
                 per_row: Option<f64>, projecting: bool, subtitle: Option<&str>) -> io::Result<Vec<u8>> {
        let (right, panel) = (area.start, area.len());
        let stats_box = view.stats_box();
        let mut statistics = Vec::new();
        match view {
            View::Unsupported(classname) => self.unsupported(right, panel, classname)?,
            View::Message(message) => {
                // Wrap messages and diagnostics in the space available next to the navigator.
                let mut y = 4;
                let mut line = String::new();
                for word in message.split_whitespace() {
                    if !line.is_empty() && line.width() + 1 + word.width() > panel {
                        self.text(right, y, panel, &line)?;
                        y += 1;
                        line.clear();
                    }
                    if y >= height - 2 {
                        break;
                    }
                    if !line.is_empty() {
                        line.push(' ');
                    }
                    line.push_str(word);
                }
                if y < height - 2 {
                    self.text(right, y, panel, &line)?;
                }
            }
            View::Plot(_) | View::Graph(_) => {
                let info = view.info(scales).unwrap();
                let mut visible = 0;
                match info.axes {
                    Ok(axes) => {
                        let (x, y) = (axes[0], axes[1]);
                        let names = [format!("y  {}", info.labels[1]), format!("x  {}", info.labels[0])];
                        let mut titles = PlotTitles::new(&names, &tick_notes(&axes, info.styles).join("   "), panel, height);
                        let area = titles.fit_chart(right..right + panel, per_row, (y, info.styles[1]), None);
                        let full_panel = right..right + panel;
                        let (right, panel) = (area.start, area.len());
                        let (top, rows) = (titles.top, titles.rows);
                        let (lines, gutter, filled) = match view {
                            View::Plot(history) => {
                                let (lines, gutter) = chart(history.last().unwrap(), panel, rows, x, y);
                                let filled = lines[..rows].iter().flat_map(|line| line.as_bytes()[gutter..].iter().map(|&c| c == b'#')).collect();
                                (lines, gutter, filled)
                            }
                            View::Graph(graph) => {
                                let chart = graph_chart(graph, panel, rows, x, y);
                                visible = chart.visible;
                                (chart.lines, chart.gutter, chart.filled)
                            }
                            _ => unreachable!(),
                        };
                        self.draw_titles(&titles, full_panel, right + gutter - 1..right + panel)?;
                        for (i, line) in lines.iter().enumerate() { self.text(right, top + i, panel, line)?; }
                        if let Some(stats) = &stats_box {
                            statistics = Self::statistics(stats, right + gutter..right + panel, top..top + rows, &filled, matches!(view, View::Plot(_)))?;
                        }
                    }
                    Err(message) => self.text(right, 6, panel, message)?,
                }
                if let View::Graph(graph) = view {
                    self.text(right, 3, panel, subtitle.unwrap_or(&graph.title))?;
                    let n = graph.x.len();
                    let mut counts = if let Some(profile) = &graph.profile {
                        let fields = [("bins", (profile.edges.len() - 1).to_string()), ("Entries", entry_count(profile.entries))];
                        self.text(right, height - 4, panel, &summary(panel, &fields))?;
                        vec![("Filled", n.to_string())]
                    } else { vec![("points", n.to_string())] };
                    if n != visible { counts.push(("Visible", visible.to_string())); }
                    if graph.skipped > 0 { counts.push(("Non-finite", graph.skipped.to_string())); }
                    if graph.profile.is_some() {
                        let detail = summary(panel, &counts);
                        let line = if detail.len() + 11 <= panel { format!("TProfile   {detail}") } else { detail };
                        self.text(right, height - 3, panel, &line)?;
                    } else {
                        self.text(right, height - 4, panel, &summary(panel, &counts))?;
                        self.text(right, height - 3, panel, &graph.classname)?;
                    }
                } else if let View::Plot(history) = view {
                    let hist = history.last().unwrap();
                    self.text(right, 3, panel, subtitle.unwrap_or(&hist.title))?;
                    let bins = ("bins", hist.values.len().to_string());
                    let entries = ("Entries", entry_count(hist.entries));
                    let overflow = ("Overflow", entry_count(hist.overflow));
                    let (counts, flows) = if let Some(n) = hist.finite {
                        let mut extra = vec![entries, ("Non-finite", hist.skipped.to_string())];
                        if hist.overflow != 0.0 { extra.push(overflow); }
                        ([bins, ("Values", n.to_string())], extra)
                    } else {
                        ([bins, entries], vec![("Underflow", entry_count(hist.underflow)), overflow])
                    };
                    self.text(right, height - 4, panel, &summary(panel, &counts))?;
                    self.text(right, height - 3, panel, &summary(panel, &flows))?;
                }
            }
            View::Map(map) => {
                self.text(right, 3, panel, &format!("COLZ  {}", map.title))?;
                match map_axes(map, scales) {
                    Ok((x, y, z)) => {
                        let names = [format!("y  {}", map.y_label), format!("x  {}", map.x_label), format!("z  {}", map.z_label)];
                        let mut titles = PlotTitles::new(&names, &tick_notes(&[x, y, z], &map.styles).join("   "), panel, height);
                        let area = titles.fit_chart(right..right + panel, per_row, (y, map.styles[1]), Some((z, map.styles[2])));
                        let full_panel = right..right + panel;
                        let view = map_grid(map, area.len(), titles.rows, (x, y, z), projecting && per_row.is_none());
                        let (columns, rows) = (view.x.cells, view.y.cells);
                        let strip = view.gutter + columns + 1;
                        let panel = strip + view.z_ruler.label_width() + 3;
                        if panel > area.len() {
                            self.text(area.start, titles.top, area.len(), "Widen the terminal.")?;
                            return Ok(statistics);
                        }
                        let right = area.start + (area.len() - panel) / 2;
                        titles.top += (titles.rows - rows) / 2;
                        titles.rows = rows;
                        let top = titles.top;
                        if full_panel.start + names[0].width() < right + strip { self.text(right + strip, top - 1, panel - strip, "Z")?; }
                        self.draw_titles(&titles, full_panel.clone(), right + view.gutter - 1..right + strip - 1)?;
                        for (i, cells) in view.levels.chunks_exact(columns).enumerate() {
                            let axis = view.y_ruler.y_prefix(i, view.gutter);
                            self.text(right, top + i, panel, &axis)?;
                            queue!(self.out, Print(self.palette.paint(cells)))?;
                            let fraction = 1.0 - i as f64 / (rows - 1) as f64;
                            let level = palette_level(if z.low == z.high { 0.5 } else { fraction });
                            queue!(self.out, Print(" "), Print(self.palette.paint(&[Some(level); 2])),
                                   Print(view.z_ruler.marks[i]), Print(&view.z_ruler.labels[i]))?;
                        }
                        let baseline = view.y_ruler.baseline(x, map.styles[0], columns, view.gutter);
                        for (i, line) in baseline.iter().enumerate() { self.text(right, top + rows + i, panel, line)?; }
                        if let Some(stats) = &stats_box {
                            statistics = Self::statistics(stats, right + view.gutter..right + strip - 1, top..top + rows, &view.filled, false)?;
                        }
                        let size = format!("{}x{}", map.x_edges.len() - 1, map.y_edges.len() - 1);
                        let stats = summary(full_panel.len(), &[("bins", size), ("Entries", entry_count(map.entries))]);
                        self.text(full_panel.start, height - 3, full_panel.len(), &stats)?;
                        self.map_area = Some(MapArea { left: right + view.gutter, top, x: view.x, y: view.y, z });
                    }
                    Err(message) => self.text(right, 6, panel, message)?,
                }
            }
        }
        Ok(statistics)
    }

    pub fn projection_mouse(&self, app: &mut Browser, event: MouseEvent) -> bool {
        let (Some(live), Some(area)) = (&app.projection, &self.map_area) else { return false };
        if app.save_input.is_some() || app.projection_input.is_some() || app.file_info.is_some()
            || event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) { return false; }
        match event.kind {
            MouseEventKind::Moved if live.follow_mouse => (),
            MouseEventKind::Down(MouseButton::Left) | MouseEventKind::Drag(MouseButton::Left) => (),
            _ => return false,
        }
        let Some((x, y)) = self.viewport.logical_cell(event) else { return false };
        if !(area.left..area.left + area.x.cells).contains(&x) || !(area.top..area.top + area.y.cells).contains(&y) { return false; }
        let View::Map(map) = &app.view else { return false };
        if live.operation == Operation::Profile && live.band.covers_axis(map, app.scales) { return false; }
        let first = match live.band.direction {
            Direction::X => area.y.bin_at(&map.y_edges, area.y.cells - 1 - (y - area.top)),
            Direction::Y => area.x.bin_at(&map.x_edges, x - area.left),
        };
        app.update_band(live.operation, Band { first, ..live.band })
    }

    fn draw_projection(&mut self, app: &Browser, width: usize, height: usize, per_row: Option<f64>) -> io::Result<()> {
        let (View::Map(map), Some(live)) = (&app.view, &app.projection) else { return Ok(()) };
        let band = live.band;
        let split = width / 2;
        let right = split + 2;
        let panel = width - right - 1;
        self.aspect = None;
        self.plot_bounds = Some([0, 2, width, height - 2]);
        queue!(self.out, SetAttribute(Attribute::Bold))?;
        self.text(1, 0, width - 18, &fit_path(&app.heading, width - 18))?;
        let accent = self.key_accent();
        queue!(self.out, Print(accent))?;
        let toggle = if live.show_stats { "[i] Hide stats" } else { "[i] Show stats" };
        self.text(width - toggle.len() - 1, 0, toggle.len(), toggle)?;
        let mut label = band.label(map);
        let count = band.end(map) - band.first;
        let mut width_label = format!("  |  Width {count}");
        if count < band.width { width_label.push_str(&format!(" of {}", band.width)); }
        if label.len() + width_label.len() <= split - 2 { label.push_str(&width_label); }
        self.text(1, 2, split - 2, &label)?;
        let mut heading = format!("{} {}", live.operation.name(), band.direction.axis());
        if let View::Plot(history) = &live.view {
            let note = "  |  All regular bins zero";
            if heading.len() + note.len() <= panel && history.last().unwrap().values.iter().all(|&v| v == 0.) { heading.push_str(note); }
        }
        self.text(right, 2, panel, &heading)?;
        queue!(self.out, SetAttribute(Attribute::Reset))?;
        self.rule(1, split, width)?;
        for y in 2..height - 2 { self.text(split, y, 1, "|")?; }
        // Retain the original map colors when the profile uses the entire visible range.
        self.draw_plot(app, 1, split - 2, height, per_row)?;
        let full = live.operation == Operation::Profile && band.covers_axis(map, app.scales);
        if let Some(area) = self.map_area.as_ref().filter(|_| !full) {
            let (strip, adjacent) = map_band(map, band, area.x, area.y, area.z);
            for (part, highlight) in [(Some(strip), true), (adjacent, false)] {
                let Some(part) = part else { continue };
                for (row, cells) in part.levels.chunks_exact(part.width).enumerate() {
                    let position = MoveTo((area.left + part.left) as u16, (area.top + part.top + row) as u16);
                    let text = if highlight { self.palette.highlight(cells) } else { self.palette.paint(cells) };
                    queue!(self.out, position, Print(text))?;
                }
            }
            let (bins, cells, unit) = match band.direction {
                Direction::X => (map.y_edges.len() - 1, area.y.cells, "rows"),
                Direction::Y => (map.x_edges.len() - 1, area.x.cells, "columns"),
            };
            if bins > cells {
                let note = format!("{bins} bins in {cells} {unit}");
                if label.len() + note.len() + 4 < split { self.text(split - note.len() - 1, 2, note.len(), &note)?; }
            }
        }
        let scales = band.direction.projected_scales(app.scales);
        let interval = band.interval(map, panel);
        let statistics = self.draw_view(&live.view, scales, right..width - 1, height, per_row, true, Some(&interval))?;
        if live.show_stats { self.out.extend_from_slice(&statistics); }
        if app.save_input.is_none() && app.projection_input.is_none() {
            if app.notice.is_empty() { self.follow(Focus::Object(app.selected), 0, 2); }
            else { self.follow(Focus::Notice, 0, height - 1); }
        }
        Ok(())
    }

    fn draw_controls(&mut self, app: &Browser, width: usize, height: usize) -> io::Result<()> {
        if let Some(input) = &app.save_input {
            let prefix = match input.mode {
                SaveMode::Terminal => "Terminal PNG directory: ",
                SaveMode::Root => "ROOT PNG directory: ",
                SaveMode::Screenshot => "Screenshot directory: ",
            };
            let path = if input.directory.is_empty() { format!("[{}]", app.save_directory) } else { input.directory.clone() };
            let prompt = format!("{prefix}{}_", fit_path(&path, width - 3 - prefix.len()));
            self.prompt(&prompt, !input.directory.is_empty(), width, height)?;
            self.text(0, height - 2, width, &" ".repeat(width))?;
            let keys: &[(&str, &str)] = match input.mode {
                SaveMode::Terminal => &[("Tab", "ROOT plot"), ("Enter", "save"), ("Esc", "cancel")],
                SaveMode::Root => &[("Tab", "terminal view"), ("Enter", "save"), ("Esc", "cancel")],
                SaveMode::Screenshot => &[("Enter", "save"), ("Esc", "cancel")],
            };
            return self.keys(height - 2, width, keys);
        }
        if app.file_info.is_some() {
            if app.notice.is_empty() { return self.footer(width, height, &[("Up/Down", "scroll"), ("Backspace/Esc", "back")]); }
            self.follow(Focus::Notice, 0, height - 1);
            return self.notice(&app.notice, width, height);
        }
        if let Some(input) = &app.projection_input {
            let View::Map(map) = &app.view else { return Ok(()) };
            let name = input.operation.name();
            let prompt = if let Some(direction) = input.direction {
                let limit = direction.edges(map).len() - 1;
                let default = input.operation.default_width(direction, map, app.scales);
                let text = if input.invalid { format!("Use 1 to {limit}") } else { format!("1-{limit}, default {default}") };
                format!("{name} {}  |  {} bins ({text}): {}_", direction.axis(), direction.summed_axis(), input.digits)
            } else {
                format!("{name} axis  [x/y] _")
            };
            let keys: &[(&str, &str)] = match (input.direction, input.operation) {
                (None, Operation::Projection) => &[("x", "project X"), ("y", "project Y"), ("Esc", "cancel")],
                (None, Operation::Profile) => &[("x", "mean Y vs X"), ("y", "mean X vs Y"), ("Esc", "cancel")],
                (Some(_), _) => &[("Enter", "apply"), ("Esc", "cancel")],
            };
            self.text(0, height - 2, width, &" ".repeat(width))?;
            self.keys(height - 2, width, keys)?;
            return self.prompt(&prompt, !input.digits.is_empty(), width, height);
        }
        if let Some(live) = &app.projection {
            let arrows = if live.band.direction == Direction::X { "Up/Down" } else { "Left/Right" };
            let switch = if live.operation == Operation::Profile { ("p", "project") } else { ("P", "profile") };
            let full = matches!(&app.view, View::Map(map) if live.operation == Operation::Profile && live.band.covers_axis(map, app.scales));
            if full {
                self.keys(height - 2, width, &[("0-9", "set width"), ("-", "narrow"), ("x/y", "axis"), switch, ("s", "PNG")])?;
            } else {
                self.keys(height - 2, width, &[(arrows, "move"), ("+/-", "width"), ("x/y", "axis"), switch, ("s", "PNG")])?;
            }
            if app.notice.is_empty() {
                if full { return self.footer(width, height, &[("Backspace/Esc", "back")]); }
                let mouse = if live.follow_mouse { "pause mouse" } else { "follow mouse" };
                return self.footer(width, height, &[("Space", mouse), ("Backspace/Esc", "back")]);
            }
        } else if app.view.is_plot() {
            self.text(0, height - 2, width, &" ".repeat(width))?;
            let bindings: &[(&str, &str)] = if matches!(app.view, View::Plot(_)) {
                &[("a", "aspect"), ("r", "rebin"), ("u", "undo"), ("U", "reset"), ("x/y", "log"), ("0", "linear"), ("s", "PNG")]
            } else if matches!(app.view, View::Graph(_)) {
                &[("a", "aspect"), ("x/y", "log"), ("0", "linear"), ("s", "PNG")]
            } else {
                &[("a", "aspect"), ("x/y/z", "log"), ("0", "linear"), ("p", "project"), ("P", "profile"), ("s", "PNG")]
            };
            self.keys(height - 2, width, bindings)?;
        }
        if let Some(input) = &app.aspect_input {
            let current = app.aspect.map_or_else(|| "auto".to_owned(), |r| format!("{r:.3}"));
            self.prompt(&format!("Aspect W:H or auto [{current}]: {input}_"), !input.is_empty(), width, height)?;
            self.text(0, height - 2, width, &" ".repeat(width))?;
            self.keys(height - 2, width, &[("Enter", "apply"), ("Esc", "cancel")])?;
        } else if let Some(input) = &app.rebin_input {
            self.prompt(&format!("Rebin group size: {input}_"), !input.is_empty(), width, height)?;
            self.text(0, height - 2, width, &" ".repeat(width))?;
            self.keys(height - 2, width, &[("Enter", "apply"), ("Esc", "cancel")])?;
        } else if app.notice.is_empty() && (app.view.is_plot() || matches!(app.view, View::Unsupported(_))) {
            self.footer(width, height, &[("Arrows", "browse"), ("I", "info")])?;
        } else if app.notice.is_empty() {
            let action = if app.enter_closes_group() { "close" } else { "open" };
            self.footer(width, height, &[("Arrows", "browse"), ("Enter", action), ("I", "info")])?;
        } else {
            self.notice(&app.notice, width, height)?;
        }
        Ok(())
    }

    fn notice(&mut self, text: &str, width: usize, height: usize) -> io::Result<()> {
        // Keep the message and the last part of a long output path visible together.
        if let Some(index) = text.find(" /") {
            let (message, path) = text.split_at(index + 1);
            let path = fit_path(path, (width - 2).saturating_sub(message.width()));
            return self.text(1, height - 1, width - 2, &format!("{message}{path}"));
        }
        self.text(1, height - 1, width - 2, text)
    }

    fn prompt(&mut self, text: &str, editing: bool, width: usize, height: usize) -> io::Result<()> {
        self.follow(Focus::Prompt, if editing { text.width().min(width - 2) } else { 0 }, height - 1);
        self.text(1, height - 1, width - 2, text)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        Self::restore();
    }
}
