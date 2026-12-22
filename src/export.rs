use crate::browser::{Browser, StatsBox, View};
use crate::live::Operation;
use crate::plot::Axis;
use crate::reader::{Graph, Heatmap, Histogram, Reader, TempDir};
use rustix::fs::{linkat, renameat_with, AtFlags, RenameFlags, CWD};
use rustix::io::Errno;
use serde::Serialize;
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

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

fn png_foreground(mode: SaveMode, configured: Option<&OsStr>) -> io::Result<&str> {
    let (SaveMode::Screenshot, Some(color)) = (mode, configured) else { return Ok("#e5e5e5") };
    let color = color.to_str().unwrap_or_default();
    if color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(color);
    }
    Err(io::Error::new(io::ErrorKind::InvalidInput, "Set ROOT_BROWSER_SCREENSHOT_FG to a color such as '#21FF21'."))
}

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

fn without_cycle(name: &str) -> &str {
    match name.rsplit_once(';') {
        Some((name, cycle)) if !cycle.is_empty() && cycle.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => name,
    }
}

fn png_stem(name: &str, mode: SaveMode) -> String {
    let mut stem = String::new();
    let mut separator = false;
    for ch in without_cycle(name).chars() {
        if ch.is_alphanumeric() || matches!(ch, '_' | '.' | '-') {
            stem.push(ch);
            separator = false;
        } else if !separator {
            stem.push('_');
            separator = true;
        }
    }
    let mut stem: String = stem.trim_matches(['.', '_']).chars().take(60).collect();
    if stem.is_empty() { stem.push_str("histogram"); }
    stem.push_str(match mode { SaveMode::Terminal => "-terminal", SaveMode::Screenshot => "-browser", SaveMode::Root => "" });
    stem
}

fn publish_new(staged: &Path, path: &Path, data: &[u8]) -> io::Result<()> {
    match renameat_with(CWD, staged, CWD, path, RenameFlags::NOREPLACE) {
        Err(Errno::NOSYS | Errno::INVAL | Errno::NOTSUP | Errno::PERM | Errno::XDEV) => publish_via_link(staged, path, data),
        result => Ok(result?),
    }
}

fn publish_via_link(staged: &Path, path: &Path, data: &[u8]) -> io::Result<()> {
    match linkat(CWD, staged, CWD, path, AtFlags::empty()) {
        // AFS and EOS can reject a hard link between two directories on the same volume.
        Err(Errno::NOSYS | Errno::NOTSUP | Errno::PERM | Errno::XDEV) => (),
        result => return Ok(result?),
    }
    // Some mounts support neither operation. Exclusive creation still protects existing files.
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = file.write_all(data);
    if result.is_err() { let _ = fs::remove_file(path); }
    result
}

pub fn publish_png(directory: &Path, stem: &str, data: &[u8]) -> io::Result<PathBuf> {
    write_png(directory, stem, data).map_err(|error| io::Error::new(error.kind(), format!("{error} in {}", directory.display())))
}

// A private subdirectory keeps the staged image hidden and inherits the destination's default ACL.
fn write_png(directory: &Path, stem: &str, data: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(directory)?;
    let temp = TempDir::create(directory)?;
    let staged = temp.path().join("image.png");
    fs::write(&staged, data)?;
    let mut sequence = 1u64;
    loop {
        let suffix = if sequence == 1 { String::new() } else { format!("-{sequence}") };
        let path = directory.join(format!("{stem}{suffix}.png"));
        match publish_new(&staged, &path, data) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => sequence += 1,
            Err(error) => return Err(error),
        }
    }
}

