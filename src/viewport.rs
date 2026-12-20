use crossterm::cursor::MoveTo;
use crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use crossterm::queue;
use crossterm::style::{Attribute, Print, SetAttribute};
use crossterm::terminal::{Clear, ClearType};
use std::io::{self, Write};
use std::ops::Range;
use unicode_width::UnicodeWidthChar;

// Keep the chart layout in logical cells. Reserve an edge for each scrollbar that fits.
#[derive(Default)]
struct ScrollAxis {
    total: usize,
    visible: usize,
    offset: usize,
}

impl ScrollAxis {
    fn resize(&mut self, visible: usize, minimum: usize) {
        self.visible = visible;
        self.total = minimum.max(visible);
        self.offset = self.offset.min(self.limit());
    }

    fn limit(&self) -> usize { self.total - self.visible }

    fn scroll(&mut self, delta: isize) {
        self.offset = self.offset.saturating_add_signed(delta).min(self.limit());
    }

    fn reveal(&mut self, cell: usize) {
        self.offset = self.offset.clamp((cell + 1).saturating_sub(self.visible), cell).min(self.limit());
    }

    fn thumb(&self) -> Range<usize> {
        let length = (self.visible * self.visible / self.total).clamp(1, self.visible);
        let start = self.offset * (self.visible - length) / self.limit().max(1);
        start..start + length
    }

    fn grab(&mut self, cell: usize) -> Option<usize> {
        let thumb = self.thumb();
        if thumb.contains(&cell) { return Some(cell - thumb.start); }
        self.scroll(if cell < thumb.start { -(self.visible as isize) } else { self.visible as isize });
        None
    }

    fn drag(&mut self, cell: usize, grip: usize) {
        let travel = self.visible - self.thumb().len();
        if travel > 0 {
            self.offset = (cell.saturating_sub(grip).min(travel) * self.limit() + travel / 2) / travel;
        }
    }
}

#[derive(Default)]
pub struct Viewport {
    x: ScrollAxis,
    y: ScrollAxis,
    horizontal: bool,
    vertical: bool,
    drag: Option<(bool, usize)>,
}

impl Viewport {
    pub fn resize(&mut self, size: (u16, u16)) {
        let (width, height) = (usize::from(size.0.max(1)), usize::from(size.1.max(1)));
        let horizontal = width < 50 || (width == 50 && height < 15);
        let vertical = height < 15 || (height == 15 && width < 50);
        self.horizontal = horizontal && height > 1;
        self.vertical = vertical && width > 1;
        self.x.resize(width - usize::from(self.vertical), 50);
        self.y.resize(height - usize::from(self.horizontal), 15);
        self.drag = None;
    }

    pub fn size(&self) -> (u16, u16) { (self.x.total as u16, self.y.total as u16) }
    pub fn clipped(&self) -> bool { self.x.limit() > 0 || self.y.limit() > 0 }

    pub fn logical_cell(&self, event: MouseEvent) -> Option<(usize, usize)> {
        let (x, y) = (usize::from(event.column), usize::from(event.row));
        (x < self.x.visible && y < self.y.visible).then_some((self.x.offset + x, self.y.offset + y))
    }

    pub fn contains(&self, x: usize, y: usize) -> bool {
        (self.x.offset..self.x.offset + self.x.visible).contains(&x) && (self.y.offset..self.y.offset + self.y.visible).contains(&y)
    }

    pub fn reveal(&mut self, x: Option<usize>, y: usize) {
        if let Some(column) = x { self.x.reveal(column); }
        self.y.reveal(y);
    }

    pub fn arrow(&mut self, key: KeyCode) -> bool {
        if !self.clipped() { return false; }
        match key {
            KeyCode::Left => self.x.scroll(-1),
            KeyCode::Right => self.x.scroll(1),
            KeyCode::Up => self.y.scroll(-1),
            KeyCode::Down => self.y.scroll(1),
            _ => return false,
        }
        true
    }

