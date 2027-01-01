//! Qualification harness, never shipped: plays the application's part.
//!
//! `host RECORDING MODELS_DIR WORKER [--threads N] [--vocabulary FILE]
//!  [--bench JSON] [--cancel-after-ms N] [--die-after-ms N] [--probe] [--out FILE]`
//!
//! On Windows the worker runs confined. Elsewhere it runs as it is (a `bench`
//! build), from `MODELS_DIR`, to measure the engine.

use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anonym_audio::protocol::{Failure, Request, SCHEMA, Stage, write_frame};
use anonym_audio::{Output, Progress, cpu_supported, receive};

struct Options {
    recording: PathBuf,
    models: PathBuf,
    worker: PathBuf,
    threads: u8,
    vocabulary: Vec<String>,
    bench: Option<String>,
    cancel_after: Option<Duration>,
    die_after: Option<Duration>,
    probe: bool,
    out: Option<PathBuf>,
}

fn options() -> Options {
    let mut arguments = std::env::args().skip(1);
    let mut next = || arguments.next().expect("missing argument");
    let mut options = Options {
        recording: next().into(),
        models: next().into(),
        worker: next().into(),
        threads: 6,
        vocabulary: Vec::new(),
        bench: None,
        cancel_after: None,
        die_after: None,
        probe: false,
        out: None,
    };
    let mut rest = std::env::args().skip(4);
    while let Some(flag) = rest.next() {
        if flag == "--probe" {
            options.probe = true;
            continue;
        }
        let value = rest.next().expect("missing value");
        let millis = || Duration::from_millis(value.parse().expect("milliseconds"));
        match flag.as_str() {
            "--threads" => options.threads = value.parse().expect("threads"),
            "--vocabulary" => {
                options.vocabulary = std::fs::read_to_string(&value)
                    .expect("vocabulary")
                    .lines()
                    .filter(|line| !line.is_empty())
                    .map(String::from)
                    .collect();
            }
            "--bench" => options.bench = Some(value),
            "--cancel-after-ms" => options.cancel_after = Some(millis()),
            "--die-after-ms" => options.die_after = Some(millis()),
            "--out" => options.out = Some(value.into()),
            _ => panic!("unknown flag"),
        }
    }
    options
}

fn request(options: &Options, audio_handle: u64) -> Vec<u8> {
    let mut frame = Vec::new();
    write_frame(
        &mut frame,
        &Request {
            schema: SCHEMA,
            audio_handle,
            threads: options.threads,
            vocabulary: options.vocabulary.clone(),
            play: false,
        },
    )
    .expect("request");
    frame
}

/// Prints the first and last progress of each stage.
fn watch(started: Instant) -> impl FnMut(Progress) {
    let mut current: Option<Stage> = None;
    move |progress| {
        if current != Some(progress.stage) || progress.done_ms == progress.total_ms {
            println!(
                "  {:7.1}s {:?} {}/{} ms",
                started.elapsed().as_secs_f64(),
                progress.stage,
                progress.done_ms,
                progress.total_ms
            );
            current = Some(progress.stage);
        }
    }
}

/// `--die-after-ms`: the application vanishes, without any cleanup.
fn arm_death(options: &Options) {
    if let Some(after) = options.die_after {
        std::thread::spawn(move || {
            std::thread::sleep(after);
            println!("host exits now");
            std::process::exit(3);
        });
    }
}

fn report(options: &Options, result: Result<Output, Failure>, started: Instant, peak: usize) {
    let seconds = started.elapsed().as_secs_f64();
    let mib = peak / (1 << 20);
    match result {
        Ok(output) => {
            println!(
                "ok run={seconds:.1}s peak={mib}MiB audio={}ms words={} spans={}",
                output.duration_ms,
                output.words.len(),
                output.spans.len()
            );
            if let Some(path) = &options.out {
                let words: Vec<_> = output
                    .words
                    .iter()
                    .map(|w| (w.start_ms, w.end_ms, &w.text))
                    .collect();
                let speakers: Vec<_> = output
                    .spans
                    .iter()
                    .map(|s| (s.start_ms, s.end_ms, s.voice))
                    .collect();
                let json = serde_json::json!({ "words": words, "speakers": speakers });
                std::fs::write(path, json.to_string()).expect("output file");
            }
        }
        Err(failure) => println!("failure={} run={seconds:.1}s", failure.code()),
    }
}

