//! Generated input files for the benchmarks (deterministic, so runs are comparable).

use std::io::Write;
use std::path::{Path, PathBuf};

pub const COLS: u16 = 200;
pub const ROWS: u16 = 50;

pub struct Fixtures {
    pub dir: PathBuf,
    pub dense: PathBuf,
    pub color: PathBuf,
    pub unicode: PathBuf,
    pub scroll_region: PathBuf,
    pub sync_tui: PathBuf,
    pub million: PathBuf,
}

/// Small xorshift generator: the same bytes on every machine and run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

impl Fixtures {
    /// Creates any missing fixture in `dir` (about 330 MB the first time).
    pub fn ensure(dir: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let f = Self {
            dir: dir.to_path_buf(),
            dense: dir.join("dense-100mb.txt"),
            color: dir.join("color-30mb.txt"),
            unicode: dir.join("unicode-30mb.txt"),
            scroll_region: dir.join("scroll-region-30mb.txt"),
            sync_tui: dir.join("sync-tui-30mb.txt"),
            million: dir.join("lines-1100k.txt"),
        };
        let mut rng = Rng(0x2545_F491_4F6C_DD1D);
        write_until(&f.dense, 100 << 20, |out| {
            let n = 40 + (rng.next() % 140) as usize;
            for i in 0..n {
                out.push(b'a' + ((i as u64 + rng.next()) % 26) as u8);
            }
            out.push(b'\n');
        })?;
        write_until(&f.color, 30 << 20, |out| {
            for _ in 0..12 {
                let c = rng.next() % 256;
                let _ = write!(out, "\x1b[38;5;{c}m\x1b[48;2;{};20;30mword{c} ", rng.next() % 64);
            }
            out.extend_from_slice(b"\x1b[0m\n");
        })?;
        write_until(&f.unicode, 30 << 20, |out| {
            out.extend_from_slice(
                "日本語のテキスト 中文字符 한국어 🚀🎉 café naïve e\u{301} ── │ ┼ \n".as_bytes(),
            );
        })?;
        write_until(&f.scroll_region, 30 << 20, |out| {
            let _ = writeln!(
                out,
                "\x1b[5;45r\x1b[45;1H\x1b[33mlog line {} with some text here\x1b[0m",
                rng.next() % 100_000
            );
            let _ = write!(
                out,
                "\x1b[1;1H\x1b[7m header {} \x1b[0m\x1b[50;1H status {}",
                rng.next() % 99,
                rng.next() % 99
            );
        })?;
        write_until(&f.sync_tui, 30 << 20, |out| {
            // A full-screen redraw inside a synchronized update, like Claude Code's renderer.
            out.extend_from_slice(b"\x1b[?2026h\x1b[H");
            for row in 0..ROWS {
                let _ = write!(out, "\x1b[{};1H\x1b[38;5;{}m", row + 1, rng.next() % 256);
                for _ in 0..(COLS / 10) {
                    out.extend_from_slice(b"redraw ok ");
                }
            }
            out.extend_from_slice(b"\x1b[0m\x1b[?2026l");
        })?;
        let mut i = 0u32;
        write_until(&f.million, 100 << 20, |out| {
            let _ = writeln!(
                out,
                "{i:08} the quick brown fox jumps over the lazy dog \x1b[32mOK\x1b[0m {}",
                i % 977
            );
            i += 1;
        })?;
        Ok(f)
    }
}

fn write_until(path: &Path, size: usize, mut produce: impl FnMut(&mut Vec<u8>)) -> std::io::Result<()> {
    if std::fs::metadata(path).is_ok_and(|m| m.len() as usize >= size) {
        return Ok(());
    }
    let mut out = Vec::with_capacity(size + 4096);
    while out.len() < size {
        produce(&mut out);
    }
    std::fs::write(path, out)
}
