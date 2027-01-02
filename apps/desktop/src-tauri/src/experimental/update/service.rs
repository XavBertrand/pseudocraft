//! What the interface sees of updates: one state, the startup setting, and one
//! check or preparation at a time. No command takes a URL, a path or a version:
//! only what this side verified itself is downloaded.
use super::{
    Error, Installation,
    archive::Limits,
    manifest::{Manifest, PublicKey, Version},
    release, staging,
    transfer::Origin,
};
use crate::experimental::{files::validate_local, model_preferences::ModelPreferences};
use serde::Serialize;
use std::{
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const SETTING: &str = "update-check";
const ON: &[u8] = b"on";
const OFF: &[u8] = b"off";
/// Older than this, a description is asked for again before downloading.
const FRESH: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::experimental) enum Failure {
    Network,
    DiskFull,
    NotWritable,
    /// Not what was signed, or not a release archive.
    Invalid,
    Busy,
    Other,
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        match error {
            Error::Network => Self::Network,
            Error::DiskFull => Self::DiskFull,
            Error::NotWritable => Self::NotWritable,
            Error::Integrity | Error::Archive => Self::Invalid,
            Error::Busy | Error::TrialPending => Self::Busy,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum Phase {
    /// Not a portable build, or one without a key: nothing is ever asked.
    Unavailable,
    /// Nothing is known.
    Idle,
    Checking,
    UpToDate,
    /// A check asked by the user did not succeed.
    CheckFailed,
    Available {
        version: Version,
        /// This version was tried and did not start.
        refused: bool,
    },
    Downloading {
        version: Version,
        received: u64,
        total: u64,
    },
    Preparing {
        version: Version,
    },
    Ready {
        version: Version,
    },
    /// The download or the preparation did not succeed.
    Failed {
        reason: Failure,
    },
}

#[derive(PartialEq, Eq, Debug, Serialize)]
pub(in crate::experimental) struct Status {
    #[serde(flatten)]
    pub(super) phase: Phase,
    pub(super) check_at_startup: bool,
}

/// The last description verified.
#[derive(Clone)]
struct Known {
    manifest: Arc<Manifest>,
    /// None after a failure: it is asked for again.
    verified: Option<Instant>,
}

struct Shared {
    phase: Phase,
    check_at_startup: bool,
    known: Option<Known>,
    cancel: Arc<AtomicBool>,
}

/// Work to do off the interface thread, without holding the state.
pub(super) enum Job {
    Check {
        at_startup: bool,
    },
    Download {
        manifest: Option<Arc<Manifest>>,
        cancel: Arc<AtomicBool>,
    },
}

pub(super) struct Updater {
    installation: Option<Installation>,
    origin: Origin,
    key: Option<PublicKey>,
    current: Version,
    settings: Option<PathBuf>,
    fresh: Duration,
    shared: Mutex<Shared>,
}

impl Updater {
    pub(super) fn new(
        installation: Option<Installation>,
        origin: Origin,
        key: Option<PublicKey>,
        current: Option<Version>,
        settings: Option<PathBuf>,
        fresh: Duration,
    ) -> Self {
        let installation = installation.filter(|_| key.is_some() && current.is_some());
        let phase = if installation.is_some() {
            Phase::Idle
        } else {
            Phase::Unavailable
        };
        let check_at_startup = settings.as_deref().is_some_and(read_setting);
        Self {
            installation,
            origin,
            key,
            current: current.unwrap_or_default(),
            settings,
            fresh,
            shared: Mutex::new(Shared {
                phase,
                check_at_startup,
                known: None,
                cancel: Arc::default(),
            }),
        }
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, phase: Phase) {
        self.shared().phase = phase;
    }

    pub(super) fn status(&self) -> Status {
        let shared = self.shared();
        Status {
            phase: shared.phase,
            check_at_startup: shared.check_at_startup,
        }
    }

    /// Once per start. A version already prepared is reported without asking
    /// anything; so is one which the launcher could not swap in.
    pub(super) fn begin_startup(&self) -> Option<Job> {
        let installation = self.installation.as_ref()?;
        let ready = installation
            .ready()
            .filter(|version| *version > self.current);
        let mut shared = self.shared();
        if let Some(version) = ready {
            shared.phase = Phase::Ready { version };
            return None;
        }
        if !shared.check_at_startup {
            return None;
        }
        shared.phase = Phase::Checking;
        Some(Job::Check { at_startup: true })
    }

    /// None while something is under way, or once a version is ready.
    pub(super) fn begin_check(&self) -> Option<Job> {
        let mut shared = self.shared();
        if matches!(
            shared.phase,
            Phase::Unavailable
                | Phase::Checking
                | Phase::Downloading { .. }
                | Phase::Preparing { .. }
                | Phase::Ready { .. }
        ) {
            return None;
        }
        shared.phase = Phase::Checking;
        Some(Job::Check { at_startup: false })
    }

    /// Only for a version found, or after a failure to prepare it.
    pub(super) fn begin_download(&self) -> Option<Job> {
        let mut shared = self.shared();
        if !matches!(shared.phase, Phase::Available { .. } | Phase::Failed { .. }) {
            return None;
        }
        let known = shared.known.clone()?;
        let fresh = known
            .verified
            .is_some_and(|verified| verified.elapsed() < self.fresh);
        shared.phase = Phase::Downloading {
            version: known.manifest.version,
            received: 0,
            total: known.manifest.size,
        };
        shared.cancel = Arc::default();
        Some(Job::Download {
            manifest: fresh.then_some(known.manifest),
            cancel: shared.cancel.clone(),
        })
    }

    pub(super) fn cancel(&self) {
        self.shared().cancel.store(true, Ordering::Relaxed);
    }

    pub(super) fn run(&self, job: Job) {
        let Some(installation) = &self.installation else {
            return;
        };
        match job {
            Job::Check { at_startup } => {
                let phase = match self.search(installation) {
                    // Silent at startup: nothing is known.
                    Err(_) if at_startup => Phase::Idle,
                    Err(_) => Phase::CheckFailed,
                    Ok(None) => Phase::UpToDate,
                    Ok(Some(manifest)) => {
                        // Not offered by itself once it, or a newer one, failed.
                        if at_startup
                            && installation
                                .refused()
                                .is_some_and(|refused| manifest.version <= refused)
                        {
                            Phase::Idle
                        } else {
                            self.available(installation, manifest.version)
                        }
                    }
                };
                self.set(phase);
            }
            Job::Download { manifest, cancel } => {
                let phase = self.download(installation, manifest, &cancel);
                let mut shared = self.shared();
                if matches!(phase, Phase::Failed { .. })
                    && let Some(known) = &mut shared.known
                {
                    known.verified = None;
                }
                shared.phase = phase;
            }
        }
    }

    fn search(&self, installation: &Installation) -> Result<Option<Arc<Manifest>>, Error> {
        let found = release::search(installation, &self.origin, self.key.as_ref(), self.current)?;
        Ok(found.map(|manifest| {
            let manifest = Arc::new(manifest);
            self.shared().known = Some(Known {
                manifest: manifest.clone(),
                verified: Some(Instant::now()),
            });
            manifest
        }))
    }

    fn available(&self, installation: &Installation, version: Version) -> Phase {
        Phase::Available {
            version,
            refused: installation.refused() == Some(version),
        }
    }

    fn download(
        &self,
        installation: &Installation,
        manifest: Option<Arc<Manifest>>,
        cancel: &AtomicBool,
    ) -> Phase {
        let failed = |error: Error| Phase::Failed {
            reason: error.into(),
        };
        let manifest = match manifest {
            Some(manifest) => manifest,
            None => match self.search(installation) {
                Ok(Some(manifest)) => manifest,
                Ok(None) => return Phase::UpToDate,
                Err(error) => return failed(error),
            },
        };
        let version = manifest.version;
        if cancel.load(Ordering::Relaxed) {
            return self.available(installation, version);
        }
        // `refuse` is left in place: only the launcher writes it, and the
        // launcher does not read it. A version prepared again is swapped in.
        let prepared = staging::prepare(
            installation,
            &self.origin,
            &manifest,
            Limits::default(),
            cancel,
            &mut |received, total| {
                self.set(if received < total {
                    Phase::Downloading {
                        version,
                        received,
                        total,
                    }
                } else {
                    Phase::Preparing { version }
                });
            },
        );
        match prepared {
            Ok(()) => Phase::Ready { version },
            Err(Error::Cancelled) => self.available(installation, version),
            Err(error) => failed(error),
        }
    }

    /// Turning the check off does not stop what the user started.
    pub(super) fn set_check_at_startup(&self, enabled: bool) -> Result<(), Failure> {
        let directory = self.settings.as_deref().ok_or(Failure::Other)?;
        write_setting(directory, enabled).map_err(|_| Failure::Other)?;
        self.shared().check_at_startup = enabled;
        Ok(())
    }
}

/// On when never set. Off when it cannot be read: never ask the network against
/// a choice.
fn read_setting(directory: &Path) -> bool {
    let path = directory.join(SETTING);
    if validate_local(&path, true).is_err() {
        return false;
    }
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) => return error.kind() == io::ErrorKind::NotFound,
    };
    let mut bytes = Vec::new();
    file.take(OFF.len() as u64 + 1)
        .read_to_end(&mut bytes)
        .is_ok()
        && bytes == ON
}

