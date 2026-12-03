use super::{MAX_TEXT, Result, TIMEOUT, elapsed};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Instant,
};

pub const SHA: &str = "b20bd37c168a570f583afbc8cd7925603890efbcdc000a59e22c269d160b5f5a";

#[derive(Deserialize, Serialize)]
pub struct Startup {
    runtime: String,
    load_ms: f64,
}
#[derive(Deserialize)]
struct Reply {
    text: String,
    compute_ms: f64,
}
pub struct Reading {
    pub text: String,
    pub compute_ms: f64,
    pub round_trip_ms: f64,
}

pub struct Paddle {
    child: Child,
    input: ChildStdin,
    output: Receiver<Vec<u8>>,
    pub startup: Startup,
}

impl Paddle {
    pub fn spawn(python: &Path, model: &Path) -> Result<Self> {
        let start = Instant::now();
        let mut child = Command::new(python)
            .arg("-u")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("paddle_worker.py"))
            .arg(model)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take().ok_or("missing PaddleOCR stdin")?;
        let stdout = child.stdout.take().ok_or("missing PaddleOCR stdout")?;
        let (sender, output) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = Vec::new();
                let n = reader
                    .by_ref()
                    .take(MAX_TEXT + 1)
                    .read_until(b'\n', &mut line);
                if !matches!(n, Ok(size) if size > 0 && size <= MAX_TEXT as usize)
                    || line.last() != Some(&b'\n')
                    || sender.send(line).is_err()
                {
                    break;
                }
            }
        });
        let ready = output
            .recv_timeout(TIMEOUT)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Startup>(&bytes).ok());
        let Some(mut startup) = ready else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(
                "PaddleOCR could not start: check Python dependencies and Latin model hash".into(),
            );
        };
        // Include launching Python and importing dependencies, not only model initialization.
        startup.load_ms = elapsed(start);
        Ok(Self {
            child,
            input,
            output,
            startup,
        })
    }

    pub fn recognize(&mut self, width: usize, height: usize, pixels: &[u8]) -> Result<Reading> {
        if width.checked_mul(height) != Some(pixels.len())
            || !(1..=512 * 1024).contains(&pixels.len())
        {
            return Err("PaddleOCR crop size invalid".into());
        }
        let start = Instant::now();
        self.input.write_all(&u32::try_from(width)?.to_le_bytes())?;
        self.input
            .write_all(&u32::try_from(height)?.to_le_bytes())?;
        self.input.write_all(pixels)?;
        self.input.flush()?;
        let reply: Reply = serde_json::from_slice(&self.output.recv_timeout(TIMEOUT)?)?;
        Ok(Reading {
            text: reply.text,
            compute_ms: reply.compute_ms,
            round_trip_ms: elapsed(start),
        })
    }
}

impl Drop for Paddle {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
