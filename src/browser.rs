use crate::reader::{AxisStats, Graph, Heatmap, Histogram, Kind, Node, Reader, Reply};
use crate::canvas::Canvas;
use crate::export::{publish_png, Frame, SaveMode, SavePrompt};
use crate::heatmap::map_axes;
use crate::live::{LiveProjection, ProjectionInput};
use crate::plot::{one_axes, Axis};
use crate::ticks::AxisStyle;
use crossterm::event::KeyCode;
use std::io;

pub struct Row {
    pub node: Node,
    pub depth: usize,
    pub expanded: bool,
    detail: Option<String>,
    canvas: Option<Box<Canvas>>,
}

impl Row {
    fn group_view(&self) -> View {
        if self.node.opens_manually() {
            let summary = match self.node.object_count {
                Some(1) => "1 object".into(),
                Some(n) => format!("{n} objects"),
                None => self.node.classname.clone(),
            };
            let group = if self.node.classname == "TCanvas" { "canvas" } else { "directory" };
            let hint = if self.expanded { "Press Enter, Left, Backspace or Esc to close" } else { "Press Enter or Right to open" };
            return View::Message(format!("{summary}. {hint} this {group}."));
        }
        View::Message(self.detail.as_ref().unwrap_or(&self.node.classname).clone())
    }
}

pub enum View {
    Message(String),
    Unsupported(String),
    Plot(Vec<Histogram>),
    Map(Heatmap),
    Graph(Box<Graph>),
}

pub struct PlotInfo<'a> {
    pub labels: Vec<&'a str>,
    pub styles: &'a [AxisStyle],
    pub axes: Result<Vec<Axis>, &'static str>,
}

#[derive(serde::Serialize)]
pub struct StatsBox {
    pub fields: Vec<(&'static str, String)>,
}

fn stat_number(value: f64) -> String {
    if value == 0.0 { return "0".into(); }
    let order = value.abs().log10().floor() as i32;
    if !(-4..4).contains(&order) { return format!("{value:.3e}"); }
    let precision = (3 - order) as usize;
    let text = format!("{value:.precision$}");
    if precision == 0 { text } else { text.trim_end_matches('0').trim_end_matches('.').into() }
}

pub fn entry_count(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 { value.to_string() } else { stat_number(value) }
}

impl View {
    pub fn is_plot(&self) -> bool { matches!(self, View::Plot(_) | View::Map(_) | View::Graph(_)) }

    pub fn info(&self, scales: Scales) -> Option<PlotInfo<'_>> {
        Some(match self {
            View::Plot(history) => {
                let h = history.last()?;
                PlotInfo { labels: vec![&h.x_label, &h.y_label], styles: &h.styles, axes: one_axes(h, scales).map(|(x, y)| vec![x, y]) }
            }
            View::Map(h) => PlotInfo {
                labels: vec![&h.x_label, &h.y_label, &h.z_label], styles: &h.styles, axes: map_axes(h, scales).map(|(x, y, z)| vec![x, y, z]),
            },
            View::Graph(g) => PlotInfo {
                labels: vec![&g.x_label, &g.y_label], styles: &g.styles, axes: g.axes(scales).map(|(x, y)| vec![x, y]),
            },
            View::Message(_) | View::Unsupported(_) => return None,
        })
    }

    pub fn stats_box(&self) -> Option<StatsBox> {
        let mut fields = Vec::new();
        let mut axis = |labels: [&'static str; 2], stats: Option<AxisStats>| {
            for (label, value) in labels.into_iter().zip([stats.map(|s| s.mean), stats.map(|s| s.std_dev)]) {
                fields.push((label, value.map(stat_number).unwrap_or_else(|| "n/a".into())));
            }
        };
        let entries = match self {
            View::Plot(history) => {
                let h = history.last()?;
                axis(["Mean", "Std Dev"], h.stats);
                h.finite.map_or_else(|| entry_count(h.entries), |n| n.to_string())
            }
            View::Map(h) => {
                axis(["Mean x", "Std Dev x"], h.stats[0]);
                axis(["Mean y", "Std Dev y"], h.stats[1]);
                entry_count(h.entries)
            }
            View::Graph(g) => {
                axis(["Mean x", "Std Dev x"], g.stats[0]);
                axis(["Mean y", "Std Dev y"], g.stats[1]);
                g.profile.as_ref().map_or_else(|| g.x.len().to_string(), |p| entry_count(p.entries))
            }
            View::Message(_) | View::Unsupported(_) => return None,
        };
        let points = matches!(self, View::Graph(g) if g.profile.is_none());
        fields.insert(0, (if points { "Points" } else { "Entries" }, entries));
        Some(StatsBox { fields })
    }
}

