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
    Graph,
    Branch,
    Other,
}

#[derive(Deserialize)]
pub struct Node {
    pub key: Value,
    pub name: String,
    pub kind: Kind,
    pub classname: String,
    pub object_count: Option<usize>,
}

impl Node {
    pub fn opens_manually(&self) -> bool {
        self.kind == Kind::Container && matches!(self.classname.as_str(), "TDirectory" | "TDirectoryFile" | "TCanvas")
    }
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

// A profile has a fixed bin range even when the first or last bins are empty.
#[derive(Deserialize, Serialize)]
pub struct ProfileInfo {
    pub edges: Vec<f64>,
    pub entries: f64,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Graph {
    pub classname: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<ProfileInfo>,
    pub title: String,
    pub x_label: String,
    pub y_label: String,
    pub styles: [AxisStyle; 2],
    pub stats: [Option<AxisStats>; 2],
    pub skipped: u64,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub ex_low: Vec<f64>,
    pub ex_high: Vec<f64>,
    pub ey_low: Vec<f64>,
    pub ey_high: Vec<f64>,
}

#[derive(Default, Deserialize, Serialize)]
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
    // The binary projection data belongs to the viewer. A ROOT export of the map uses the regular cells only.
    #[serde(skip)]
    pub flows: Vec<f64>,
    #[serde(skip)]
    pub sumw2: Vec<f64>,
    #[serde(default, skip_serializing)]
    pub total_weight: Option<f64>,
    #[serde(default, skip_serializing)]
    pub total_weight_squared: Option<f64>,
    #[serde(default, skip_serializing)]
    pub is_float: bool,
    pub occupied_zeros: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zero_errors: Vec<f64>,
    pub entries: f64,
    pub stats: [Option<AxisStats>; 2],
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Reply {
    Listing { nodes: Vec<Node>, detail: String, root_version: Option<String>, canvas: Option<Box<crate::canvas::Canvas>> },
    Plot { histogram: Histogram, binary_lengths: Option<[usize; 3]> },
    Map { heatmap: Heatmap, binary_values: Option<usize>, projection_lengths: Option<[usize; 2]> },
    Graph { graph: Box<Graph>, binary_lengths: Option<[usize; 6]> },
    Saved { saved: String },
    Error { error: String, #[serde(default)] unsupported: bool },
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
    } else if let Reply::Map { heatmap, binary_values, projection_lengths } = &mut reply {
        let nx = heatmap.x_edges.len().saturating_sub(1);
        let ny = heatmap.y_edges.len().saturating_sub(1);
        let count = binary_values.unwrap_or(heatmap.values.len());
        if count == 0 || nx.checked_mul(ny) != Some(count) || (binary_values.is_some() && !heatmap.values.is_empty()) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "2D histogram dimensions do not match the bin count."));
        }
        let [flows, variances] = projection_lengths.unwrap_or([0, 0]);
        if (projection_lengths.is_some() && binary_values.is_none()) || (flows != 0 && flows != 2 * (nx + ny))
            || (variances != 0 && (nx + 2).checked_mul(ny + 2) != Some(variances)) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "2D projection arrays do not match the bin count."));
        }
        if binary_values.is_some() {
            read_values(input, &mut heatmap.values, count)?;
            read_values(input, &mut heatmap.flows, flows)?;
            read_values(input, &mut heatmap.sumw2, variances)?;
        }
    } else if let Reply::Graph { graph, binary_lengths } = &mut reply {
        let g = graph.as_mut();
        let columns = [&mut g.x, &mut g.y, &mut g.ex_low, &mut g.ex_high, &mut g.ey_low, &mut g.ey_high];
        let sizes = binary_lengths.unwrap_or_else(|| std::array::from_fn(|i| columns[i].len()));
        let n = sizes[0];
        let errors = if g.classname == "TGraph" { 0 } else { n };
        if let Some(profile) = &g.profile {
            if g.classname != "TProfile" || profile.edges.len() < 2 || n >= profile.edges.len() || profile.edges.windows(2).any(|w| w[0] >= w[1]) {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid profile bin edges or point count."));
            }
        } else if n == 0 || g.classname == "TProfile" {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Missing graph points or profile bin edges."));
        }
        if sizes != [n, n, errors, errors, errors, errors] || (binary_lengths.is_some() && columns.iter().any(|v| !v.is_empty())) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Graph arrays do not match the point count."));
        }
        if binary_lengths.is_some() {
            for (values, size) in columns.into_iter().zip(sizes) { read_values(input, values, size)?; }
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
        if op == "plot" {
            request["format"] = "f64le-v2".into();
            request["projection"] = true.into();
        }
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
    fn reads_graph_arrays_in_order_and_rejects_missing_errors() {
        let mut header = json!({"graph": {"classname": "TGraphAsymmErrors"}, "binary_lengths": [1, 1, 1, 1, 1, 1]});
        let mut bytes = format!("{header}\n").into_bytes();
        bytes.extend([1., 2., 3., 4., 5., 6.].into_iter().flat_map(f64::to_le_bytes));
        bytes.extend_from_slice(b"{\"saved\":\"graph.png\"}\n");
        let mut input = Cursor::new(bytes);
        let Reply::Graph { graph: g, .. } = read_reply(&mut input).unwrap() else { panic!("Expected graph"); };
        assert_eq!([g.x[0], g.y[0], g.ex_low[0], g.ex_high[0], g.ey_low[0], g.ey_high[0]], [1., 2., 3., 4., 5., 6.]);
        assert!(matches!(read_reply(&mut input), Ok(Reply::Saved { .. })));
        header["binary_lengths"][4] = 0.into();
        assert_eq!(read_reply(&mut Cursor::new(header.to_string())).err().unwrap().kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn reads_projection_data_and_checks_dimensions_before_allocating() {
        let mut header = json!({"binary_values": 2, "projection_lengths": [6, 12], "heatmap": {
            "x_edges": [0, 1, 3], "y_edges": [0, 2], "entries": 1, "total_weight": 1, "total_weight_squared": 2, "is_float": true,
            "title": "", "x_label": "", "y_label": "", "z_label": "", "occupied_zeros": [], "stats": [null, null]
        }});
        let mut stream = format!("{header}\n").into_bytes();
        let data: Vec<f64> = (0..20).map(f64::from).collect();
        stream.extend(data.iter().flat_map(|v| v.to_le_bytes()));
        stream.extend_from_slice(b"{\"saved\":\"map.png\"}\n");
        let mut input = Cursor::new(stream);
        let Reply::Map { heatmap, .. } = read_reply(&mut input).unwrap() else { panic!("Expected TH2F"); };
        assert_eq!(heatmap.values, data[..2]);
        assert_eq!(heatmap.flows, data[2..8]);
        assert_eq!(heatmap.sumw2, data[8..]);
        assert_eq!((heatmap.total_weight, heatmap.total_weight_squared, heatmap.is_float), (Some(1.), Some(2.), true));
        let export = serde_json::to_value(heatmap).unwrap();
        for key in ["flows", "sumw2", "total_weight", "total_weight_squared", "is_float"] { assert!(export.get(key).is_none()); }
        assert!(matches!(read_reply(&mut input), Ok(Reply::Saved { .. })));
        for lengths in [[5, 12], [6, 11]] {
            header["projection_lengths"] = json!(lengths);
            assert_eq!(read_reply(&mut Cursor::new(header.to_string())).err().unwrap().kind(), io::ErrorKind::InvalidData);
        }
    }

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
