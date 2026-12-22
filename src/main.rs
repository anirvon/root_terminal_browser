mod browser;
mod canvas;
mod graph;
mod plot;
mod projection;
mod live;
mod reader;
mod rebin;
mod heatmap;
mod screen;
mod ticks;
mod export;
mod viewport;

#[cfg(test)]
#[path = "../tests/fuzz/render.rs"]
mod render_fuzz;

use browser::{Browser, Work};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::{execute, style::Print, terminal::{self, Clear, ClearType}};
use mio::{unix::SourceFd, Events, Interest, Poll, Token, Waker};
use reader::{Reader, Reply};
use screen::Screen;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM, SIGWINCH};
use signal_hook_mio::v1_0::Signals;
use std::env;
use std::io::{self, IsTerminal};
use std::os::fd::AsRawFd;
use std::path::Path;
use std::process::ExitCode;
use std::sync::{mpsc::{self, TryRecvError}, Arc};
use std::time::{Duration, Instant};

const BANNER: &str = concat!("ROOT browser v", env!("CARGO_PKG_VERSION"));
const USAGE: &str = "Usage: root-browser FILE.root\n       root-browser --version\n\n\
    Browse ROOT directories, canvases, TTrees, graphs, and 1D and 2D histograms.\n\
    Use arrows to browse. Press Enter to open or close a group. Left, Backspace or Esc closes it or selects its parent.\n\
    Select a TCanvas to preview its pads together. Press Enter or Right to list its contents.\n\
    Select a TProfile to see bin means and errors. On a 2D histogram, press p for a projection or P for a profile.\n\
    Press Backspace or Esc to return to the map. Press s to save a plot, Shift+S to save a screenshot, or q to quit.\n\
    In a small window, use Shift+arrows or drag the scrollbars to see the rest of the view.";

fn reader_stopped() -> io::Error {
    io::Error::other("The Python ROOT reader stopped before it could return the result.")
}

const TERMINAL: Token = Token(0);

fn wait_for_work(poll: &mut Poll, events: &mut Events, timeout: Option<Duration>) -> io::Result<bool> {
    match poll.poll(events, timeout) {
        Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(true),
        result => {
            result?;
            Ok(!events.iter().any(|e| e.token() == TERMINAL && (e.is_read_closed() || e.is_error())))
        }
    }
}

struct OpeningNotice;

impl OpeningNotice {
    fn show() -> io::Result<Self> {
        let notice = Self;
        let text = "Opening ROOT file...";
        let width = terminal::size().map_or(text.len(), |(columns, _)| usize::from(columns));
        execute!(io::stdout(), Print(&text[..text.len().min(width)]))?;
        Ok(notice)
    }
}

impl Drop for OpeningNotice {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), Print("\r"), Clear(ClearType::CurrentLine));
    }
}