pub enum Work {
    List { index: usize, open: bool },
    Preview(usize),
    Save { refresh: bool, stem: String },
    Discard,
}

#[derive(Default, Clone, Copy, PartialEq)]
pub struct Scales {
    pub x: bool,
    pub y: bool,
    pub z: bool,
}

// A canvas read returns the drawing and its children together. Keep both while the closed row is selected.
struct ClosedCanvas {
    preview: Box<Canvas>,
    children: Vec<Node>,
}

pub struct Browser {
    pub rows: Vec<Row>,
    pub selected: usize,
    pub offset: usize,
    pub heading: String,
    pub view: View,
    pub plot_revision: u64,
    pub pending: Option<Work>,
    pub scales: Scales,
    pub rebin_input: Option<String>,
    pub aspect_input: Option<String>,
    pub aspect: Option<f64>,
    pub notice: String,
    pub save_input: Option<SavePrompt>,
    pub save_directory: String,
    pub page_rows: usize,
    pub file_info: Option<usize>,
    pub show_stats: bool,
    pub projection: Option<LiveProjection>,
    pub projection_input: Option<ProjectionInput>,
    closed_canvas: Option<ClosedCanvas>,
    // Wait for an outstanding request before sending a new one.
    open_requested: bool,
}

impl Browser {
    pub fn new(nodes: Vec<Node>) -> Self {
        let message = if nodes.is_empty() { "This ROOT file is empty." } else { "Use the arrows to select a histogram, graph, or branch." };
        Self {
            rows: Self::rows_at(nodes, 0).collect(),
            selected: 0,
            offset: 0,
            heading: "Histogram".into(),
            view: View::Message(message.into()),
            plot_revision: 0,
            pending: None,
            scales: Scales::default(),
            rebin_input: None,
            aspect_input: None,
            aspect: None,
            notice: String::new(),
            save_input: None,
            save_directory: "~".into(),
            page_rows: 1,
            file_info: None,
            show_stats: false,
            projection: None,
            projection_input: None,
            closed_canvas: None,
            open_requested: false,
        }
    }

    fn rows_at(nodes: Vec<Node>, depth: usize) -> impl Iterator<Item = Row> {
        nodes.into_iter().map(move |node| Row { node, depth, expanded: false, detail: None, canvas: None })
    }

    pub fn canvas(&self) -> Option<&Canvas> {
        if let Some(canvas) = &self.closed_canvas { return Some(&canvas.preview); }
        self.rows.get(self.selected)?.canvas.as_deref()
    }

    // The visible rows are in preorder. Walk back one level at a time to find the selected path.
    fn ancestors(&self, index: usize) -> Vec<usize> {
        let mut path = vec![index];
        let mut depth = self.rows[index].depth;
        for i in (0..index).rev() {
            if depth == 0 {
                break;
            }
            if self.rows[i].depth < depth {
                path.push(i);
                depth = self.rows[i].depth;
            }
        }
        path.reverse();
        path
    }

    fn expand(&mut self, index: usize, nodes: Vec<Node>, canvas: Option<Box<Canvas>>) {
        let depth = self.rows[index].depth + 1;
        if self.selected > index { self.selected += nodes.len(); }
        self.rows[index].expanded = true;
        self.rows[index].canvas = canvas;
        self.rows.splice(index + 1..index + 1, Self::rows_at(nodes, depth));
    }