    pub fn mouse(&mut self, event: MouseEvent) -> bool {
        if !self.clipped() || event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) { return false; }
        let (x, y) = (usize::from(event.column), usize::from(event.row));
        let on_horizontal = self.horizontal && y == self.y.visible && x < self.x.visible;
        let on_vertical = self.vertical && x == self.x.visible && y < self.y.visible;
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) if on_horizontal => self.drag = self.x.grab(x).map(|grip| (true, grip)),
            MouseEventKind::Down(MouseButton::Left) if on_vertical => self.drag = self.y.grab(y).map(|grip| (false, grip)),
            MouseEventKind::Drag(MouseButton::Left) => match self.drag {
                Some((true, grip)) => self.x.drag(x, grip),
                Some((false, grip)) => self.y.drag(y, grip),
                None => return false,
            },
            MouseEventKind::Up(_) => { self.drag = None; return false; }
            MouseEventKind::ScrollLeft => self.x.scroll(-3),
            MouseEventKind::ScrollRight => self.x.scroll(3),
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let axis = if on_horizontal || self.y.limit() == 0 { &mut self.x } else { &mut self.y };
                axis.scroll(if event.kind == MouseEventKind::ScrollUp { -3 } else { 3 });
            }
            _ => return false,
        }
        true
    }

    // The screen emits only absolute cursor positions, SGR styles, clear-screen commands and UTF-8 text.
    // Translate the positions and clip the text. Preserve the style changes even when they are off screen.
    pub fn paint(&self, frame: &[u8], out: &mut impl Write) -> io::Result<()> {
        queue!(out, SetAttribute(Attribute::Reset), Clear(ClearType::All))?;
        let text = std::str::from_utf8(frame).map_err(io::Error::other)?;
        let (mut x, mut y) = (0, 0);
        for run in text.split('\x1b').skip(1) {
            let Some(end) = run.find(|c: char| c.is_ascii_alphabetic()) else { continue; };
            let (command, rest) = run.split_at(end);
            let (kind, value) = rest.split_at(1);
            match kind {
                "H" => {
                    if let Some((row, column)) = command.trim_start_matches('[').split_once(';') {
                        y = row.parse::<usize>().unwrap_or(1).saturating_sub(1);
                        x = column.parse::<usize>().unwrap_or(1).saturating_sub(1);
                    }
                }
                "m" => write!(out, "\x1b{command}m")?,
                _ => (),
            }
            if !value.is_empty() {
                if (self.y.offset..self.y.offset + self.y.visible).contains(&y) {
                    self.paint_text(out, x, y - self.y.offset, value)?;
                }
                x += value.chars().map(|ch| ch.width().unwrap_or(0)).sum::<usize>();
            }
        }
        queue!(out, SetAttribute(Attribute::Reset))?;
        if self.horizontal {
            let thumb = self.x.thumb();
            queue!(out, MoveTo(0, self.y.visible as u16), SetAttribute(Attribute::Dim), Print("-".repeat(thumb.start)),
                   SetAttribute(Attribute::Reset), SetAttribute(Attribute::Reverse), Print("#".repeat(thumb.len())),
                   SetAttribute(Attribute::Reset), SetAttribute(Attribute::Dim), Print("-".repeat(self.x.visible - thumb.end)))?;
        }
        if self.vertical {
            let thumb = self.y.thumb();
            for i in 0..self.y.visible {
                let (style, mark) = if thumb.contains(&i) { (Attribute::Reverse, '#') } else { (Attribute::Dim, '|') };
                queue!(out, MoveTo(self.x.visible as u16, i as u16), SetAttribute(Attribute::Reset), SetAttribute(style), Print(mark))?;
            }
        }
        queue!(out, SetAttribute(Attribute::Reset))
    }

    fn paint_text(&self, out: &mut impl Write, mut x: usize, row: usize, value: &str) -> io::Result<()> {
        let left = self.x.offset;
        let right = left + self.x.visible;
        if x >= right { return Ok(()); }
        let mut clipped = String::new();
        let column = x.saturating_sub(left);
        let mut last_visible = false;
        for ch in value.chars() {
            let width = ch.width().unwrap_or(0);
            if width == 0 {
                if last_visible { clipped.push(ch); }
                continue;
            }
            if x >= right { break; }
            last_visible = x >= left && x + width <= right;
            if last_visible { clipped.push(ch); }
            else if x + width > left { clipped.push(' '); } // Show a blank for half of a wide character.
            x += width;
        }
        if !clipped.is_empty() { queue!(out, MoveTo(column as u16, row as u16), Print(clipped))?; }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_characters_at_view_edges_keep_their_columns() {
        let mut view = Viewport::default();
        view.resize((5, 3));
        view.x.scroll(1);
        let mut output = Vec::new();
        view.paint_text(&mut output, 0, 0, "測e\u{301}字次").unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "\x1b[1;1H e\u{301}字");
        let mut output = Vec::new();
        view.paint_text(&mut output, 2, 0, "ab字").unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "\x1b[1;2Hab ");
    }
}
