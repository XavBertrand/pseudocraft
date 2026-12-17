use super::{MAX_ANSWER_BYTES, Unavailable};
use crate::inference::device::CpuFallback;
use std::{
    io::{self, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const MAGIC: &[u8] = b"PseudoCraft-Qwen-CUDA-1";
const MAX_REQUEST: usize = 64 * 1024;
const MAX_RESPONSE: usize = MAX_ANSWER_BYTES + 1;
const WAIT_INTERVAL: Duration = Duration::from_millis(20);
const OPERATION_LIMIT: Duration = Duration::from_secs(180);
const READY: &[u8] = b"ready";
const NO_DEVICE: &[u8] = b"no-device";
const NO_MEMORY: &[u8] = b"no-memory";
const INIT_FAILED: &[u8] = b"init-failed";

pub(super) fn ready_token(result: Result<(), CpuFallback>) -> &'static [u8] {
    match result {
        Ok(()) => READY,
        Err(CpuFallback::DriverUnavailable) => NO_DEVICE,
        Err(CpuFallback::InsufficientMemory) => NO_MEMORY,
        Err(_) => INIT_FAILED,
    }
}

pub(super) fn read_request(input: &mut impl Read) -> io::Result<Vec<u8>> {
    read_frame(input, MAX_REQUEST + 1)
}

pub(super) fn write_response(output: &mut impl Write, response: &[u8]) -> io::Result<()> {
    write_frame(output, response, MAX_RESPONSE)
}

#[cfg(feature = "nemo-runtime")]
const NEMO_REQUEST: usize = 2 * 1024 * 1024;
#[cfg(feature = "nemo-runtime")]
const NEMO_RESPONSE: usize = 7 * 1024 * 1024;

#[cfg(feature = "nemo-runtime")]
pub(super) fn read_nemo_request(input: &mut impl Read) -> io::Result<Vec<u8>> {
    read_frame(input, NEMO_REQUEST)
}

#[cfg(feature = "nemo-runtime")]
pub(super) fn write_nemo_response(output: &mut impl Write, response: &[u8]) -> io::Result<()> {
    write_frame(output, response, NEMO_RESPONSE)
}

fn read_frame(input: &mut impl Read, max: usize) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    input.read_exact(&mut length)?;
    let len = u32::from_le_bytes(length) as usize;
    if len == 0 || len > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut result = vec![0; len];
    input.read_exact(&mut result)?;
    Ok(result)
}

fn write_frame(output: &mut impl Write, bytes: &[u8], max: usize) -> io::Result<()> {
    if bytes.is_empty() || bytes.len() > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    output.write_all(&(bytes.len() as u32).to_le_bytes())?;
    output.write_all(bytes)?;
    output.flush()
}

#[derive(Clone, Copy)]
pub(super) enum Task {
    Validation = 1,
    Augmentation = 2,
}

pub(crate) struct CudaWorker {
    child: Child,
    input: Option<SyncSender<Vec<u8>>>,
    output: Receiver<io::Result<Vec<u8>>>,
    threads: Vec<JoinHandle<()>>,
}