#[cfg(windows)]
fn main() {
    use anonym_audio::models::{MODELS, stage};
    use pseudocraft_windows_sandbox_probe::{AudioSandbox, WORKER_EXE};

    let options = options();
    if !cpu_supported() {
        println!("failure={}", Failure::CpuUnsupported.code());
        return;
    }
    let preparing = Instant::now();
    let name = format!(
        "PseudoCraft.AUDIO.{}.{}",
        std::process::id(),
        std::time::UNIX_EPOCH.elapsed().expect("clock").as_millis()
    );
    let directory = std::env::temp_dir().join(&name);
    std::fs::create_dir(&directory).expect("staging directory");
    let result = (|| {
        let mut sandbox = AudioSandbox::new(&name, &directory).map_err(|_| Failure::Unconfined)?;
        std::fs::copy(&options.worker, directory.join(WORKER_EXE))
            .map_err(|_| Failure::Unconfined)?;
        let mut held = Vec::new();
        for model in MODELS {
            held.push(stage(
                model,
                &options.models,
                &directory,
                &AtomicBool::new(false),
            )?);
        }
        if let Some(bench) = &options.bench {
            std::fs::write(directory.join("bench.json"), bench).expect("bench.json");
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        if options.probe {
            let targets = serde_json::json!({
                "outside_file": options.recording,
                "loopback": listener.local_addr().expect("address").to_string(),
            });
            std::fs::write(directory.join("probe.json"), targets.to_string()).expect("probe");
            // Control: from here, unconfined, both targets are reachable.
            println!(
                "control read_outside={} connect_loopback={}",
                std::fs::read(&options.recording).is_ok(),
                std::net::TcpStream::connect(listener.local_addr().expect("address")).is_ok()
            );
            drop(listener.accept());
        }
        println!("prepared in {:.1}s", preparing.elapsed().as_secs_f64());

        let recording = File::open(&options.recording).map_err(|_| Failure::ModelUnavailable)?;
        let started = Instant::now();
        let mut worker = sandbox
            .spawn(
                &directory,
                &recording,
                |handle| request(&options, handle),
                Duration::from_secs(4 * 3600),
            )
            .map_err(|_| Failure::Unconfined)?;
        arm_death(&options);
        let mut output = worker.output().expect("output");
        if options.probe {
            use std::io::Read;
            let mut text = String::new();
            let _ = output.read_to_string(&mut text);
            let exit = worker.wait(Duration::from_secs(30)).ok();
            println!(
                "{}\nprobe exit success={:?}",
                text.trim(),
                exit.map(|e| e.success)
            );
            listener.set_nonblocking(true).expect("nonblocking");
            println!(
                "connection received by the host: {}",
                listener.accept().is_ok()
            );
            return Ok(());
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        let asked = Arc::new(std::sync::Mutex::new(None));
        if let Some(after) = options.cancel_after {
            let (killer, cancelled, asked) = (worker.killer(), cancelled.clone(), asked.clone());
            std::thread::spawn(move || {
                std::thread::sleep(after);
                *asked.lock().expect("lock") = Some(Instant::now());
                cancelled.store(true, Ordering::Release);
                killer.kill();
            });
        }
        let mut peak = 0;
        let mut waited = Some(worker);
        let mut end = |patience| {
            let exit = waited.take().and_then(|w| w.wait(patience).ok());
            exit.map(|exit| {
                peak = exit.peak_working_set;
                exit.success
            })
        };
        let result = receive(
            output,
            || end(Duration::from_secs(30)) == Some(true),
            &cancelled,
            watch(started),
        );
        // Reap it after a kill or a refused frame too.
        end(Duration::from_secs(10));
        if let Some(asked) = *asked.lock().expect("lock") {
            println!("cancel effective in {} ms", asked.elapsed().as_millis());
        }
        report(&options, result, started, peak);
        drop(held);
        Ok::<(), Failure>(())
    })();
    if let Err(failure) = result {
        println!("failure={}", failure.code());
    }
    match std::fs::remove_dir_all(&directory) {
        Ok(()) => {}
        Err(error) => println!("staging left behind: {}", error.kind()),
    }
}

#[cfg(not(windows))]
fn main() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let options = options();
    assert!(cpu_supported());
    let bench = options.models.join("bench.json");
    match &options.bench {
        Some(text) => std::fs::write(&bench, text).expect("bench.json"),
        None => drop(std::fs::remove_file(&bench)),
    }
    let mut input = request(&options, 0);
    std::io::copy(
        &mut File::open(&options.recording).expect("recording"),
        &mut input,
    )
    .expect("read recording");
    let started = Instant::now();
    let mut child = Command::new(&options.worker)
        .current_dir(&options.models)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("worker");
    arm_death(&options);
    let mut stdin = child.stdin.take().expect("stdin");
    std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let output = child.stdout.take().expect("stdout");
    let pid = child.id();
    let peak = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let sampled = peak.clone();
    let cancelled = Arc::new(AtomicBool::new(false));
    let kill = cancelled.clone();
    let cancel_after = options.cancel_after;
    std::thread::spawn(move || {
        let status = format!("/proc/{pid}/status");
        while let Ok(text) = std::fs::read_to_string(&status) {
            if let Some(line) = text.lines().find(|l| l.starts_with("VmHWM")) {
                let kib: usize = line
                    .split_whitespace()
                    .nth(1)
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                sampled.fetch_max(kib * 1024, Ordering::Relaxed);
            }
            if cancel_after.is_some_and(|after| started.elapsed() >= after)
                && !kill.swap(true, Ordering::AcqRel)
            {
                // The worker's own id, from the child this process started.
                let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    let result = receive(
        output,
        || child.wait().is_ok_and(|status| status.success()),
        &cancelled,
        watch(started),
    );
    let _ = child.wait();
    report(&options, result, started, peak.load(Ordering::Relaxed));
}
