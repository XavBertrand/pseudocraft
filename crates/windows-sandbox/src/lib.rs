//! Shared Windows launcher. Diagnostic entry points exist only in the probe binary.
#![cfg(windows)]
#[cfg(all(feature = "audio", not(feature = "probe")))]
mod audio;
#[cfg(all(feature = "audio", not(feature = "probe")))]
pub use audio::{AudioSandbox, AudioWorker, Exit, Killer, WORKER_EXE};
// The production build has no diagnostic entry points or socket probes.
// Some otherwise unused hooks are referenced by the binary of the same crate.
#[cfg(feature = "probe")]
#[path = "probe/dpapi_canary.rs"]
#[allow(dead_code)]
mod dpapi_canary;
#[cfg_attr(feature = "probe", allow(dead_code))]
mod launch;
#[cfg_attr(feature = "probe", allow(dead_code))]
mod net_policy;
#[cfg_attr(feature = "probe", allow(dead_code))]
mod wfp_observation;

use launch::{Failure, Profile};
use std::{
    ffi::OsString,
    path::Path,
    process::{Command, Stdio},
};

#[derive(Clone, Copy)]
pub enum Request {
    Inspect,
    Render { page: usize, dpi: u16 },
    GeometryV1 { page: usize },
    NativeV1 { page: usize },
}

#[derive(Debug)]
pub struct WorkerUnavailable;
impl std::fmt::Display for WorkerUnavailable {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("isolated PDF worker unavailable or refused the request")
    }
}
impl std::error::Error for WorkerUnavailable {}

pub struct Sandbox {
    profile: Profile,
}

// This handle is backed by an owned profile SID and is only accessed through
// one &mut Sandbox at a time; the OS SID allocation has no thread affinity.
unsafe impl Send for Sandbox {}

impl Sandbox {
    pub fn new(unique: &str, staging_dir: &Path) -> Result<Self, WorkerUnavailable> {
        Self::create(unique, staging_dir).map_err(|_| WorkerUnavailable)
    }

    fn create(unique: &str, staging_dir: &Path) -> Result<Self, Failure> {
        if !unique.starts_with("PseudoCraft.PDF.") || !staging_dir.is_absolute() {
            return Err(Failure::Protocol);
        }
        let profile = Profile::create(unique)?;
        let sid = profile.sid_string()?;
        let icacls = launch::windows_dir()?.join("System32").join("icacls.exe");
        // Apply only to the caller's fresh, private staging directory. Never
        // change system ACLs, the PDF, firewall state or profile exemptions.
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

    pub fn request(
        &mut self,
        stage: &Path,
        pdf: &[u8],
        request: Request,
    ) -> Result<Vec<u8>, WorkerUnavailable> {
        let mut args = vec![
            OsString::from("--library"),
            stage.join("pdfium.dll").into_os_string(),
        ];
        let stdout_cap = match request {
            Request::Inspect => {
                args.push("inspect".into());
                16 * 1024
            }
            Request::Render { page, dpi } if page < 32 && (36..=200).contains(&dpi) => {
                args.extend([
                    "render".into(),
                    page.to_string().into(),
                    dpi.to_string().into(),
                ]);
                6_000_064
            }
            Request::GeometryV1 { page } if page < 32 => {
                args.extend(["geometry-v1".into(), page.to_string().into()]);
                16 * 1024
            }
            Request::NativeV1 { page } if page < 32 => {
                args.extend(["native-v1".into(), page.to_string().into()]);
                512 * 1024
            }
            _ => return Err(WorkerUnavailable),
        };
        launch::render_transport(
            &self.profile,
            &stage.join("pseudocraft-pdfium-worker.exe"),
            &args,
            stage,
            pdf,
            stdout_cap,
        )
        .map_err(|_| WorkerUnavailable)
    }
}
