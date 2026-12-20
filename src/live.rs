use crate::browser::{Browser, Scales, View};
use crate::plot::Axis;
use crate::projection::{profile, project, Direction};
use crate::reader::Heatmap;
use crossterm::event::KeyCode;
use std::ops::Range;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, PartialEq)]
pub enum Operation { Projection, Profile }

impl Operation {
    pub fn name(self) -> &'static str {
        match self { Self::Projection => "Projection", Self::Profile => "Profile" }
    }

    pub fn default_width(self, direction: Direction, map: &Heatmap, scales: Scales) -> usize {
        match self { Self::Projection => 1, Self::Profile => direction.visible_bins(map, scales).len() }
    }
}

pub struct ProjectionInput {
    pub operation: Operation,
    pub direction: Option<Direction>,
    pub digits: String,
    pub invalid: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Band {
    pub direction: Direction,
    pub first: usize,
    pub width: usize,
}

pub struct LiveProjection {
    pub operation: Operation,
    pub band: Band,
    pub view: View,
    pub follow_mouse: bool,
    pub show_stats: bool,
}

impl Direction {
    pub fn axis(self) -> char { if self == Self::X { 'X' } else { 'Y' } }
    pub fn summed_axis(self) -> char { if self == Self::X { 'Y' } else { 'X' } }

    pub fn edges(self, map: &Heatmap) -> &[f64] {
        if self == Self::X { &map.y_edges } else { &map.x_edges }
    }

    fn visible_bins(self, map: &Heatmap, scales: Scales) -> Range<usize> {
        let edges = self.edges(map);
        let log = if self == Self::X { scales.y } else { scales.x };
        let first = Axis::edges(edges, log).map_or(0, |axis| edges[1..].partition_point(|&v| v <= axis.low));
        first..edges.len() - 1
    }

    pub fn projected_scales(self, scales: Scales) -> Scales {
        Scales { x: if self == Self::X { scales.x } else { scales.y }, y: false, z: false }
    }
}

impl Band {
    fn centered(direction: Direction, width: usize, map: &Heatmap, scales: Scales) -> Self {
        let visible = direction.visible_bins(map, scales);
        let first = visible.start + visible.len().saturating_sub(width) / 2;
        Self { direction, first, width }
    }

    pub fn end(self, map: &Heatmap) -> usize { (self.first + self.width).min(self.direction.edges(map).len() - 1) }

    pub fn covers_axis(self, map: &Heatmap, scales: Scales) -> bool {
        let visible = self.direction.visible_bins(map, scales);
        self.first == visible.start && self.width >= visible.len()
    }

    pub fn label(self, map: &Heatmap) -> String {
        let (axis, first, last) = (self.direction.summed_axis(), self.first + 1, self.end(map));
        if first == last { format!("{axis} bin {first}") } else { format!("{axis} bins {first}-{last}") }
    }

    pub fn interval(self, map: &Heatmap, width: usize) -> String {
        let edges = self.direction.edges(map);
        let label = if self.direction == Direction::X { &map.y_label } else { &map.x_label };
        let (low, high) = (edges[self.first], edges[self.end(map)]);
        let mut interval = format!("[{low}, {high})");
        if interval.len() > 20 && root_axis::tick(low) != root_axis::tick(high) {
            interval = format!("[{}, {})", root_axis::tick(low), root_axis::tick(high));
        }
        if interval.len() + 2 + label.width() <= width { format!("{interval}  {label}") }
        else { format!("{} in {interval}", self.direction.summed_axis()) }
    }
}

impl Browser {
    pub fn update_band(&mut self, operation: Operation, band: Band) -> bool {
        let View::Map(map) = &self.view else { return false };
        if self.projection.as_ref().is_some_and(|live| live.operation == operation && live.band == band) { return false; }
        let view = match operation {
            Operation::Projection => project(map, band.direction, band.first, band.width).map(|h| View::Plot(vec![h])),
            Operation::Profile => profile(map, band.direction, band.first, band.width).map(|g| View::Graph(Box::new(g))),
        }.unwrap_or_else(|error| View::Message(error.into()));
        if let Some(live) = &mut self.projection {
            live.operation = operation;
            live.band = band;
            live.view = view;
        } else {
            self.projection = Some(LiveProjection { operation, band, view, follow_mouse: true, show_stats: self.show_stats });
        }
        self.notice.clear();
        true
    }

