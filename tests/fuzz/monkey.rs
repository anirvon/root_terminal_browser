//! Exercise the viewer with random input or replay the JSON trace from a previous run.

use super::Terminal;
use rustix::fs::inotify::{self, CreateFlags, WatchFlags as Watch};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::mem::MaybeUninit;
use std::os::unix::fs::MetadataExt;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::process::{Command, Stdio};
use std::{env, fs};

#[path = "random.rs"]
mod random;
use random::Random;

const MODES: [&str; 4] = ["truecolor", "indexed", "basic", "monochrome"];
const KEYS: &[&str] = &["Up", "Down", "Left", "Right", "Home", "End", "PageUp", "PageDown", "Enter", "Escape", "Tab", "BSpace",
    "x", "y", "z", "0", "a", "i", "I", "r", "u", "U", "s", "S", "p", "P", "F1", "F9", "Space"];
// Exclude the quit key and characters that could take an export outside the test directory.
const TEXT: &str = "abcdefghijklmnoprstuvwxyz0123456789:-Δ測";

#[derive(Deserialize, Serialize)]
struct Trace {
    mode: String,
    events: Vec<Value>,
}

fn generate(seed: u64, steps: usize) -> Trace {
    let mut rng = Random(seed);
    let mode = MODES[rng.below(MODES.len())].to_owned();
    let letters: Vec<_> = TEXT.chars().collect();
    let (mut width, mut height) = (104, 28);
    let mut events = Vec::with_capacity(steps);
    for _ in 0..steps {
        events.push(match rng.below(12) {
            0 => {
                width = 24 + rng.below(157);
                height = 8 + rng.below(51);
                json!(["resize", width, height])
            }
            1..=2 => json!(["click", rng.below(3), 1 + rng.below(width), 1 + rng.below(height)]),
            3..=4 => {
                let text: String = (0..=rng.below(12)).map(|_| letters[rng.below(letters.len())]).collect();
                json!(["text", text])
            }
            _ => json!(["key", KEYS[rng.below(KEYS.len())]]),
        });
    }
    Trace { mode, events }
}

fn send(terminal: &Terminal, event: &Value) {
    // Validate replay data before passing any arguments to tmux.
    let in_range = |value: &Value, lo, hi| value.as_u64().is_some_and(|n| (lo..=hi).contains(&n));
    match event.as_array().map(Vec::as_slice).unwrap_or_default() {
        [kind, Value::String(key)] if kind == "key" && KEYS.contains(&key.as_str()) => terminal.keys(&[key]),
        [kind, Value::String(text)] if kind == "text" && (1..=12).contains(&text.chars().count()) && text.chars().all(|ch| TEXT.contains(ch)) => {
            terminal.tmux(&["send-keys", "-l", "--", text]);
        }
        [kind, w, h] if kind == "resize" && in_range(w, 24, 180) && in_range(h, 8, 58) => {
            terminal.tmux(&["resize-window", "-x", &w.to_string(), "-y", &h.to_string()]);
        }
        [kind, button, x, y] if kind == "click" && in_range(button, 0, 2) && in_range(x, 1, 180) && in_range(y, 1, 58) => {
            let report = format!("\x1b[<{button};{x};{y}M\x1b[<{button};{x};{y}m");
            terminal.tmux(&["send-keys", "-l", "--", &report]);
        }
        _ => panic!("Invalid monkey event: {event}"),
    }
}

// Watch both the inode and its name. A write or rename can leave the original contents intact.
fn with_unchanged_input(path: &Path, run: impl FnOnce()) {
    let name = path.file_name().unwrap().as_encoded_bytes();
    let fd = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).unwrap();
    let writes = Watch::MODIFY | Watch::ATTRIB | Watch::CLOSE_WRITE | Watch::DELETE_SELF | Watch::MOVE_SELF;
    inotify::add_watch(&fd, path, writes).unwrap();
    let parent = inotify::add_watch(&fd, path.parent().unwrap(), Watch::MOVE | Watch::CREATE | Watch::DELETE).unwrap();
    let snapshot = || {
        let m = fs::metadata(path).unwrap();
        (m.dev(), m.ino(), m.mode(), m.uid(), m.gid(), m.nlink(), m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec(), fs::read(path).unwrap())
    };
    let before = snapshot();
    let result = panic::catch_unwind(AssertUnwindSafe(run));
    assert!(before == snapshot(), "ROOT input contents or metadata changed");
    let mut buffer = [MaybeUninit::uninit(); 8192];
    let mut reader = inotify::Reader::new(fd, &mut buffer);
    loop {
        match reader.next() {
            Ok(event) if event.wd() == parent && event.file_name().is_some_and(|n| n.to_bytes() != name) => (),
            Ok(event) => panic!("ROOT input changed: {:?}", event.events()),
            Err(rustix::io::Errno::AGAIN) => break,
            Err(error) => panic!("Cannot read input watch: {error}"),
        }
    }
    if let Err(failure) = result { panic::resume_unwind(failure); }
}

