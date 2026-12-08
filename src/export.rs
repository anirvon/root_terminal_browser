use crate::browser::{Browser, StatsBox, View};
use crate::heatmap::map_axes;
use crate::plot::{one_axes, Axis};
use crate::reader::Reader;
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

pub struct SavePrompt {
    pub directory: String,
    pub terminal: bool,
    pub frame: Frame,
}

#[derive(Serialize)]
struct Canvas<'a, T> {
    op: &'static str,
    directory: &'a str,
    name: &'a str,
    histogram: &'a T,
    axes: Vec<Axis>,
    stats_box: Option<StatsBox>,
    aspect: Option<f64>,
}

impl SavePrompt {
    pub fn save(&self, reader: &mut Reader, app: &Browser) -> io::Result<()> {
        let directory = if self.directory.is_empty() { &app.save_directory } else { &self.directory };
        let name = app.heading.as_str();
        if self.terminal {
            return reader.send(&serde_json::json!({"op": "save", "directory": directory, "name": name, "frame": self.frame}));
        }
        let stats_box = if app.show_stats { app.view.stats_box() } else { None };
        match &app.view {
            View::Plot(history) => {
                let h = history.last().unwrap();
                let (x, y) = one_axes(h, app.scales).map_err(io::Error::other)?;
                reader.send(&Canvas { op: "save", directory, name, histogram: h, axes: vec![x, y], stats_box, aspect: app.aspect })
            }
            View::Map(h) => {
                let (x, y, z) = map_axes(h, app.scales).map_err(io::Error::other)?;
                reader.send(&Canvas { op: "save", directory, name, histogram: h, axes: vec![x, y, z], stats_box, aspect: app.aspect })
            }
            View::Message(_) => Err(io::Error::other("Select a histogram to save.")),
        }
    }
}
