//! Shared helpers: locating ffmpeg, making media with it, a recording fake HTTP server.
#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use d2d_media::FfmpegPath;

/// `$DIFF2DEMO_FFMPEG`, else the dev copy in `node_modules`; `None` (with a note) when neither exists.
pub fn ffmpeg_or_skip() -> Option<FfmpegPath> {
    let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../node_modules/ffmpeg-static/ffmpeg");
    let p = std::env::var_os("DIFF2DEMO_FFMPEG").map(PathBuf::from).filter(|p| p.is_file()).or(dev.is_file().then_some(dev));
    if p.is_none() {
        eprintln!("SKIPPED: set DIFF2DEMO_FFMPEG to run the ffmpeg tests");
    }
    p.map(FfmpegPath::new)
}

pub fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("d2d-media-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("temp dir");
    d
}

/// A silent-free test video: moving test pattern, H.264, `secs` long.
pub fn make_video(ff: &FfmpegPath, file: &Path, secs: f64, size: &str) {
    ff.run(
        ["-f", "lavfi", "-i", &format!("testsrc=size={size}:rate=25:duration={secs}"), "-c:v", "libx264", "-pix_fmt", "yuv420p", "-an"]
            .map(String::from)
            .into_iter()
            .chain([file.display().to_string()]),
        "test video",
    )
    .expect("make test video");
}

/// A WAV of `secs` of 440 Hz, made without ffmpeg (8 kHz mono 16-bit), for fake provider responses.
pub fn wav_bytes(secs: f64) -> Vec<u8> {
    let n = (8000.0 * secs) as u32;
    let mut b = Vec::new();
    b.extend(b"RIFF");
    b.extend((36 + n * 2).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(8000u32.to_le_bytes());
    b.extend(16000u32.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend((n * 2).to_le_bytes());
    for i in 0..n {
        let v = ((i as f64 * 440.0 * std::f64::consts::TAU / 8000.0).sin() * 8000.0) as i16;
        b.extend(v.to_le_bytes());
    }
    b
}

#[derive(Debug)]
pub struct Seen {
    pub request_line: String,
    /// Lower-cased header names.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

/// Answers one request with `status` and `body`, then reports what it saw. Returns the base URL.
pub fn fake_server(status: u16, body: Vec<u8>) -> (String, Receiver<Seen>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let (tx, rx) = channel();
    thread::spawn(move || {
        let Ok((mut s, _)) = listener.accept() else { return };
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let head_end = loop {
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
            match s.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend(&chunk[..n]),
            }
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
        let mut lines = head.split("\r\n");
        let request_line = lines.next().unwrap_or("").to_string();
        let headers: Vec<(String, String)> = lines
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
            .collect();
        let want: usize = headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
        while buf.len() < head_end + want {
            match s.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => buf.extend(&chunk[..n]),
            }
        }
        let reason = if status == 200 { "OK" } else { "Error" };
        let _ = write!(s, "HTTP/1.1 {status} {reason}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
        let _ = s.write_all(&body);
        let _ = tx.send(Seen { request_line, headers, body: buf[head_end..].to_vec() });
    });
    (url, rx)
}