#[test]
#[should_panic(expected = "CLOSE_WRITE")]
fn watch_detects_write_access_even_when_the_bytes_stay_the_same() {
    let terminal = Terminal::new("audit");
    let path = terminal.folder.join("input.root");
    fs::write(&path, b"original").unwrap();
    with_unchanged_input(&path, || {
        fs::OpenOptions::new().write(true).open(&path).unwrap();
    });
}

fn exercise(plan: &Trace, sent: &mut usize, frame: &mut String) {
    assert!(MODES.contains(&plan.mode.as_str()), "Invalid color mode: {}", plan.mode);
    let terminal = Terminal::new("monkey");
    let path = terminal.folder.join("monkey.root");
    // Use the same uproot fixture and interpreter settings as the other terminal tests.
    let python = env::var_os("ROOT_BROWSER_PYTHON").unwrap_or_else(|| ".root-browser-venv/bin/python".into());
    let fixture = Command::new(python).args(["tests/terminal_views.py", "--make-fixture"]).arg(&path).arg(&plan.mode)
        .stderr(Stdio::inherit()).output().unwrap();
    assert!(fixture.status.success(), "Cannot create ROOT fixture");
    let settings: Vec<String> = serde_json::from_slice(&fixture.stdout).expect("Invalid fixture settings");
    with_unchanged_input(&path, || {
        terminal.start("monkey.root", &settings.iter().map(String::as_str).collect::<Vec<_>>());
        *frame = terminal.wait_for_frame(&["5 bins", "Underflow"], &[], 60);
        for (index, event) in plan.events.iter().enumerate() {
            *sent = index + 1;
            send(&terminal, event);
            if index % 32 == 0 { *frame = terminal.tmux(&["capture-pane", "-p"]); }
        }
        // Leave a prompt, file information and a live projection. A bare Escape can consume the start of Home.
        terminal.tmux(&["resize-window", "-x", "104", "-y", "28"]);
        terminal.tmux(&["send-keys", "-l", &"\x1b[27u".repeat(3)]);
        terminal.keys(&["Home"]);
        *frame = terminal.wait_for_frame(&["> # first;1 [TH1D]", "Underflow"], &[], 90);
        terminal.keys(&["I"]);
        *frame = terminal.wait_for_frame(&["Header version", "Esc back"], &[], 15);
        terminal.keys(&["Escape"]);
        *frame = terminal.wait_for_frame(&["Underflow"], &["Header version"], 15);
        terminal.keys(&["C-c"]);
        terminal.expect_exit();
    });
}

fn random_number() -> u64 {
    let mut bytes = [0; 8];
    rustix::rand::getrandom(&mut bytes, rustix::rand::GetRandomFlags::empty()).unwrap();
    u64::from_ne_bytes(bytes)
}

fn run(seed: u64, mut plan: Trace) {
    println!("Monkey session (seed {seed}, {} events, {}).", plan.events.len(), plan.mode);
    let (mut sent, mut frame) = (0, String::new());
    if let Err(failure) = panic::catch_unwind(AssertUnwindSafe(|| exercise(&plan, &mut sent, &mut frame))) {
        plan.events.truncate(sent);
        fs::create_dir_all("test-artifacts").unwrap();
        let folder = Path::new("test-artifacts").join(format!("monkey-{seed}-{:016x}", random_number()));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("trace.json"), serde_json::to_vec_pretty(&plan).unwrap()).unwrap();
        fs::write(folder.join("last-frame.txt"), frame).unwrap();
        eprintln!("Replay with make monkey REPLAY={}/trace.json", folder.display());
        panic::resume_unwind(failure);
    }
    println!("Monkey session passed ({sent} events, {}).", plan.mode);
}

#[test]
#[ignore = "Run make monkey to set the seed, event count or replay trace."]
fn session() {
    let seed = env::var("ROOT_BROWSER_MONKEY_SEED").unwrap_or_else(|_| "1729".into()).parse().expect("Invalid seed");
    if let Some(path) = env::var_os("ROOT_BROWSER_MONKEY_REPLAY").filter(|s| !s.is_empty()) {
        let plan = serde_json::from_slice(&fs::read(path).expect("Cannot read trace")).expect("Invalid trace");
        return run(seed, plan);
    }
    let steps = env::var("ROOT_BROWSER_MONKEY_STEPS").unwrap_or_else(|_| "1000".into()).parse().expect("Invalid event count");
    assert!(steps > 0, "STEPS must be positive");
    run(seed, generate(seed, steps));
    if env::var_os("ROOT_BROWSER_MONKEY_ALL_MODES").is_some() {
        // The first draw selects the mode. Each extra session must be reproducible with its seed alone.
        let mut seen = [false; MODES.len()];
        seen[Random(seed).below(MODES.len())] = true;
        while seen.contains(&false) {
            let next = random_number();
            let mode = Random(next).below(MODES.len());
            if !seen[mode] {
                run(next, generate(next, steps));
                seen[mode] = true;
            }
        }
    }
}
