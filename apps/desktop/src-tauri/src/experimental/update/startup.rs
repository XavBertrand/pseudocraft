//! The application's side of the swap: hand over to the launcher, confirm that
//! this version runs, then clean up. The launcher is `tools/m3b/windows-prerequisites`.
use super::{
    Error, Installation, LAUNCHER,
    archive::ROOT_FILES,
    manifest::Version,
    staging::{
        self, APPLICATION_PREVIOUS, CONFIRMED, LAUNCHED, READY, REFUSED, ROOT_NEXT, TRIAL, WORK,
    },
};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
    thread,
    time::{Duration, Instant},
};

/// The argument the launcher opens the application with.
const FROM_LAUNCHER: &str = "--depuis-lanceur";
/// The launcher closes once the version is confirmed; it may take a moment.
const LAUNCHER_WAIT: Duration = Duration::from_secs(20);

impl Installation {
    /// A staged version, and an application opened without the launcher (a
    /// pinned shortcut): the launcher is started to swap it. True when this
    /// process must now exit.
    pub(super) fn hand_over(
        &self,
        arguments: impl IntoIterator<Item = OsString>,
        start: impl FnOnce(&Path) -> io::Result<()>,
    ) -> bool {
        let work = self.root.join(WORK);
        // The argument prevents any loop.
        !arguments
            .into_iter()
            .any(|argument| argument == FROM_LAUNCHER)
            && work.join(READY).is_file()
            && matches!(work.join(TRIAL).try_exists(), Ok(false))
            && start(&self.root.join(LAUNCHER)).is_ok()
    }

    /// Tells the launcher that this version runs. Must succeed before the case
    /// database is opened: once it is migrated, there is no going back. Without
    /// a trial of this version, nothing is touched.
    pub(super) fn confirm(&self, version: &str) -> Result<(), Error> {
        let work = self.root.join(WORK);
        if read_state(&work.join(TRIAL))?.as_deref() != Some(version) {
            return Ok(());
        }
        // Already said: the launcher may be reading it.
        if read_state(&work.join(CONFIRMED)).is_ok_and(|said| said.as_deref() == Some(version)) {
            return Ok(());
        }
        let mut file = tempfile::NamedTempFile::new_in(&work)?;
        file.write_all(version.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(work.join(CONFIRMED))
            .map_err(|error| Error::from(error.error))?;
        Ok(())
    }

    /// Finishes a confirmed update: the root files, then the previous version
    /// and the state, `confirme` last. Every step can be done again, so an
    /// interruption is finished by the next start.
    ///
    /// `retry` is asked while a root file cannot be replaced, and `done` is told
    /// of every change.
    pub(super) fn finish(
        &self,
        version: &str,
        retry: &mut dyn FnMut() -> bool,
        done: &mut dyn FnMut() -> Result<(), Error>,
    ) -> Result<(), Error> {
        let work = self.root.join(WORK);
        let confirmed = work.join(CONFIRMED);
        if read_state(&confirmed)?.is_none() {
            return Ok(());
        }
        // The same lock as a preparation.
        let work = staging::work_folder(&self.root)?;
        let _lock = staging::lock(&work)?;
        match read_state(&work.join(TRIAL))? {
            // Only the last step was missing.
            None => {
                staging::remove(&confirmed)?;
                return done();
            }
            Some(trial)
                if trial == version && read_state(&confirmed)?.as_deref() == Some(version) => {}
            Some(_) => return Ok(()),
        }
        let next = work.join(ROOT_NEXT);
        for name in ROOT_FILES {
            let file = next.join(name);
            if staging::look(&file)?.is_none() {
                continue;
            }
            // Atomic; refused while the launcher is still running.
            while let Err(error) = fs::rename(&file, self.root.join(name)) {
                if !retry() {
                    return Err(error.into());
                }
            }
            done()?;
        }
        for name in [ROOT_NEXT, APPLICATION_PREVIOUS, LAUNCHED, TRIAL, CONFIRMED] {
            staging::remove(&work.join(name))?;
            done()?;
        }
        Ok(())
    }

    /// The version prepared and not yet swapped in.
    pub(super) fn ready(&self) -> Option<Version> {
        let text = read_state(&self.root.join(WORK).join(READY)).ok()??;
        Version::parse(&text)
    }

    /// The version which was refused or did not start, not to be offered again
    /// by itself. A newer one is.
    pub(super) fn refused(&self) -> Option<Version> {
        let text = read_state(&self.root.join(WORK).join(REFUSED)).ok()??;
        Version::parse(&text)
    }
}

fn read_state(path: &Path) -> Result<Option<String>, Error> {
    // Absent, its folder included: there is no state.
    if !path.try_exists()? {
        return Ok(None);
    }
    let mut text = String::new();
    File::open(path)?.take(64).read_to_string(&mut text)?;
    Ok(Some(text.trim().to_owned()))
}

pub(super) fn current() -> Option<Installation> {
    Installation::of(&std::env::current_exe().ok()?)
}

/// Before any window is created. True when this process must exit.
pub(in crate::experimental) fn handed_over() -> bool {
    current().is_some_and(|installation| {
        installation.hand_over(std::env::args_os().skip(1), |launcher| {
            std::process::Command::new(launcher)
                .current_dir(launcher.parent().unwrap_or(launcher))
                .spawn()
                .map(drop)
        })
    })
}

/// Confirms this version, then cleans up in the background, which blocks nothing.
pub(in crate::experimental) fn confirm_start(version: &str) -> Result<(), Error> {
    let Some(installation) = current() else {
        return Ok(());
    };
    installation.confirm(version)?;
    let version = version.to_owned();
    thread::spawn(move || {
        let started = Instant::now();
        // What fails is finished at a next start.
        let _ = installation.finish(
            &version,
            &mut || {
                thread::sleep(Duration::from_millis(250));
                started.elapsed() < LAUNCHER_WAIT
            },
            &mut || Ok(()),
        );
    });
    Ok(())
}
