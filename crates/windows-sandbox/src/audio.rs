//! The confined transcription worker.

use std::{
    fs::File,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

use crate::{
    WorkerUnavailable,
    launch::{self, Failure, Profile, stream},
};

pub use stream::{Exit, Killer};

pub const WORKER_EXE: &str = "pseudocraft-audio-worker.exe";

pub struct AudioSandbox {
    profile: Profile,
}

pub struct AudioWorker(stream::Worker);

impl AudioWorker {
    /// The answer of the worker, once.
    pub fn output(&mut self) -> Option<File> {
        self.0.output()
    }

    pub fn killer(&self) -> Killer {
        self.0.killer()
    }

    pub fn wait(self, patience: Duration) -> Result<Exit, WorkerUnavailable> {
        self.0.wait(patience).map_err(|_| WorkerUnavailable)
    }
}

impl AudioSandbox {
    /// `staging_dir` must be fresh and private: its new content becomes readable
    /// by the worker, so copy the worker and the models there **after** this.
    pub fn new(unique: &str, staging_dir: &Path) -> Result<Self, WorkerUnavailable> {
        Self::create(unique, staging_dir).map_err(|_| WorkerUnavailable)
    }

    fn create(unique: &str, staging_dir: &Path) -> Result<Self, Failure> {
        if !unique.starts_with("PseudoCraft.AUDIO.") || !staging_dir.is_absolute() {
            return Err(Failure::Protocol);
        }
        let profile = Profile::create(unique)?;
        let sid = profile.sid_string()?;
        let icacls = launch::windows_dir()?.join("System32").join("icacls.exe");
        let status = Command::new(icacls)
            .arg(staging_dir)
            .arg("/grant:r")
            .arg(format!("*{sid}:(OI)(CI)(RX)"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|_| Failure::Io("worker_staging_acl"))?;
        if !status.success() {
            return Err(Failure::Io("worker_staging_acl"));
        }
        Ok(Self { profile })
    }

    /// Starts the staged worker on one open recording. `request` receives the
    /// handle value the worker will read and returns its standard input. The
    /// worker is killed after `deadline`. There is no unconfined fallback.
    pub fn spawn(
        &mut self,
        stage: &Path,
        recording: &File,
        request: impl FnOnce(u64) -> Vec<u8>,
        deadline: Duration,
    ) -> Result<AudioWorker, WorkerUnavailable> {
        stream::spawn(
            &self.profile,
            &stage.join(WORKER_EXE),
            stage,
            recording,
            request,
            deadline,
        )
        .map(AudioWorker)
        .map_err(|_| WorkerUnavailable)
    }
}