    pub fn projection_key(&mut self, key: KeyCode) -> bool {
        let View::Map(map) = &self.view else { return false };
        if matches!(key, KeyCode::Char('s' | 'I')) && self.projection_input.is_none() { return false; }
        self.notice.clear();
        let direction = match key {
            KeyCode::Char('x' | 'X') => Some(Direction::X),
            KeyCode::Char('y' | 'Y') => Some(Direction::Y),
            _ => None,
        };
        if let Some(input) = &mut self.projection_input {
            let operation = input.operation;
            if key == KeyCode::Esc {
                self.projection_input = None;
            } else if let Some(direction) = direction {
                input.direction = Some(direction);
                input.digits.clear();
                input.invalid = false;
            } else if let Some(direction) = input.direction {
                let digits = &mut input.digits;
                match key {
                    KeyCode::Char(c) if c.is_ascii_digit() && digits.len() < 20 => { digits.push(c); input.invalid = false; }
                    KeyCode::Backspace => { digits.pop(); input.invalid = false; }
                    KeyCode::Enter => {
                        let width = if digits.is_empty() { operation.default_width(direction, map, self.scales) } else { digits.parse().unwrap_or(0) };
                        if width == 0 || width >= direction.edges(map).len() {
                            input.invalid = true;
                            digits.clear();
                        } else {
                            let mut band = Band::centered(direction, width, map, self.scales);
                            if let Some(live) = &self.projection {
                                let full = operation == Operation::Profile && (band.covers_axis(map, self.scales) || live.band.covers_axis(map, self.scales));
                                if live.band.direction == direction && !full { band.first = live.band.first; }
                            }
                            self.projection_input = None;
                            self.update_band(operation, band);
                        }
                    }
                    _ => (),
                }
            }
            return true;
        }
        if let KeyCode::Char(c @ ('p' | 'P')) = key {
            let operation = if c == 'P' { Operation::Profile } else { Operation::Projection };
            if let Err(message) = crate::heatmap::map_axes(map, self.scales) {
                self.notice = message.into();
            } else if let Some(live) = self.projection.as_ref().filter(|live| live.operation != operation) {
                self.update_band(operation, live.band);
            } else {
                self.projection_input = Some(ProjectionInput { operation, direction: None, digits: String::new(), invalid: false });
            }
            return true;
        }
        let Some(live) = &mut self.projection else { return false };
        let operation = live.operation;
        let mut band = live.band;
        let visible = band.direction.visible_bins(map, self.scales);
        let full = operation == Operation::Profile && band.covers_axis(map, self.scales);
        match key {
            KeyCode::Esc | KeyCode::Backspace => self.projection = None,
            KeyCode::Char('i') => live.show_stats = !live.show_stats,
            KeyCode::Char(' ') => live.follow_mouse = !live.follow_mouse,
            KeyCode::Char(c) if c.is_ascii_digit() => {
                self.projection_input = Some(ProjectionInput { operation, direction: Some(band.direction), digits: c.to_string(), invalid: false });
            }
            _ => {
                let horizontal = band.direction == Direction::X;
                match key {
                    KeyCode::Home => band.first = visible.start,
                    KeyCode::End => band.first = visible.end - 1,
                    KeyCode::Up if horizontal => band.first += 1,
                    KeyCode::Right if !horizontal => band.first += 1,
                    KeyCode::Down if horizontal => band.first = band.first.saturating_sub(1),
                    KeyCode::Left if !horizontal => band.first = band.first.saturating_sub(1),
                    KeyCode::Char('+' | '=') => band.width = (band.width + 1).min(visible.end),
                    KeyCode::Char('-') => band.width = band.width.saturating_sub(1).max(1),
                    _ => {
                        let Some(axis) = direction else { return true };
                        if axis == band.direction { return true; }
                        let width = if full { axis.visible_bins(map, self.scales).len() } else { band.width.min(axis.edges(map).len() - 1) };
                        self.update_band(operation, Band::centered(axis, width, map, self.scales));
                        return true;
                    }
                }
                band.first = band.first.clamp(visible.start, visible.end - 1);
                if full && band.width == live.band.width { return true; }
                if operation == Operation::Profile && band.width >= visible.len() { band.first = visible.start; }
                self.update_band(operation, band);
            }
        }
        true
    }
}