impl CudaWorker {
    pub(super) fn spawn(
        path: &Path,
        worker_exe: &Path,
        memory_budget_bytes: u64,
        cuda_ordinal: Option<u32>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, CpuFallback> {
        Self::launch(
            path,
            worker_exe,
            memory_budget_bytes,
            cuda_ordinal,
            None,
            (MAX_REQUEST + 1, MAX_RESPONSE),
            cancelled,
        )
    }

    #[cfg(feature = "nemo-runtime")]
    #[cfg(feature = "cuda")]
    pub(crate) fn spawn_nemo(
        path: &Path,
        worker_exe: &Path,
        memory_budget_bytes: u64,
        cuda_ordinal: Option<u32>,
        model: crate::nemo_runtime::NemoLlmModel,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, CpuFallback> {
        use crate::nemo_runtime::NemoLlmModel;
        let mode = match model {
            NemoLlmModel::Qwen25_15b => "nemo-qwen25-15b",
            NemoLlmModel::Qwen3Instruct4b2507 => "nemo-qwen3-4b",
        };
        Self::launch(
            path,
            worker_exe,
            memory_budget_bytes,
            cuda_ordinal,
            Some(mode),
            (NEMO_REQUEST, NEMO_RESPONSE),
            cancelled,
        )
    }

    fn launch(
        path: &Path,
        worker_exe: &Path,
        memory_budget_bytes: u64,
        cuda_ordinal: Option<u32>,
        mode: Option<&'static str>,
        (max_request, max_response): (usize, usize),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, CpuFallback> {
        if cancelled() {
            return Err(CpuFallback::InitializationFailed);
        }
        let dir = worker_exe
            .parent()
            .filter(|_| worker_exe.is_absolute())
            .ok_or(CpuFallback::MissingLibraries)?;
        if !worker_exe
            .symlink_metadata()
            .is_ok_and(|meta| meta.file_type().is_file())
            || !path.is_absolute()
        {
            return Err(CpuFallback::MissingLibraries);
        }
        let mut command = Command::new(worker_exe);
        command
            .arg(path)
            .arg(memory_budget_bytes.to_string())
            .arg(cuda_ordinal.map_or_else(|| "auto".to_owned(), |id| id.to_string()))
            .current_dir(dir)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(mode) = mode {
            command.arg(mode);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            if let Some(system_root) = std::env::var_os("SystemRoot") {
                command.env("SystemRoot", system_root);
            }
        }
        let mut child = command.spawn().map_err(|_| CpuFallback::MissingLibraries)?;
        let mut stdin = child.stdin.take().expect("piped worker stdin");
        let mut stdout = child.stdout.take().expect("piped worker stdout");
        let (input, writer) = mpsc::sync_channel::<Vec<u8>>(1);
        let (reader, output) = mpsc::sync_channel(1);
        let w = thread::spawn(move || {
            while let Ok(bytes) = writer.recv() {
                if write_frame(&mut stdin, &bytes, max_request).is_err() {
                    break;
                }
            }
        });
        let r = thread::spawn(move || {
            loop {
                let frame = read_frame(&mut stdout, max_response);
                let failed = frame.is_err();
                if reader.send(frame).is_err() || failed {
                    break;
                }
            }
        });
        let worker = Self {
            child,
            input: Some(input),
            output,
            threads: vec![w, r],
        };
        worker
            .send(MAGIC.to_vec())
            .map_err(|_| CpuFallback::InitializationFailed)?;
        match worker.receive(cancelled, OPERATION_LIMIT).as_deref() {
            Ok(READY) => Ok(worker),
            Ok(NO_DEVICE) => Err(CpuFallback::DriverUnavailable),
            Ok(NO_MEMORY) => Err(CpuFallback::InsufficientMemory),
            _ => Err(CpuFallback::InitializationFailed),
        }
    }

    fn send(&self, bytes: Vec<u8>) -> Result<(), Unavailable> {
        self.input
            .as_ref()
            .ok_or(Unavailable)?
            .try_send(bytes)
            .map_err(|_| Unavailable)
    }

    fn receive(
        &self,
        cancelled: &dyn Fn() -> bool,
        limit: Duration,
    ) -> Result<Vec<u8>, Unavailable> {
        let start = Instant::now();
        loop {
            if cancelled() || start.elapsed() >= limit {
                return Err(Unavailable);
            }
            match self.output.recv_timeout(WAIT_INTERVAL) {
                Ok(Ok(response)) => return Ok(response),
                Err(RecvTimeoutError::Timeout) => (),
                _ => return Err(Unavailable),
            }
        }
    }

    pub(super) fn generate(
        &mut self,
        task: Task,
        prompt: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<String, Unavailable> {
        if prompt.is_empty() || prompt.len() > MAX_REQUEST || cancelled() {
            return Err(Unavailable);
        }
        let mut request = Vec::with_capacity(prompt.len() + 1);
        request.push(task as u8);
        request.extend_from_slice(prompt.as_bytes());
        self.send(request)?;
        let response = self.receive(cancelled, OPERATION_LIMIT)?;
        match response.split_first() {
            Some((&1, body)) if !body.is_empty() => std::str::from_utf8(body)
                .map(str::to_owned)
                .map_err(|_| Unavailable),
            _ => Err(Unavailable),
        }
    }

    #[cfg(feature = "nemo-runtime")]
    #[cfg(feature = "cuda")]
    pub(crate) fn generate_nemo(
        &mut self,
        stage: nemo_gliner2_qualification::nemo_wire::Stage,
        prompt: &str,
        profile: &crate::nemo_runtime::NemoLlmProfile,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<
        Result<
            nemo_gliner2_qualification::nemo_wire::Completion,
            crate::nemo_runtime::NemoRuntimeError,
        >,
        Unavailable,
    > {
        let request = serde_json::to_vec(&(stage, profile, prompt)).map_err(|_| Unavailable)?;
        if request.len() > NEMO_REQUEST || cancelled() {
            return Err(Unavailable);
        }
        self.send(request)?;
        // The worker has the same typed deadline as its in-process CPU twin;
        // allow a small fixed margin for pipes, never give it network access.
        let response = self.receive(
            cancelled,
            Duration::from_secs(u64::from(profile.timeout_seconds) + 2),
        )?;
        serde_json::from_slice(&response).map_err(|_| Unavailable)
    }
}

impl Drop for CudaWorker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        drop(self.input.take());
        // Unblock a producer waiting to report child EOF before joining.
        let (_, empty) = mpsc::channel();
        drop(std::mem::replace(&mut self.output, empty));
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

pub(super) fn handshake(input: &mut impl Read) -> io::Result<()> {
    if read_request(input)? == MAGIC {
        Ok(())
    } else {
        Err(io::ErrorKind::InvalidData.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn bounded_framing_preserves_unicode_and_rejects_bad_lengths() {
        let source = "Référence — société Élagage";
        let mut frame = Vec::new();
        write_frame(&mut frame, source.as_bytes(), MAX_REQUEST).unwrap();
        assert_eq!(
            read_request(&mut Cursor::new(&frame)).unwrap(),
            source.as_bytes()
        );
        assert!(read_request(&mut Cursor::new(&frame[..frame.len() - 1])).is_err());
        assert!(read_request(&mut Cursor::new(u32::MAX.to_le_bytes())).is_err());
        assert!(write_frame(&mut Vec::new(), &[], MAX_REQUEST).is_err());
    }

    #[cfg(feature = "nemo-runtime")]
    #[test]
    fn nemo_pipe_supports_larger_prompts_without_unbounded_frames() {
        let prompt = vec![b'a'; MAX_REQUEST + 2];
        let mut frame = Vec::new();
        write_frame(&mut frame, &prompt, NEMO_REQUEST).unwrap();
        assert_eq!(read_nemo_request(&mut Cursor::new(&frame)).unwrap(), prompt);
        assert!(read_request(&mut Cursor::new(&frame)).is_err());

        let excessive = (NEMO_REQUEST as u32 + 1).to_le_bytes();
        assert!(read_nemo_request(&mut Cursor::new(excessive)).is_err());
    }
}