fn write_setting(directory: &Path, enabled: bool) -> io::Result<()> {
    let path = directory.join(SETTING);
    validate_local(&path, true).map_err(|_| io::Error::other("unsafe settings path"))?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(if enabled { ON } else { OFF })?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[derive(Clone)]
pub(in crate::experimental) struct Updates(Arc<Updater>);

impl Updates {
    /// Starts the check in the background, if there is one to make. Nothing
    /// waits for it, and closing the application abandons it.
    pub(in crate::experimental) fn start(version: &str) -> Self {
        let updates = Self(Arc::new(Updater::new(
            super::current(),
            Origin::built_in(),
            PublicKey::embedded(),
            Version::parse(version),
            ModelPreferences::settings_directory().ok(),
            FRESH,
        )));
        updates.spawn(updates.0.begin_startup());
        updates
    }

    fn spawn(&self, job: Option<Job>) {
        if let Some(job) = job {
            let updater = self.0.clone();
            thread::spawn(move || updater.run(job));
        }
    }
}

#[tauri::command]
pub(in crate::experimental) fn get_update_status(updates: tauri::State<'_, Updates>) -> Status {
    updates.0.status()
}

#[tauri::command]
pub(in crate::experimental) fn check_for_update(updates: tauri::State<'_, Updates>) -> Status {
    updates.spawn(updates.0.begin_check());
    updates.0.status()
}

#[tauri::command]
pub(in crate::experimental) fn start_update(updates: tauri::State<'_, Updates>) -> Status {
    updates.spawn(updates.0.begin_download());
    updates.0.status()
}

#[tauri::command]
pub(in crate::experimental) fn cancel_update(updates: tauri::State<'_, Updates>) -> Status {
    updates.0.cancel();
    updates.0.status()
}

#[tauri::command]
pub(in crate::experimental) async fn set_update_check(
    updates: tauri::State<'_, Updates>,
    enabled: bool,
) -> Result<Status, Failure> {
    updates.0.set_check_at_startup(enabled)?;
    Ok(updates.0.status())
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