fn browse(path: &Path) -> io::Result<()> {
    const SIGNAL: Token = Token(1);
    const WORK: Token = Token(2);
    let path = path.canonicalize().map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other("Open the browser in an interactive terminal."));
    }
    let mut poll = Poll::new()?;
    let mut signals = Signals::new([SIGWINCH, SIGTERM, SIGHUP, SIGINT])?;
    poll.registry().register(&mut signals, SIGNAL, Interest::READABLE)?;
    poll.registry().register(&mut SourceFd(&io::stdin().as_raw_fd()), TERMINAL, Interest::READABLE)?;
    let mut events = Events::with_capacity(3);
    let wake = Arc::new(Waker::new(poll.registry(), WORK)?);
    let mut reader = Reader::open(&path, Arc::clone(&wake))?;
    let notice_at = Instant::now() + Duration::from_millis(500);
    let mut opening_notice = None;
    let listing = loop {
        if signals.pending().any(|s| matches!(s, SIGTERM | SIGHUP | SIGINT)) { return Ok(()); }
        match reader.replies.try_recv() {
            Ok(reply) => break reply?,
            Err(TryRecvError::Disconnected) => return Err(reader_stopped()),
            Err(TryRecvError::Empty) => (),
        }
        let timeout = opening_notice.is_none().then(|| notice_at.saturating_duration_since(Instant::now()));
        if timeout == Some(Duration::ZERO) {
            opening_notice = Some(OpeningNotice::show()?);
        }
        if !wait_for_work(&mut poll, &mut events, timeout.filter(|t| !t.is_zero()))? { return Ok(()); }
    };
    drop(opening_notice);
    let (nodes, version) = match listing {
        Reply::Listing { nodes, root_version, .. } => (nodes, root_version.unwrap_or_else(|| "unknown".into())),
        Reply::Error { error, .. } => return Err(io::Error::other(error)),
        _ => return Err(io::Error::other("Expected the list of ROOT objects.")),
    };
    let mut app = Browser::new(nodes);
    let mut screen = Screen::enter()?;
    // Crossterm can stay inside read() on a closed pty. The main thread monitors the terminal independently.
    let (sender, input) = mpsc::sync_channel(16);
    let input_wake = Arc::clone(&wake);
    std::thread::spawn(move || loop {
        let event = event::read();
        let stopped = event.is_err();
        if sender.send(event).is_err() || input_wake.wake().is_err() || stopped { break; }
    });
    app.select_current(&mut reader)?;
    let mut size = terminal::size()?;
    let mut redraw = true;
    let mut quit_after_save = false;
    loop {
        for signal in signals.pending() {
            if matches!(signal, SIGTERM | SIGHUP | SIGINT) { return Ok(()); }
            let new_size = terminal::size()?;
            if size != new_size { size = new_size; redraw = true; }
        }
        match reader.replies.try_recv() {
            Ok(reply) => {
                let saved = app.receive(reply?, &mut reader)?;
                if quit_after_save && saved { break; }
                quit_after_save = false;
                redraw = true;
                continue; // One poll notification can cover several replies.
            }
            Err(TryRecvError::Disconnected) => return Err(reader_stopped()),
            Err(TryRecvError::Empty) => (),
        }
        if redraw {
            screen.draw(&mut app, &path.to_string_lossy(), &version, size)?;
            redraw = false;
        }
        let event = match input.try_recv() {
            Ok(event) => event?,
            Err(TryRecvError::Empty) => {
                if !wait_for_work(&mut poll, &mut events, None)? { break; }
                continue;
            }
            Err(TryRecvError::Disconnected) => return Err(io::Error::other("The terminal input reader stopped.")),
        };
        match event {
            Event::Key(key) if key.kind == KeyEventKind::Press || key.kind == KeyEventKind::Repeat => {
                if key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL { break; }
                if quit_after_save { continue; }
                if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) { continue; }
                if key.modifiers == KeyModifiers::SHIFT && screen.viewport.arrow(key.code) {
                    screen.present()?;
                    continue;
                }
                if key.code == KeyCode::Char('q') && !app.prompt_open() {
                    if !matches!(app.pending, Some(Work::Save { .. })) { break; }
                    quit_after_save = true;
                    app.notice = "Saving PNG, then closing. Ctrl+C cancels the save.".into();
                    redraw = true;
                    continue;
                }
                app.key(key.code, app.page_rows, &mut reader, |mode| screen.snapshot(mode))?;
                redraw = true;
            }
            Event::Mouse(mouse) if screen.viewport.mouse(mouse) => screen.present()?,
            Event::Mouse(mouse) if !quit_after_save && screen.projection_mouse(&mut app, mouse) => redraw = true,
            Event::Resize(width, height) if size != (width, height) => {
                size = (width, height);
                redraw = true;
            }
            _ => (),
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let mut file = args.next();
    if file.as_deref().is_some_and(|arg| arg == "--version" || arg == "-V") {
        println!("{BANNER}");
        return ExitCode::SUCCESS;
    }
    if file.as_deref().is_some_and(|arg| arg == "--help" || arg == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if file.as_deref().is_some_and(|arg| arg == "--") {
        file = args.next();
    }
    let Some(path) = file.filter(|_| args.next().is_none()) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match browse(Path::new(&path)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let message: String = error.to_string().chars().map(|ch| if ch.is_control() { ' ' } else { ch }).collect();
            eprintln!("root-browser: {message}");
            ExitCode::FAILURE
        }
    }
}
