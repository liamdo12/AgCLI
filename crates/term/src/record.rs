//! `.vttrec`: a recording of a terminal's PTY output with timings, used as a replay
//! fixture by the benchmarks.
//!
//! The file is one zstd stream:
//! - header: `b"VTTREC1\n"`, then one JSON line `{"cols":..,"rows":..,"note":".."}\n`;
//! - records: `delta_us: u32 LE`, `len: u32 LE`, then `len` bytes of output.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

const MAGIC: &[u8; 8] = b"VTTREC1\n";
/// Upper bound for one record, so a corrupt file cannot make us allocate gigabytes.
const MAX_RECORD: u32 = 16 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordingHeader {
    pub cols: u16,
    pub rows: u16,
    /// Free text: program, renderer, version.
    pub note: String,
}

impl RecordingHeader {
    fn to_json(&self) -> String {
        let note: String = self
            .note
            .chars()
            .map(|c| {
                if c == '"' || c == '\\' || c.is_control() {
                    ' '
                } else {
                    c
                }
            })
            .collect();
        format!(
            "{{\"cols\":{},\"rows\":{},\"note\":\"{}\"}}\n",
            self.cols, self.rows, note
        )
    }

    fn from_json(line: &str) -> io::Result<Self> {
        let field = |name: &str| -> Option<&str> {
            let key = format!("\"{name}\":");
            let start = line.find(&key)? + key.len();
            let rest = &line[start..];
            let end = rest.find([',', '}']).unwrap_or(rest.len());
            Some(rest[..end].trim())
        };
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "bad .vttrec header");
        let cols = field("cols").and_then(|v| v.parse().ok()).ok_or_else(bad)?;
        let rows = field("rows").and_then(|v| v.parse().ok()).ok_or_else(bad)?;
        let note = line
            .split_once("\"note\":\"")
            .and_then(|(_, rest)| rest.rsplit_once('"'))
            .map(|(note, _)| note.to_owned())
            .unwrap_or_default();
        Ok(Self { cols, rows, note })
    }
}

/// Appends PTY output with the time since the previous chunk.
pub struct Recorder {
    out: zstd::stream::write::AutoFinishEncoder<'static, BufWriter<File>>,
    last: Instant,
}

impl Recorder {
    pub fn create(path: &Path, header: &RecordingHeader) -> io::Result<Self> {
        let file = BufWriter::new(File::create(path)?);
        let mut out = zstd::stream::write::Encoder::new(file, 3)?.auto_finish();
        out.write_all(MAGIC)?;
        out.write_all(header.to_json().as_bytes())?;
        Ok(Self {
            out,
            last: Instant::now(),
        })
    }

    pub fn record(&mut self, bytes: &[u8]) -> io::Result<()> {
        let now = Instant::now();
        let delta = now.duration_since(self.last).as_micros().min(u32::MAX as u128) as u32;
        self.last = now;
        for chunk in bytes.chunks(MAX_RECORD as usize) {
            self.out.write_all(&delta.to_le_bytes())?;
            self.out.write_all(&(chunk.len() as u32).to_le_bytes())?;
            self.out.write_all(chunk)?;
        }
        Ok(())
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// One chunk of recorded output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub delay: Duration,
    pub bytes: Vec<u8>,
}

/// Reads a whole recording into memory (fixtures are small enough).
pub fn read(path: &Path) -> io::Result<(RecordingHeader, Vec<Chunk>)> {
    let mut input = zstd::stream::read::Decoder::new(BufReader::new(File::open(path)?))?;
    let mut magic = [0u8; 8];
    input.read_exact(&mut magic)?;
    if &magic != MAGIC {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not a .vttrec file"));
    }
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        input.read_exact(&mut byte)?;
        if byte[0] == b'\n' {
            break;
        }
        line.push(byte[0]);
        if line.len() > 4096 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "bad .vttrec header"));
        }
    }
    let header = RecordingHeader::from_json(&String::from_utf8_lossy(&line))?;
    let mut chunks = Vec::new();
    let mut head = [0u8; 8];
    loop {
        match input.read_exact(&mut head) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e),
        }
        let delta = u32::from_le_bytes(head[..4].try_into().expect("4 bytes"));
        let len = u32::from_le_bytes(head[4..].try_into().expect("4 bytes"));
        if len > MAX_RECORD {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "record too large"));
        }
        let mut bytes = vec![0u8; len as usize];
        input.read_exact(&mut bytes)?;
        chunks.push(Chunk {
            delay: Duration::from_micros(delta as u64),
            bytes,
        });
    }
    Ok((header, chunks))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_keeps_bytes_order_and_header() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.vttrec");
        let header = RecordingHeader {
            cols: 120,
            rows: 40,
            note: "claude 2.1.345 \"fullscreen\"".into(),
        };
        {
            let mut rec = Recorder::create(&path, &header).unwrap();
            rec.record(b"\x1b[?2026hhello").unwrap();
            std::thread::sleep(Duration::from_millis(5));
            rec.record(b"world\x1b[?2026l").unwrap();
        }
        let (h, chunks) = read(&path).unwrap();
        assert_eq!((h.cols, h.rows), (120, 40));
        assert_eq!(h.note, "claude 2.1.345  fullscreen ");
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].bytes, b"\x1b[?2026hhello");
        assert_eq!(chunks[1].bytes, b"world\x1b[?2026l");
        assert!(chunks[1].delay >= Duration::from_millis(4));
    }

    #[test]
    fn rejects_files_that_are_not_recordings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b.vttrec");
        let mut enc = zstd::stream::write::Encoder::new(File::create(&path).unwrap(), 1).unwrap();
        enc.write_all(b"NOTAREC!").unwrap();
        enc.finish().unwrap();
        assert!(read(&path).is_err());
        std::fs::write(&path, b"garbage").unwrap();
        assert!(read(&path).is_err());
    }
}