    fn collapse(&mut self) {
        let index = self.selected;
        let depth = self.rows[index].depth;
        let children = self.rows[index + 1..].iter().take_while(|row| row.depth > depth).count();
        // A read can finish after the user closes a parent. Never insert its children under another row.
        match &mut self.pending {
            Some(Work::List { index: i, .. }) if *i > index && *i <= index + children => self.pending = Some(Work::Discard),
            Some(Work::List { index: i, .. }) if *i > index => *i -= children,
            _ => (),
        }
        let row = &mut self.rows[index];
        row.expanded = false;
        let preview = row.canvas.take().filter(|_| row.node.classname == "TCanvas");
        let removed = self.rows.drain(index + 1..index + 1 + children);
        if let Some(preview) = preview {
            let children = removed.filter(|child| child.depth == depth + 1).map(|child| child.node).collect();
            self.closed_canvas = Some(ClosedCanvas { preview, children });
        }
    }

    fn path(&self) -> Vec<usize> {
        self.ancestors(self.selected).iter().map(|&i| self.rows[i].node.key).collect()
    }

    fn listing_selected(&self) -> bool { matches!(self.pending, Some(Work::List { index, .. }) if index == self.selected) }

    pub fn enter_closes_group(&self) -> bool {
        if let Some(Work::List { index, open }) = self.pending {
            if index == self.selected { return open; }
        }
        self.open_requested || self.rows.get(self.selected).is_some_and(|row| row.expanded)
    }

    pub fn select_current(&mut self, reader: &mut Reader) -> io::Result<()> {
        self.closed_canvas = None;
        let Some(row) = self.rows.get(self.selected) else { return Ok(()) };
        self.open_requested = row.node.kind == Kind::Container && !row.node.opens_manually() && !row.expanded && !self.listing_selected();
        self.preview(reader)
    }

    fn set_group_open(&mut self, open: bool, reader: &mut Reader) -> io::Result<()> {
        if let Some(Work::List { index, open: requested }) = &mut self.pending {
            if *index == self.selected {
                *requested = open;
                return Ok(());
            }
        }
        self.open_requested = open;
        if !open && self.rows[self.selected].expanded { self.collapse(); }
        self.preview(reader)
    }

    fn preview(&mut self, reader: &mut Reader) -> io::Result<()> {
        if self.rows.is_empty() { return Ok(()); }
        // Only repeat a preview after a save if navigation requested one while the reader was busy.
        if let Some(Work::Save { refresh, .. }) = &mut self.pending { *refresh = true; }
        if let Some(Work::Preview(index)) = self.pending {
            if index == self.selected { return Ok(()); }
            if self.rows[index].node.kind == Kind::Branch { reader.request("cancel", &[])?; }
            self.pending = Some(Work::Discard);
        }
        self.heading = self.ancestors(self.selected).iter().map(|&i| self.rows[i].node.name.as_str()).collect::<Vec<_>>().join("/");
        if self.open_requested && self.pending.is_none() {
            if let Some(canvas) = self.closed_canvas.take() {
                self.expand(self.selected, canvas.children, Some(canvas.preview));
                self.open_requested = false;
            }
        }
        let row = &self.rows[self.selected];
        self.view = match row.node.kind {
            Kind::Container => {
                let preview_canvas = row.node.classname == "TCanvas" && !row.expanded && self.closed_canvas.is_none();
                if (preview_canvas || self.open_requested) && self.pending.is_none() {
                    let operation = if matches!(row.node.classname.as_str(), "TCanvas" | "TPad") { "canvas" } else { "list" };
                    reader.request(operation, &self.path())?;
                    self.pending = Some(Work::List { index: self.selected, open: self.open_requested });
                    self.open_requested = false;
                }
                if preview_canvas || self.open_requested || self.listing_selected() { View::Message("Reading ROOT data...".into()) } else { row.group_view() }
            }
            Kind::Other => View::Unsupported(row.node.classname.clone()),
            _ => {
                if self.pending.is_none() {
                    reader.request("plot", &self.path())?;
                    self.pending = Some(Work::Preview(self.selected));
                }
                View::Message("Reading ROOT data...".into())
            }
        };
        Ok(())
    }

