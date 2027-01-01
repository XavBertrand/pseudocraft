//! The packs the names version needs, installed by one click or from one
//! folder. Each keeps its own checks, lock and partial files.
use crate::{
    base_pack,
    model_store::{self, Error, Install},
    ocr_preview::cache::Pack,
};
use serde::Serialize;
use std::path::Path;

/// Where each pack lives.
pub struct Folders<'a> {
    pub detection: &'a Path,
    /// The reading, orientation and table models share a folder.
    pub ocr: &'a Path,
    #[cfg(feature = "audio")]
    pub audio: &'a Path,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Detection,
    Reading,
    Orientation,
    Tables,
    #[cfg(feature = "audio")]
    Transcription,
}

const STEPS: &[Step] = &[
    Step::Detection,
    Step::Reading,
    Step::Orientation,
    Step::Tables,
    #[cfg(feature = "audio")]
    Step::Transcription,
];

fn ocr_pack(step: Step) -> Option<Pack> {
    match step {
        Step::Detection => None,
        Step::Reading => Some(Pack::Base),
        Step::Orientation => Some(Pack::Orientation),
        Step::Tables => Some(Pack::Slanet),
        #[cfg(feature = "audio")]
        Step::Transcription => None,
    }
}

fn size(step: Step) -> u64 {
    #[cfg(feature = "audio")]
    if step == Step::Transcription {
        return crate::audio_pack::bytes();
    }
    ocr_pack(step).map_or_else(base_pack::bytes, |pack| {
        pack.assets().iter().map(|asset| asset.bytes).sum()
    })
}

/// The bytes of everything one click installs.
pub fn total() -> u64 {
    STEPS.iter().copied().map(size).sum()
}

fn step_received(folders: &Folders, step: Step) -> u64 {
    #[cfg(feature = "audio")]
    if step == Step::Transcription {
        return model_store::received(folders.audio, &crate::audio_pack::FILES);
    }
    match ocr_pack(step) {
        Some(pack) => model_store::received(folders.ocr, pack.assets()),
        None => base_pack::received(folders.detection),
    }
}

/// Where one step stands on disk. Sizes only: whether a pack is sound is
/// told by its verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct StepState {
    pub step: Step,
    pub bytes: u64,
    pub received: u64,
    /// A file it expects is partly there.
    pub interrupted: bool,
}

/// Every step of the one click, in the order they are installed.
pub fn steps(folders: &Folders) -> Vec<StepState> {
    STEPS
        .iter()
        .map(|&step| StepState {
            step,
            bytes: size(step),
            received: step_received(folders, step),
            interrupted: step_interrupted(folders, step),
        })
        .collect()
}

fn step_interrupted(folders: &Folders, step: Step) -> bool {
    #[cfg(feature = "audio")]
    if step == Step::Transcription {
        return model_store::interrupted(folders.audio, &crate::audio_pack::FILES);
    }
    match ocr_pack(step) {
        Some(pack) => model_store::interrupted(folders.ocr, pack.assets()),
        None => base_pack::interrupted(folders.detection),
    }
}

fn ocr(
    folders: &Folders,
    pack: Pack,
    previous: Option<&Path>,
    allowed: impl Fn() -> bool,
    progress: impl FnMut(u64, u64),
) -> Result<(), Error> {
    Install {
        dir: folders.ocr,
        lock: pack.lock(),
        previous,
        origin: model_store::PUBLIC,
    }
    .run(pack.assets(), allowed, progress)
}

/// Fetches what is absent, one pack after the other. `progress` gets the step
/// and the bytes done out of everything.
pub fn install(
    folders: &Folders,
    allowed: impl Fn() -> bool,
    mut progress: impl FnMut(Step, u64, u64),
) -> Result<(), Error> {
    let all = total();
    let mut before = 0;
    for &step in STEPS {
        if !allowed() {
            return Err(Error::Cancelled);
        }
        let size = size(step);
        progress(step, before + step_received(folders, step), all);
        // A pack reports the bytes of its absent files only: the rest is done.
        let step_progress =
            |done: u64, absent: u64| progress(step, before + size - absent + done, all);
        match ocr_pack(step) {
            Some(pack) => ocr(folders, pack, None, &allowed, step_progress),
            #[cfg(feature = "audio")]
            None if step == Step::Transcription => {
                crate::audio_pack::prepare(folders.audio, &allowed, step_progress)
            }
            None => base_pack::prepare(folders.detection, &allowed, step_progress),
        }?;
        before += size;
    }
    Ok(())
}

/// Copies every pack the folder holds whole, with the checks of a download. A
/// folder which completes nothing is refused.
pub fn import(folders: &Folders, source: &Path) -> Result<(), Error> {
    let (mut completed, mut wanting) = (false, false);
    for &step in STEPS {
        let present = |source| match ocr_pack(step) {
            Some(pack) => ocr(folders, pack, source, || false, |_, _| {}),
            #[cfg(feature = "audio")]
            None if step == Step::Transcription => match source {
                Some(source) => crate::audio_pack::import(folders.audio, source),
                None => crate::audio_pack::prepare(folders.audio, || false, |_, _| {}),
            },
            None => match source {
                Some(source) => base_pack::import(folders.detection, source, |_, _| {}),
                None => base_pack::prepare(folders.detection, || false, |_, _| {}),
            },
        };
        if present(None).is_ok() {
            continue;
        }
        match present(Some(source)) {
            Ok(()) => completed = true,
            // This folder does not hold that pack.
            Err(Error::Missing | Error::Integrity) => wanting = true,
            Err(other) => return Err(other),
        }
    }
    if wanting && !completed {
        return Err(Error::Integrity);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn the_one_click_is_about_the_size_shown_and_counts_what_is_held() {
        let shown = if cfg!(feature = "audio") {
            2_000_000_000..2_050_000_000
        } else {
            1_150_000_000..1_200_000_000
        };
        assert!(shown.contains(&total()), "{}", total());
        let (detection, ocr) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let folders = Folders {
            detection: detection.path(),
            ocr: ocr.path(),
            #[cfg(feature = "audio")]
            audio: ocr.path(),
        };
        let received = || steps(&folders).iter().map(|s| s.received).sum::<u64>();
        assert_eq!(
            steps(&folders).iter().map(|s| s.bytes).sum::<u64>(),
            total()
        );
        assert_eq!(received(), 0);
        fs::write(detection.path().join("NOTICE"), [0; 1407]).unwrap();
        assert_eq!(received(), 1407);
        // A partial file nothing expects does not count.
        fs::write(ocr.path().join("latin.0123.part"), b"cut").unwrap();
        assert!(steps(&folders).iter().all(|s| !s.interrupted));
    }

    #[test]
    fn without_permission_nothing_is_fetched_and_a_foreign_folder_is_refused() {
        let (detection, ocr) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let folders = Folders {
            detection: detection.path(),
            ocr: ocr.path(),
            #[cfg(feature = "audio")]
            audio: ocr.path(),
        };
        assert_eq!(
            install(&folders, || false, |_, _, _| {}),
            Err(Error::Cancelled)
        );
        let source = tempfile::tempdir().unwrap();
        fs::write(source.path().join("NOTICE"), b"other").unwrap();
        assert_eq!(import(&folders, source.path()), Err(Error::Integrity));
        assert!(steps(&folders).iter().all(|s| s.received == 0));
    }
}
