//! Run the release viewer in isolated tmux sessions with the project's Python reader and ROOT.
//! Use cargo test --release --locked --test terminal -- --ignored.

use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::thread::sleep;
use std::time::{Duration, Instant};

#[path = "fuzz/monkey.rs"]
mod monkey;

struct Terminal {
    folder: PathBuf,
}

fn wait_until(seconds: u64, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < deadline {
        if done() { return true; }
        sleep(Duration::from_millis(20));
    }
    false
}

impl Terminal {
    fn new(test: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("root-browser-test-{}-{test}", process::id()));
        fs::DirBuilder::new().mode(0o700).create(&folder).unwrap();
        let terminal = Self { folder };
        fs::create_dir(terminal.folder.join("tmp")).unwrap();
        terminal
    }

    fn open(test: &str, sample: &str) -> Self {
        let terminal = Self::new(test);
        let folder = &terminal.folder;
        fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(sample), folder.join("sample.root")).unwrap();
        terminal.start("sample.root", &[]);
        terminal
    }

    fn start(&self, sample: &str, settings: &[&str]) {
        // Keep the shell open after the viewer exits. Otherwise tmux can stop a process that the viewer left behind.
        let script = r#"umask 027
            cd "$0" || exit 1
            : > reference
            before=$(stty -g) || exit 1
            HOME="$0" TMPDIR="$0/tmp" env "$@"
            result=$?
            [ "$before" = "$(stty -g)" ] || result="Terminal settings changed"
            echo "$result" > status
            sleep 60"#;
        let viewer = env!("CARGO_BIN_EXE_root-browser");
        let session = ["new-session", "-d", "-x", "104", "-y", "28", "sh", "-c", script, self.folder.to_str().unwrap()];
        self.tmux(&[&session[..], settings, &[viewer, sample]].concat());
        self.tmux(&["set", "-g", "status", "off"]);
    }

    fn map(test: &str) -> Self {
        let terminal = Self::open(test, "awkward-values.root");
        terminal.wait_for(&["> # map;1", "3x2 bins"]);
        terminal
    }

    fn command(&self) -> Command {
        let mut command = Command::new("timeout");
        command.args(["15s", "tmux", "-u", "-S"]).arg(self.folder.join("socket")).args(["-f", "/dev/null"]);
        command.env_remove("ROOT_BROWSER_SCREENSHOT_FG");
        command
    }

    fn tmux(&self, args: &[&str]) -> String {
        let result = self.command().args(args).output().expect("Cannot start tmux");
        assert!(result.status.success(), "tmux {args:?}: {}", String::from_utf8_lossy(&result.stderr));
        String::from_utf8(result.stdout).unwrap()
    }

    fn keys(&self, keys: &[&str]) {
        self.tmux(&[&["send-keys"], keys].concat());
    }

    fn wait_for(&self, labels: &[&str]) -> String {
        self.wait_for_frame(labels, &[], 30)
    }

    fn wait_for_frame(&self, labels: &[&str], absent: &[&str], seconds: u64) -> String {
        let mut frame = String::new();
        let found = wait_until(seconds, || {
            frame = self.tmux(&["capture-pane", "-p"]);
            assert!(!self.folder.join("status").exists(), "Viewer exited while waiting for {labels:?}\n{frame}");
            labels.iter().all(|label| frame.contains(label)) && absent.iter().all(|label| !frame.contains(label))
        });
        assert!(found, "Expected {labels:?} without {absent:?}\n{frame}");
        frame
    }

    fn expect_exit(&self) {
        let mut status = String::new();
        let exited = wait_until(30, || {
            status = fs::read_to_string(self.folder.join("status")).unwrap_or_default();
            status.ends_with('\n')
        });
        assert!(exited, "Viewer did not exit.\n{}", self.tmux(&["capture-pane", "-p"]));
        assert_eq!(status.trim(), "0");
    }

    fn check_png(&self, name: &str) {
        let image = fs::read(self.folder.join(name)).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(image.starts_with(b"\x89PNG\r\n\x1a\n") && image.ends_with(b"IEND\xaeB\x60\x82"), "Incomplete {name}");
        // A normal file gets mode 0640 under umask 027, unless the directory has a default ACL.
        let mode = |path: &str| fs::metadata(self.folder.join(path)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(name), mode("reference"), "{name}");
    }

    // A ROOT export runs in a subdirectory of TMPDIR.
    fn exporting(&self) -> bool {
        let temp = self.folder.join("tmp");
        fs::read_dir("/proc").unwrap().flatten().any(|p| fs::read_link(p.path().join("cwd")).is_ok_and(|cwd| cwd.starts_with(&temp)))
    }

    fn cancel_export(&self, closing: bool, name: &str) {
        self.keys(&["s", "Tab", "Enter"]);
        assert!(wait_until(30, || self.exporting()), "The ROOT process did not start in TMPDIR.");
        if closing {
            self.keys(&["q"]);
            self.wait_for(&["Saving PNG, then closing"]);
        }
        self.keys(&["C-c"]);
        self.expect_exit();
        assert!(!self.exporting(), "ROOT is still running.");
        let mut files = fs::read_dir(self.folder.join("tmp")).unwrap();
        assert!(files.next().is_none(), "An export left temporary files.");
        assert!(!self.folder.join(name).exists());
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.command().arg("kill-server").output();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
#[ignore = "Needs tmux and the Python reader."]
fn every_listed_name_opens() {
    let terminal = Terminal::open("names", "awkward-names.root");
    // The entry count distinguishes keys that look the same. ROOT lists the newest cycle first.
    let entries = [
        ("plain;1", 1), ("?nergie;1", 2), ("?nergie;1", 3), ("\u{e9}nergie;1", 4), ("a/b;1", 5), ("a;1", 6),
        ("pt:eta;1", 7), ("x;y;1", 8), ("with space;1", 9), ("cycle;2", 11), ("cycle;1", 10),
    ];
    for (name, count) in entries {
        terminal.wait_for(&[&format!("> # {name} "), "Temp?rature", "x  T [?C]", &format!("4 bins   Entries {count}")]);
        terminal.keys(&["Down"]);
    }
}

#[test]
#[ignore = "Needs tmux and the Python reader."]
fn a_literal_slash_does_not_select_a_nested_histogram() {
    let terminal = Terminal::map("slash");
    terminal.keys(&["Down", "Down", "Down"]);
    let frame = terminal.wait_for(&["> # a/b;1", "4 bins"]);
    assert!(frame.contains("Literal slash") && frame.contains("Entries 1"), "{frame}");
    terminal.keys(&["Down", "Enter"]);
    terminal.wait_for(&["> - a;1", "# b;1"]);
    terminal.keys(&["Down"]);
    terminal.wait_for(&["a;1/b;1", "Nested", "4 bins   Entries 2"]);
}

#[test]
#[ignore = "Needs tmux and the Python reader."]
fn an_empty_frame_does_not_hide_a_graph_on_a_log_pad() {
    let terminal = Terminal::map("layers");
    terminal.keys(&["Down", "Down"]);
    let frame = terminal.wait_for(&["> + limit;1", "Canvas preview"]);
    let data = frame.lines().filter(|line| !line.contains("scan")).map(|line| line.matches('*').count()).sum::<usize>();
    assert!(frame.contains("* scan") && data == 4, "{frame}");
}

#[test]
#[ignore = "Needs tmux and the Python reader."]
fn painted_frames_and_titles_do_not_hide_a_missing_annotation() {
    let terminal = Terminal::map("painted");
    terminal.keys(&["Down", "Down", "Down", "Down", "Down"]);
    let painted = terminal.wait_for(&["> + painted;1", "Canvas preview"]);
    assert!(!painted.contains("Omitted"), "{painted}");
    terminal.keys(&["Enter"]);
    terminal.wait_for(&["> - painted;1", "[TFrame]", "title [TPaveText]"]);
    terminal.keys(&["Enter", "Down"]);
    let annotated = terminal.wait_for(&["> + annotated;1", "Canvas preview"]);
    assert!(annotated.contains("Omitted TPaveText") && !annotated.contains("TFrame"), "{annotated}");
    terminal.keys(&["Down"]);
    let scans = terminal.wait_for(&["> + scans;1", "Canvas preview", "* A", "o B"]);
    assert!(!scans.contains("Omitted"), "{scans}");
    terminal.keys(&["Enter"]);
    terminal.wait_for(&["> - scans;1", "graphs [TMultiGraph]", "title [TPaveText]"]);
}

#[test]
#[ignore = "Needs tmux and the Python reader."]
fn a_uniform_integer_branch_has_equal_bars() {
    let terminal = Terminal::map("integers");
    terminal.keys(&["End"]);
    terminal.wait_for(&["> - counts;1", ". n"]);
    terminal.keys(&["Down"]);
    let frame = terminal.wait_for(&["counts;1/n", "Values 6100"]);
    let bars = frame.lines().filter_map(|line| line.split_once('|')).map(|(_, plot)| plot.matches('#').count());
    let rows: Vec<_> = bars.filter(|&n| n > 0).collect();
    assert!(frame.contains("61 bins") && rows.len() > 5 && rows[0] >= 61 && rows.iter().all(|&n| n == rows[0]), "{frame}");
}

#[test]
#[ignore = "Needs tmux and the Python reader."]
fn huge_counts_stay_readable() {
    let terminal = Terminal::map("large");
    terminal.keys(&["Down"]);
    let frame = terminal.wait_for(&["> # large;1", "Overflow "]);
    assert!(frame.contains("Overflow 3.400e25"), "{frame}");
}

#[test]
#[ignore = "Needs tmux and the Python reader."]
fn q_is_ordinary_input_in_every_prompt() {
    let terminal = Terminal::map("prompts");
    for (key, label) in [("a", "Aspect W:H"), ("s", "Terminal PNG directory"), ("S", "Screenshot directory")] {
        terminal.keys(&[key, "q"]);
        terminal.wait_for(&[label, "q_"]);
        terminal.keys(&["Escape"]);
        terminal.wait_for(&["Arrows browse"]);
    }
    terminal.keys(&["s", "Tab", "q"]);
    terminal.wait_for(&["ROOT PNG directory", "q_"]);
    terminal.keys(&["Escape"]);
    terminal.wait_for(&["Arrows browse"]);
    for (key, operation) in [("p", "Projection"), ("P", "Profile")] {
        terminal.keys(&[key]);
        terminal.wait_for(&[&format!("{operation} axis")]);
        terminal.keys(&["q", "x", "q", "1"]);
        terminal.wait_for(&[&format!("{operation} X"), "1_"]);
        terminal.keys(&["Escape"]);
        terminal.wait_for(&["Arrows browse"]);
    }
    terminal.keys(&["Down"]);
    terminal.wait_for(&["> # large;1", "4 bins"]);
    terminal.keys(&["i"]);
    let original = terminal.wait_for(&["[i] Hide stats", "Mean", "Std Dev", "4 bins", "Underflow"]);
    terminal.keys(&["C-q", "M-q", "C-s", "C-z", "M-x", "r", "q", "3"]);
    terminal.wait_for(&["Rebin group size: 3_"]);
    terminal.keys(&["Escape"]);
    assert_eq!(terminal.wait_for(&["Arrows browse"]), original);
    terminal.keys(&["r", "0", "Enter"]);
    terminal.wait_for(&["Use a group size", "4 bins"]);
    terminal.keys(&["r", "3"]);
    terminal.wait_for(&["Rebin group size: 3_"]);
    terminal.keys(&["Escape"]);
    assert_eq!(terminal.wait_for(&["Arrows browse"]), original);
}

#[test]
#[ignore = "Needs tmux and the Python reader."]
fn saved_files_respect_the_umask() {
    let terminal = Terminal::map("permissions");
    terminal.keys(&["s", "Enter"]);
    terminal.wait_for(&["Saved ", "map-terminal.png"]);
    terminal.check_png("map-terminal.png");
}

#[test]
#[ignore = "Needs tmux, the Python reader and ROOT."]
fn quitting_finishes_each_kind_of_save() {
    let cases = [
        (&["s", "Enter", "q"][..], "map-terminal.png"),
        (&["S", "Enter", "q"], "map-browser.png"),
        (&["s", "Tab", "Enter", "q"], "map.png"),
    ];
    for (keys, name) in cases {
        let terminal = Terminal::map(name);
        terminal.keys(keys);
        terminal.expect_exit();
        terminal.check_png(name);
    }
}

#[test]
#[ignore = "Needs tmux and the Python reader."]
fn a_failed_save_keeps_the_viewer_open() {
    let terminal = Terminal::map("failed");
    terminal.keys(&["s", "quiet plots", "Enter"]);
    terminal.wait_for(&["Saved ", "quiet plots/map-terminal.png"]);
    let long_path = terminal.folder.join("plots".repeat(20));
    fs::create_dir(&long_path).unwrap();
    let file = long_path.join("sample.root");
    fs::copy(terminal.folder.join("sample.root"), &file).unwrap();
    terminal.keys(&["s"]);
    terminal.tmux(&["send-keys", "-l", file.to_str().unwrap()]);
    terminal.keys(&["Enter", "q"]);
    let frame = terminal.wait_for(&["File exists", "3x2 bins", "COLZ  Map"]);
    assert!(frame.lines().any(|line| line.contains("File exists") && line.contains("/sample.root")), "{frame}");
    terminal.keys(&["s"]);
    terminal.wait_for(&["PNG directory", "quiet plots]_"]);
    terminal.keys(&["Escape"]);
    terminal.wait_for(&["Arrows browse"]);
    terminal.keys(&["s", "Enter"]);
    terminal.wait_for(&["Saved ", "quiet plots/map-terminal-2.png"]);
    terminal.check_png("quiet plots/map-terminal-2.png");
    terminal.keys(&["q"]);
    terminal.expect_exit();
}

#[test]
#[ignore = "Needs tmux and the Python reader."]
fn terminal_png_checks_padding_and_rounds_uncommon_ratios() {
    let terminal = Terminal::map("terminal-size");
    terminal.tmux(&["resize-window", "-x", "104", "-y", "75"]);
    terminal.keys(&["a", "95:3", "Enter", "s", "Enter"]);
    // A 71-row pane at 20 pixels per row fits before padding. The padded 45030 by 1422 image exceeds the limit.
    terminal.wait_for(&["exceed the PNG pixel limit"]);
    assert!(!terminal.folder.join("map-terminal.png").exists());
    let ratio = "1.4142";
    terminal.keys(&["a", ratio, "Enter", "s", "Enter"]);
    terminal.wait_for(&["Saved ", "map-terminal.png"]);
    terminal.check_png("map-terminal.png");
    let png = fs::read(terminal.folder.join("map-terminal.png")).unwrap();
    let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(png[20..24].try_into().unwrap());
    assert_eq!(width, (ratio.parse::<f64>().unwrap() * f64::from(height)).round() as u32);
}

#[test]
#[ignore = "Needs tmux, the Python reader and ROOT."]
fn a_rejected_canvas_size_cancels_the_pending_quit() {
    let terminal = Terminal::map("canvas-size");
    terminal.keys(&["a", "33:1", "Enter", "s", "Tab", "Enter", "q"]);
    terminal.wait_for(&["too few pixels for the ROOT axes"]);
    assert!(!terminal.folder.join("map.png").exists());
    terminal.keys(&["a", "auto", "Enter", "s", "Tab", "Enter", "q"]);
    terminal.expect_exit();
    terminal.check_png("map.png");
}

#[test]
#[ignore = "Needs tmux, the Python reader and ROOT."]
fn ctrl_c_stops_a_root_export() {
    for closing in [false, true] {
        let terminal = Terminal::map("interrupt");
        terminal.cancel_export(closing, "map.png");
    }
}

#[test]
#[ignore = "Needs tmux, the Python reader and ROOT."]
fn root_exports_survive_temporary_directory_cleanup() {
    let terminal = Terminal::map("cleaned");
    for name in ["map.png", "map-2.png"] {
        terminal.keys(&["s", "Tab", "Enter"]);
        terminal.wait_for(&["Saved ", name]);
        terminal.check_png(name);
        // The system can remove empty temporary directories while the viewer is idle.
        for entry in fs::read_dir(terminal.folder.join("tmp")).unwrap() {
            fs::remove_dir(entry.unwrap().path()).unwrap();
        }
    }
    terminal.cancel_export(false, "map-3.png");
}