    fn plot_key(&mut self, key: KeyCode) -> bool {
        self.notice.clear();
        if let Some(input) = &mut self.aspect_input {
            match key {
                KeyCode::Esc => self.aspect_input = None,
                KeyCode::Backspace => { input.pop(); }
                KeyCode::Char(ch) if input.len() < 32 => input.push(ch),
                KeyCode::Enter => {
                    let text = self.aspect_input.take().unwrap();
                    let text = text.trim();
                    if text.is_empty() || text.eq_ignore_ascii_case("auto") {
                        self.aspect = None;
                    } else {
                        let positive = |s: &str| s.trim().parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.0);
                        let ratio = match text.split_once(':') {
                            Some((w, h)) => positive(w).zip(positive(h)).map(|(w, h)| w / h),
                            None => positive(text),
                        };
                        match ratio.filter(|n| n.is_finite() && *n > 0.0) {
                            Some(n) => self.aspect = Some(n),
                            None => self.notice = "Use a positive aspect ratio such as 4:3, or auto.".into(),
                        }
                    }
                }
                _ => (),
            }
            return true;
        }
        if let View::Plot(history) = &mut self.view {
            if let Some(input) = &mut self.rebin_input {
                match key {
                    KeyCode::Char(c) if c.is_ascii_digit() && input.len() < 20 => input.push(c),
                    KeyCode::Backspace => { input.pop(); }
                    KeyCode::Esc => self.rebin_input = None,
                    KeyCode::Enter => {
                        let factor = input.parse().unwrap_or(0);
                        self.rebin_input = None;
                        if factor != 1 {
                            match history.last().unwrap().rebin(factor) {
                                Ok(rebinned) => { history.push(rebinned); self.plot_revision += 1; }
                                Err(error) => self.notice = error.into(),
                            }
                        }
                    }
                    _ => (),
                }
                return true;
            }
            match key {
                KeyCode::Char('r') => { self.rebin_input = Some(String::new()); return true; }
                KeyCode::Char(c @ ('u' | 'U')) => {
                    if history.len() > 1 {
                        history.truncate(if c == 'u' { history.len() - 1 } else { 1 });
                        self.plot_revision += 1;
                    }
                    return true;
                }
                _ => (),
            }
        }
        if !self.view.is_plot() {
            return false;
        }
        match key {
            KeyCode::Char('a') => self.aspect_input = Some(String::new()),
            KeyCode::Char('x') => self.scales.x = !self.scales.x,
            KeyCode::Char('y') => self.scales.y = !self.scales.y,
            KeyCode::Char('z') if matches!(self.view, View::Map(_)) => self.scales.z = !self.scales.z,
            KeyCode::Char('z') => self.notice = "Z controls the 2D histogram color scale.".into(),
            KeyCode::Char('0') => self.scales = Scales::default(),
            _ => return false,
        }
        true
    }

    pub fn prompt_open(&self) -> bool {
        self.save_input.is_some() || self.aspect_input.is_some() || self.rebin_input.is_some() || self.projection_input.is_some()
    }

    pub fn key(&mut self, key: KeyCode, page: usize, reader: &mut Reader, snapshot: impl FnOnce(SaveMode) -> Option<Frame>) -> io::Result<()> {
        if let Some(input) = &mut self.save_input {
            match key {
                KeyCode::Esc => self.save_input = None,
                KeyCode::Tab => input.mode = match input.mode {
                    SaveMode::Terminal => SaveMode::Root,
                    SaveMode::Root => SaveMode::Terminal,
                    SaveMode::Screenshot => SaveMode::Screenshot,
                },
                KeyCode::Backspace => { input.directory.pop(); }
                KeyCode::Char(c) if !c.is_control() => input.directory.push(c),
                KeyCode::Enter => {
                    let input = self.save_input.take().unwrap();
                    match input.save(reader, self) {
                        Ok(stem) => { self.pending = Some(Work::Save { refresh: false, stem }); self.notice = "Saving PNG...".into(); }
                        Err(error) => self.notice = error.to_string(),
                    }
                }
                _ => (),
            }
            return Ok(());
        }
        let screenshot = key == KeyCode::Char('S');
        let save_plot = key == KeyCode::Char('s') && self.view.is_plot() && self.file_info.is_none();
        if (screenshot || save_plot) && self.pending.is_none() && !self.prompt_open() {
            let mode = if screenshot { SaveMode::Screenshot } else { SaveMode::Terminal };
            self.save_input = snapshot(mode).map(|frame| SavePrompt { directory: String::new(), mode, frame });
            self.notice.clear();
            return Ok(());
        }
        if let Some(offset) = &mut self.file_info {
            self.notice.clear();
            match key {
                KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('I') => self.file_info = None,
                KeyCode::Down => *offset = offset.saturating_add(1),
                KeyCode::Up => *offset = offset.saturating_sub(1),
                _ => (),
            }
            return Ok(());
        }
        if self.projection_input.is_some() || self.projection.is_some() || (matches!(key, KeyCode::Char('p' | 'P')) && self.aspect_input.is_none()) {
            if self.projection_key(key) { return Ok(()); }
        }
        if self.plot_key(key) {
            return Ok(());
        }
        if key == KeyCode::Char('i') && !matches!(self.view, View::Unsupported(_)) && self.canvas().is_none() {
            self.show_stats = !self.show_stats;
            return Ok(());
        }
        if key == KeyCode::Char('I') { self.file_info = Some(0); return Ok(()); }
        if self.rows.is_empty() {
            return Ok(());
        }
        let last = self.rows.len() - 1;
        let before = self.selected;
        match key {
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => self.selected = (self.selected + 1).min(last),
            KeyCode::PageUp => self.selected = self.selected.saturating_sub(page),
            KeyCode::PageDown => self.selected = (self.selected + page).min(last),
            KeyCode::Home => self.selected = 0,
            KeyCode::End => self.selected = last,
            KeyCode::Left | KeyCode::Backspace | KeyCode::Esc if self.enter_closes_group() => self.set_group_open(false, reader)?,
            KeyCode::Left | KeyCode::Backspace | KeyCode::Esc => {
                let mut path = self.ancestors(self.selected);
                path.pop();
                if let Some(parent) = path.last() {
                    self.selected = *parent;
                }
            }
            KeyCode::Right if self.rows[self.selected].expanded => {
                if self.rows.get(self.selected + 1).is_some_and(|r| r.depth > self.rows[self.selected].depth) {
                    self.selected += 1;
                }
            }
            KeyCode::Enter | KeyCode::Right => {
                if self.rows[self.selected].node.kind == Kind::Container {
                    self.set_group_open(key == KeyCode::Right || !self.enter_closes_group(), reader)?;
                } else if self.pending.is_none() && matches!(self.view, View::Message(_)) {
                    self.preview(reader)?;
                }
            }
            _ => (),
        }
        if self.selected != before { self.select_current(reader)?; }
        Ok(())
    }

    // Return true only after a PNG has been written successfully.
    pub fn receive(&mut self, reply: Reply, reader: &mut Reader) -> io::Result<bool> {
        let Some(work) = self.pending.take() else { return Ok(false) };
        let index = match work {
            Work::Discard => { self.preview(reader)?; return Ok(false); }
            Work::List { index, .. } | Work::Preview(index) => index,
            Work::Save { refresh, stem } => {
                let result = match reply {
                    Reply::Png { directory, data, .. } => publish_png(directory.as_ref(), &stem, &data),
                    Reply::Error { error, .. } => Err(io::Error::other(error)),
                    _ => Err(io::Error::other("Expected a PNG from the reader.")),
                };
                let saved = result.is_ok();
                match result {
                    Ok(path) => {
                        if let Some(dir) = path.parent() { self.save_directory = dir.display().to_string(); }
                        self.notice = format!("Saved {}", path.display());
                    }
                    Err(error) => self.notice = error.to_string(),
                }
                if refresh || self.open_requested { self.preview(reader)?; }
                return Ok(saved);
            }
        };
        match reply {
            Reply::Listing { nodes, detail, canvas, .. } => {
                if self.rows[index].node.opens_manually() { self.rows[index].node.object_count = Some(nodes.len()); }
                if matches!(work, Work::List { open: true, .. }) {
                    self.expand(index, nodes, canvas);
                } else if index == self.selected && self.rows[index].node.classname == "TCanvas" {
                    self.closed_canvas = canvas.map(|preview| ClosedCanvas { preview, children: nodes });
                }
                self.rows[index].detail = Some(detail);
                self.view = self.rows[index].group_view();
            }
            Reply::Plot { histogram, .. } => {
                self.plot_revision += 1;
                self.scales = Scales::default();
                self.view = View::Plot(vec![histogram]);
            }
            Reply::Map { heatmap, .. } => {
                self.plot_revision += 1;
                self.scales = Scales::default();
                self.view = View::Map(heatmap);
            }
            Reply::Graph { graph, .. } => {
                self.plot_revision += 1;
                self.scales = Scales::default();
                self.view = View::Graph(graph);
            }
            Reply::Png { .. } => return Err(io::Error::other("Unexpected PNG from the reader.")),
            Reply::Error { unsupported: true, .. } => self.view = View::Unsupported(self.rows[index].node.classname.clone()),
            Reply::Error { error, .. } => self.view = View::Message(error),
        }
        if index != self.selected || self.open_requested {
            self.preview(reader)?;
        }
        Ok(false)
    }

    pub fn scroll_into_view(&mut self, height: usize) {
        self.offset = self.offset.min(self.selected).max((self.selected + 1).saturating_sub(height));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_stay_short_and_exact() {
        for (value, text) in [(0., "0"), (2048., "2048"), (-3., "-3"), (999_999_999_999_999., "999999999999999"), (2.5, "2.5")] {
            assert_eq!(entry_count(value), text);
        }
        for (value, text) in [(1e15, "1.000e15"), (3.4e25, "3.400e25"), (-1.2e20, "-1.200e20"), (f64::MAX, "1.798e308")] {
            assert_eq!(entry_count(value), text);
        }
    }

    #[test]
    fn rebin_history_preserves_edges_flow_variance_and_scales() {
        let original = Histogram {
            edges: vec![0., 1., 2., 4., 8., 9., 11., 15.], values: vec![1., -2., 3., 4., 5., 6., 7.],
            sumw2: vec![1., 1., 4., 9., 16., 25., 36., 49., 9.], entries: 20., underflow: -1., overflow: 3., ..Default::default()
        };
        let mut app = Browser::new(vec![]);
        app.view = View::Plot(vec![original.clone()]);
        let group = [KeyCode::Char('r'), KeyCode::Char('2'), KeyCode::Enter];
        for key in group { app.plot_key(key); }
        let View::Plot(h) = &app.view else { panic!() };
        assert_eq!(h[1].edges, [0., 2., 8., 11.]);
        assert_eq!(h[1].values, [-1., 7., 11.]);
        assert_eq!(h[1].sumw2, [1., 5., 25., 61., 58.]);
        assert_eq!((h[1].underflow, h[1].overflow, h[1].entries), (-1., 10., 20.));
        app.plot_key(KeyCode::Char('x'));
        for key in group { app.plot_key(key); }
        let View::Plot(h) = &app.view else { panic!() };
        assert_eq!((h[2].values[0], h[2].overflow), (6., 21.));
        app.plot_key(KeyCode::Char('u'));
        let View::Plot(h) = &app.view else { panic!() };
        assert_eq!(h.len(), 2);
        for key in group { app.plot_key(key); }
        app.plot_key(KeyCode::Char('U'));
        let View::Plot(h) = &app.view else { panic!() };
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].values, original.values);
        assert_eq!(h[0].edges, original.edges);
        assert_eq!(h[0].sumw2, original.sumw2);
        assert!(app.scales.x);
        app.plot_key(KeyCode::Char('0'));
        assert!(!app.scales.x);
        assert!(original.rebin(0).is_err() && original.rebin(8).is_err());
    }
}
