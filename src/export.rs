use crate::browser::{Browser, StatsBox, View};
use crate::live::Operation;
use crate::plot::Axis;
use crate::reader::{Graph, Heatmap, Histogram, Reader};
use serde::Serialize;
use std::io;

#[derive(Serialize)]
pub struct Frame {
    pub columns: u16,
    pub rows: u16,
    pub ansi: String,
    pub crop: [usize; 4],
    pub aspect: Option<f64>,
    pub cell_aspect: f64,
}

#[derive(Clone, Copy, PartialEq)]
pub enum SaveMode { Terminal, Root, Screenshot }

pub struct SavePrompt {
    pub directory: String,
    pub mode: SaveMode,
    pub frame: Frame,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Content<'a> {
    Histogram(&'a Histogram),
    #[serde(rename = "histogram")]
    Map(&'a Heatmap),
    Graph(&'a Graph),
}

#[derive(Serialize)]
struct Canvas<'a> {
    op: &'static str,
    directory: &'a str,
    name: &'a str,
    #[serde(flatten)]
    content: Content<'a>,
    axes: Vec<Axis>,
    stats_box: Option<StatsBox>,
    aspect: Option<f64>,
}

impl SavePrompt {
    pub fn save(&self, reader: &mut Reader, app: &Browser) -> io::Result<()> {
        let directory = if self.directory.is_empty() { &app.save_directory } else { &self.directory };
        let projected_name;
        let (view, scales, show_stats, name) = if let (Some(live), View::Map(map)) = (&app.projection, &app.view) {
            let band = live.band;
            let path = match app.heading.rsplit_once(';') {
                Some((path, cycle)) if cycle.parse::<u32>().is_ok() => path,
                _ => app.heading.as_str(),
            };
            let kind = if live.operation == Operation::Profile { "profile" } else { "proj" };
            projected_name = format!("{path}-{kind}{}-{}-{}", band.direction.axis(), band.first + 1, band.end(map));
            (&live.view, band.direction.projected_scales(app.scales), live.show_stats, projected_name.as_str())
        } else { (&app.view, app.scales, app.show_stats, app.heading.as_str()) };
        if self.mode != SaveMode::Root {
            let name = match self.mode {
                SaveMode::Screenshot if app.file_info.is_some() => "file-info",
                SaveMode::Screenshot if app.rows.is_empty() => "empty",
                _ => name,
            };
            return reader.send(&serde_json::json!({
                "op": "save", "directory": directory, "name": name, "frame": self.frame, "screenshot": self.mode == SaveMode::Screenshot
            }));
        }
        let stats_box = if show_stats { view.stats_box() } else { None };
        let content = match view {
            View::Plot(history) => Content::Histogram(history.last().unwrap()),
            View::Map(h) => Content::Map(h),
            View::Graph(g) => Content::Graph(g),
            View::Message(_) | View::Unsupported(_) => return Err(io::Error::other("Select a plot to save.")),
        };
        let axes = view.info(scales).unwrap().axes.map_err(io::Error::other)?;
        reader.send(&Canvas { op: "save", directory, name, content, axes, stats_box, aspect: app.aspect })
    }
}
