use serde::{Deserialize, Serialize};
use crate::ticks::AxisStyle;
use serde_json::{json, Value};
use std::env;
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Container,
    Histogram,
    Branch,
    Other,
}

#[derive(Deserialize)]
pub struct Node {
    pub key: Value,
    pub name: String,
    pub kind: Kind,
    pub classname: String,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Histogram {
    pub title: String,
    pub x_label: String,
    pub y_label: String,
    #[serde(default)]
    pub styles: [AxisStyle; 2],
    pub edges: Vec<f64>,
    pub values: Vec<f64>,
    pub entries: f64,
    pub stats: Option<AxisStats>,
    #[serde(default)]
    pub underflow: f64,
    #[serde(default)]
    pub overflow: f64,
    #[serde(default)]
    pub sumw2: Vec<f64>,
    pub finite: Option<u64>,
    #[serde(default)]
    pub skipped: u64,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
pub struct AxisStats {
    pub mean: f64,
    pub std_dev: f64,
}

#[derive(Deserialize, Serialize)]
pub struct Heatmap {
    pub title: String,
    pub x_label: String,
    pub y_label: String,
    pub z_label: String,
    #[serde(default)]
    pub styles: [AxisStyle; 3],
    pub x_edges: Vec<f64>,
    pub y_edges: Vec<f64>,
    #[serde(default)]
    pub values: Vec<f64>,
    pub occupied_zeros: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zero_errors: Vec<f64>,
    pub entries: f64,
    pub stats: [Option<AxisStats>; 2],
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Reply {
    Listing { nodes: Vec<Node>, detail: String, root_version: Option<String> },
    Plot { histogram: Histogram, binary_lengths: Option<[usize; 3]> },
    Map { heatmap: Heatmap, binary_values: Option<usize> },
    Saved { saved: String },
    Error { error: String },
}

pub struct Reader {
    child: Child,
    input: BufWriter<ChildStdin>,
    pub replies: Receiver<io::Result<Reply>>,
}

fn read_values(input: &mut impl BufRead, values: &mut Vec<f64>, count: usize) -> io::Result<()> {
    values.try_reserve_exact(count).map_err(io::Error::other)?;
    let mut buffer = [0u8; 32768];
    while values.len() < count {
        let bins = (count - values.len()).min(buffer.len() / 8);
        let bytes = &mut buffer[..bins * 8];
        input.read_exact(bytes)?;
        values.extend(bytes.chunks_exact(8).map(|b| f64::from_le_bytes(b.try_into().unwrap())));
    }
    Ok(())
}

fn read_reply(input: &mut impl BufRead) -> io::Result<Reply> {
    let mut header = String::new();
    if input.read_line(&mut header)? == 0 {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "The Python ROOT reader stopped before returning a reply."));
    }
    let mut reply: Reply = serde_json::from_str(&header).map_err(io::Error::other)?;
    if let Reply::Plot { histogram, binary_lengths: Some([edges, bins, variances]) } = &mut reply {
        if *bins == 0 || bins.checked_add(1) != Some(*edges) || (*variances != 0 && bins.checked_add(2) != Some(*variances))
            || !histogram.edges.is_empty() || !histogram.values.is_empty() || !histogram.sumw2.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "1D histogram dimensions do not match the bin count."));
        }
        read_values(input, &mut histogram.edges, *edges)?;
        read_values(input, &mut histogram.values, *bins)?;
        read_values(input, &mut histogram.sumw2, *variances)?;
    } else if let Reply::Map { heatmap, binary_values } = &mut reply {
        let nx = heatmap.x_edges.len().saturating_sub(1);
        let ny = heatmap.y_edges.len().saturating_sub(1);
        let count = binary_values.unwrap_or(heatmap.values.len());
        if count == 0 || nx.checked_mul(ny) != Some(count) || (binary_values.is_some() && !heatmap.values.is_empty()) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "2D histogram dimensions do not match the bin count."));
        }
        if binary_values.is_some() {
            read_values(input, &mut heatmap.values, count)?;
        }
    }
    Ok(reply)
}

