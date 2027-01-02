use super::{staging::prepare, test_support::*, *};
use std::{collections::BTreeMap, ffi::OsString, fs, io};

const VERSION: &str = "1.1.0";

/// The state a confirmed trial of `VERSION` leaves: the new application in
/// place, the previous one aside, the new root files staged.
fn confirmed() -> Installed {
    let installed = Installed::new();
    for folder in ["ancien/lib", "racine"] {
        fs::create_dir_all(installed.work(folder)).unwrap();
    }
    for (name, content) in [
        ("ancien/lib/a.dll", "previous library"),
        ("racine/PseudoCraft.exe", "new launcher"),
        ("racine/LISEZ-MOI.txt", "new read me"),
        ("racine/VERSION.txt", "new commit"),
        ("essai", VERSION),
        ("lance", VERSION),
        ("refuse", "1.0.5"),
    ] {
        fs::write(installed.work(name), content).unwrap();
    }
    installed.installation().confirm(VERSION).unwrap();
    installed
}

fn finish(installed: &Installed) -> Result<(), Error> {
    installed
        .installation()
        .finish(VERSION, &mut || false, &mut || Ok(()))
}

fn work_files(installed: &Installed) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(installed.root.join("_mise-a-jour"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[track_caller]
fn assert_finished(installed: &Installed) {
    assert_eq!(work_files(installed), ["refuse", "verrou"]);
    for (name, content) in [
        ("PseudoCraft.exe", "new launcher"),
        ("LISEZ-MOI.txt", "new read me"),
        ("VERSION.txt", "new commit"),
    ] {
        assert_eq!(
            fs::read_to_string(installed.root.join(name)).unwrap(),
            content
        );
    }
    assert_eq!(
        fs::read_to_string(
            installed
                .root
                .join("_application/PseudoCraft-TXT-EXPERIMENTAL.exe")
        )
        .unwrap(),
        "old application",
        "the application folder is never touched here"
    );
}

#[test]
fn only_a_trial_of_this_version_is_confirmed() {
    let installed = Installed::new();
    let installation = installed.installation();
    let everything = || -> BTreeMap<_, _> {
        let mut found = snapshot(&installed.root);
        let work = installed.root.join("_mise-a-jour");
        if work.is_dir() {
            found.extend(snapshot(&work));
        }
        found
    };
    // No work folder, then no trial.
    let before = everything();
    installation.confirm(VERSION).unwrap();
    assert_eq!(everything(), before);
    assert!(!installed.root.join("_mise-a-jour").exists());
    fs::create_dir(installed.root.join("_mise-a-jour")).unwrap();
    fs::write(installed.work("pret"), VERSION).unwrap();
    for trial in [None, Some("1.2.0"), Some("")] {
        if let Some(trial) = trial {
            fs::write(installed.work("essai"), trial).unwrap();
        }
        let before = everything();
        installation.confirm(VERSION).unwrap();
        finish(&installed).unwrap();
        assert_eq!(everything(), before, "{trial:?}");
    }
    fs::write(installed.work("essai"), VERSION).unwrap();
    installation.confirm(VERSION).unwrap();
    installation.confirm(VERSION).unwrap();
    assert_eq!(
        fs::read_to_string(installed.work("confirme")).unwrap(),
        VERSION
    );
}

#[test]
fn a_confirmation_which_cannot_be_written_is_an_error() {
    let installed = Installed::new();
    fs::create_dir_all(installed.work("confirme/taken")).unwrap();
    fs::write(installed.work("essai"), VERSION).unwrap();
    assert!(installed.installation().confirm(VERSION).is_err());
    // A trial which cannot be read is not taken as absent.
    fs::remove_file(installed.work("essai")).unwrap();
    fs::create_dir(installed.work("essai")).unwrap();
    assert!(installed.installation().confirm(VERSION).is_err());
}

#[test]
fn a_confirmed_update_is_cleaned_up_keeping_the_refused_version() {
    let installed = confirmed();
    finish(&installed).unwrap();
    assert_finished(&installed);
    assert_eq!(
        installed.installation().refused().map(|v| v.to_string()),
        Some("1.0.5".into())
    );
    // Again, with nothing left to do.
    finish(&installed).unwrap();
    assert_finished(&installed);
}

#[test]
fn an_interruption_after_any_step_is_finished_by_the_next_start() {
    let mut steps = 0;
    confirmed()
        .installation()
        .finish(VERSION, &mut || false, &mut || {
            steps += 1;
            Ok(())
        })
        .unwrap();
    // Three root files, their folder, `ancien`, `lance`, `essai`, `confirme`.
    assert_eq!(steps, 8);
    for stop in 1..=steps {
        let installed = confirmed();
        let mut done = 0;
        let result = installed
            .installation()
            .finish(VERSION, &mut || false, &mut || {
                done += 1;
                if done == stop {
                    Err(Error::Cancelled)
                } else {
                    Ok(())
                }
            });
        assert_eq!(result, Err(Error::Cancelled), "{stop}");
        // The new application stays complete, and until the very end the
        // launcher still reads it as confirmed: no way back.
        if stop < steps {
            assert_eq!(
                fs::read_to_string(installed.work("confirme")).unwrap(),
                VERSION
            );
        }
        // The next start confirms, then finishes.
        installed.installation().confirm(VERSION).unwrap();
        finish(&installed).unwrap();
        assert_finished(&installed);
    }
}

#[test]
fn a_previous_version_half_removed_is_removed_later() {
    let installed = confirmed();
    fs::remove_file(installed.work("ancien/lib/a.dll")).unwrap();
    finish(&installed).unwrap();
    assert_finished(&installed);
}

#[cfg(windows)]
#[test]
fn a_launcher_still_running_postpones_the_cleanup() {
    use std::os::windows::fs::OpenOptionsExt;
    let installed = confirmed();
    let running = fs::File::options()
        .read(true)
        .share_mode(0)
        .open(installed.root.join("PseudoCraft.exe"))
        .unwrap();
    let mut asked = 0;
    let result = installed.installation().finish(
        VERSION,
        &mut || {
            asked += 1;
            asked < 3
        },
        &mut || Ok(()),
    );
    assert!(result.is_err());
    assert_eq!(asked, 3);
    drop(running);
    // Nothing was removed, so the launcher will not go back.
    assert_eq!(
        work_files(&installed),
        [
            "ancien", "confirme", "essai", "lance", "racine", "refuse", "verrou"
        ]
    );
    assert_eq!(fs::read_dir(installed.work("racine")).unwrap().count(), 3);
    finish(&installed).unwrap();
    assert_finished(&installed);
}

#[test]
fn nothing_else_is_prepared_until_the_cleanup_is_done() {
    let installed = confirmed();
    let prepare = || {
        prepare(
            &installed.installation(),
            &Server::start().origin(),
            &super::manifest::Manifest {
                version: version("1.2.0"),
                file: "x".into(),
                size: 1,
                sha256: String::new(),
            },
            Default::default(),
            &Default::default(),
            &mut |_, _| {},
        )
    };
    assert_eq!(prepare(), Err(Error::TrialPending));
}

#[test]
fn only_a_staged_version_opened_without_the_launcher_is_handed_over() {
    let installed = Installed::new();
    let installation = installed.installation();
    let mut started = Vec::new();
    let mut hand_over = |arguments: &[&str], works: bool| {
        installation.hand_over(arguments.iter().map(OsString::from), |launcher| {
            started.push(launcher.to_path_buf());
            if works {
                Ok(())
            } else {
                Err(io::ErrorKind::NotFound.into())
            }
        })
    };
    assert!(!hand_over(&[], true));
    fs::create_dir(installed.root.join("_mise-a-jour")).unwrap();
    assert!(!hand_over(&[], true));
    fs::write(installed.work("pret"), VERSION).unwrap();
    assert!(!hand_over(&["--depuis-lanceur"], true));
    assert!(!hand_over(&["other", "--depuis-lanceur"], true));
    // A launcher which cannot start leaves the application running.
    assert!(!hand_over(&[], false));
    assert!(hand_over(&["unknown"], true));
    fs::write(installed.work("essai"), VERSION).unwrap();
    assert!(!hand_over(&[], true));
    assert_eq!(
        started,
        [
            installed.root.join("PseudoCraft.exe"),
            installed.root.join("PseudoCraft.exe")
        ]
    );
}