impl SavePrompt {
    pub fn save(&self, reader: &mut Reader, app: &Browser) -> io::Result<String> {
        let directory = if self.directory.is_empty() { &app.save_directory } else { &self.directory };
        let object = app.rows.get(app.selected).map_or("empty", |row| row.node.name.as_str());
        let parent = app.heading.strip_suffix(object).unwrap_or_default();
        let projected_name;
        let (view, scales, show_stats, name) = if let (Some(live), View::Map(map)) = (&app.projection, &app.view) {
            let band = live.band;
            let path = without_cycle(&app.heading);
            let kind = if live.operation == Operation::Profile { "profile" } else { "proj" };
            projected_name = format!("{path}-{kind}{}-{}-{}", band.direction.axis(), band.first + 1, band.end(map));
            (&live.view, band.direction.projected_scales(app.scales), live.show_stats, projected_name.as_str())
        } else { (&app.view, app.scales, app.show_stats, app.heading.as_str()) };
        // Keep the full path in the PNG title. A slash in the object name is part of the file stem.
        let leaf = name.strip_prefix(parent).unwrap_or(name);
        if self.mode != SaveMode::Root {
            let (title, leaf) = match self.mode {
                SaveMode::Screenshot if app.file_info.is_some() => ("file-info", "file-info"),
                SaveMode::Screenshot if app.rows.is_empty() => ("empty", "empty"),
                _ => (name, leaf),
            };
            let configured = std::env::var_os("ROOT_BROWSER_SCREENSHOT_FG");
            let foreground = png_foreground(self.mode, configured.as_deref())?;
            reader.send(&serde_json::json!({"op": "save", "directory": directory, "name": title, "frame": self.frame, "foreground": foreground}))?;
            return Ok(png_stem(leaf, self.mode));
        }
        let stats_box = if show_stats { view.stats_box() } else { None };
        let content = match view {
            View::Plot(history) => Content::Histogram(history.last().unwrap()),
            View::Map(h) => Content::Map(h),
            View::Graph(g) => Content::Graph(g),
            View::Message(_) | View::Unsupported(_) => return Err(io::Error::other("Select a plot to save.")),
        };
        let axes = view.info(scales).unwrap().axes.map_err(io::Error::other)?;
        let stem = png_stem(leaf, self.mode);
        reader.send_canvas(&Canvas { op: "save", directory, name: &stem, content, axes, stats_box, aspect: app.aspect })?;
        Ok(stem)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn only_screenshots_use_the_configured_foreground() {
        let green = Some(OsStr::new("#21Ff21"));
        assert_eq!(png_foreground(SaveMode::Screenshot, green).unwrap(), "#21Ff21");
        assert_eq!(png_foreground(SaveMode::Screenshot, None).unwrap(), "#e5e5e5");
        assert_eq!(png_foreground(SaveMode::Terminal, green).unwrap(), "#e5e5e5");
        for color in ["", "invalid", "21FF21", "#21FF2", "#21FF21ff", "#21GG21", "#21FF21\n"] {
            let error = png_foreground(SaveMode::Screenshot, Some(OsStr::new(color))).unwrap_err();
            assert!(error.to_string().contains("ROOT_BROWSER_SCREENSHOT_FG"));
            assert_eq!(png_foreground(SaveMode::Terminal, Some(OsStr::new(color))).unwrap(), "#e5e5e5");
        }
    }

    #[test]
    fn png_names_keep_unicode_and_cannot_escape_the_destination() {
        assert_eq!(png_stem("énergie;123", SaveMode::Terminal), "énergie-terminal");
        assert_eq!(png_stem("a/b;1", SaveMode::Root), "a_b");
        assert_eq!(png_stem("../x;y;2", SaveMode::Screenshot), "x_y-browser");
        assert_eq!(png_stem("../...", SaveMode::Root), "histogram");
        assert_eq!(png_stem(&"測".repeat(64), SaveMode::Root), "測".repeat(60));
    }

    #[test]
    fn publishing_skips_files_and_symlinks_without_leaving_staging_files() {
        let dir = TempDir::create(&std::env::temp_dir()).unwrap();
        let first = publish_png(dir.path(), "map", b"first").unwrap();
        let link = dir.path().join("map-2.png");
        symlink(&first, &link).unwrap();
        let next = publish_png(dir.path(), "map", b"second").unwrap();
        assert_eq!(next, dir.path().join("map-3.png"));
        assert_eq!(fs::read(next).unwrap(), b"second");
        assert_eq!(fs::read(first).unwrap(), b"first");
        assert!(link.is_symlink());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
    }

    #[test]
    fn hard_link_fallback_uses_the_staged_file_and_preserves_existing_paths() {
        use std::os::unix::fs::MetadataExt;

        let dir = TempDir::create(&std::env::temp_dir()).unwrap();
        let staged = dir.path().join("image.png");
        let path = dir.path().join("map.png");
        fs::write(&staged, b"first").unwrap();
        publish_via_link(&staged, &path, b"first").unwrap();
        assert_eq!(fs::metadata(&path).unwrap().ino(), fs::metadata(&staged).unwrap().ino());
        assert_eq!(publish_via_link(&staged, &path, b"second").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).unwrap(), b"first");
    }

    #[test]
    fn publishing_across_filesystems_never_overwrites_a_file() {
        use std::os::unix::fs::MetadataExt;

        let dest = TempDir::create(&std::env::temp_dir()).unwrap();
        let device = fs::metadata(dest.path()).unwrap().dev();
        let staging = ["/dev/shm", "/tmp"].into_iter().filter_map(|path| TempDir::create(Path::new(path)).ok())
            .find(|temp| fs::metadata(temp.path()).unwrap().dev() != device);
        let Some(staging) = staging else { return }; // A second writable filesystem is optional.
        let staged = staging.path().join("image.png");
        let path = dest.path().join("map.png");
        fs::write(&staged, b"first").unwrap();
        publish_new(&staged, &path, b"first").unwrap();
        assert_eq!(publish_new(&staged, &path, b"second").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).unwrap(), b"first");
        let link = dest.path().join("alias.png");
        symlink(&path, &link).unwrap();
        assert_eq!(publish_new(&staged, &link, b"third").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert!(link.is_symlink());
        assert_eq!(fs::read(&path).unwrap(), b"first");
    }

    #[test]
    fn a_failed_save_names_the_directory() {
        let error = publish_png(Path::new("/dev/null/plots"), "map", b"").unwrap_err().to_string();
        assert!(error.contains("/dev/null/plots"), "{error}");
    }
}