fn directory_id(path: &Path) -> Option<(u64, u64)> {
    std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

fn reader_python() -> PathBuf {
    if let Some(python) = env::var_os("ROOT_BROWSER_PYTHON").filter(|path| !path.is_empty()) {
        return python.into();
    }
    let project_python = env::current_exe().ok().and_then(|exe| {
        let target = exe.ancestors().find(|dir| dir.ends_with("target"))?;
        let project = target.parent()?;
        if !project.join("Cargo.toml").is_file() { return None; }
        // Resolve the directory so imports use the native filesystem path. Resolving
        // bin/python itself would follow the interpreter symlink out of the venv.
        [".root-browser-venv", ".venv"].iter().find_map(|name| {
            let python = project.join(name).canonicalize().ok()?.join("bin/python");
            python.is_file().then_some(python)
        })
    });
    project_python.unwrap_or_else(|| PathBuf::from("python3"))
}

impl Reader {
    pub fn open(path: &Path, wake: Arc<mio::Waker>) -> io::Result<Self> {
        let python = reader_python();
        let mut command = Command::new(&python);
        if let Some(paths) = env::var_os("PYTHONPATH") {
            // A removed working directory has no absolute name. Keep the absolute library paths in that case.
            let cwd = env::current_dir().ok();
            let cwd_id = directory_id(Path::new("."));
            let libraries = env::split_paths(&paths).filter(|p| !p.as_os_str().is_empty()).filter_map(|p| {
                if p.is_absolute() { Some(p) } else { cwd.as_ref().map(|dir| dir.join(p)) }
            }).filter(|p| cwd_id.is_none() || directory_id(p) != cwd_id);
            command.env("PYTHONPATH", env::join_paths(libraries).map_err(io::Error::other)?);
        }
        if env::var_os("OPENBLAS_NUM_THREADS").is_none() {
            command.env("OPENBLAS_NUM_THREADS", "1");
        }
        let mut child = command
            .args(["-u", "-c", concat!("import sys\nsys.path[:] = [p for p in sys.path if p]\n", include_str!("export_png.py"), "\n",
                                        include_str!("root_reader.py"))])
            .arg(path)
            .arg(include_str!("root_canvas.py"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| io::Error::other(format!("Cannot start {}: {error}", python.display())))?;
        let input = BufWriter::new(child.stdin.take().unwrap());
        let output = child.stdout.take().unwrap();
        let (sender, replies) = mpsc::channel();
        thread::spawn(move || {
            let mut output = BufReader::new(output);
            loop {
                let reply = read_reply(&mut output);
                let stopped = reply.is_err();
                if sender.send(reply).is_err() || wake.wake().is_err() || stopped { return; }
            }
        });
        Ok(Self { child, input, replies })
    }

    pub fn request(&mut self, op: &str, path: &[Value]) -> io::Result<()> {
        let mut request = json!({ "op": op, "path": path });
        if op == "plot" { request["format"] = "f64le-v2".into(); }
        self.send(&request)
    }

    pub fn send(&mut self, request: &impl Serialize) -> io::Result<()> {
        serde_json::to_writer(&mut self.input, request)?;
        self.input.write_all(b"\n")?;
        self.input.flush()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn reads_binary_heatmap_and_next_reply() {
        let count = 4101; // Cross the 32 KiB read boundary.
        let header = json!({"binary_values": count, "heatmap": {
            "x_edges": (0..=count).collect::<Vec<_>>(), "y_edges": [0, 1], "entries": 1,
            "title": "", "x_label": "", "y_label": "", "z_label": "", "occupied_zeros": [], "stats": [null, null]
        }});
        let mut stream = format!("{header}\n").into_bytes();
        let start = stream.len();
        let values: Vec<_> = (0..count).map(|i| (i as f64 - 2000.0) * 0.125).collect();
        stream.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        assert_eq!(read_reply(&mut &stream[..start + 7]).err().unwrap().kind(), io::ErrorKind::UnexpectedEof);
        stream.extend_from_slice(b"{\"saved\":\"file.png\"}\n");
        let mut input = Cursor::new(stream);
        let Reply::Map { heatmap, .. } = read_reply(&mut input).unwrap() else { panic!("Expected TH2D"); };
        assert_eq!(heatmap.values, values);
        assert!(matches!(read_reply(&mut input), Ok(Reply::Saved { .. })));

        let mut wrong_count = header;
        wrong_count["binary_values"] = 1.into();
        assert_eq!(read_reply(&mut Cursor::new(wrong_count.to_string())).err().unwrap().kind(), io::ErrorKind::InvalidData);
    }
}
