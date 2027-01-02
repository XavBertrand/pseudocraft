use super::*;
use crate::experimental::update::{
    manifest::tests::Signer,
    test_support::{self as support, GOOD, Installed, Reply, Server},
};
use std::fs;

const ZIP_PATH: &str =
    "/XavBertrand/pseudocraft/releases/download/v1.1.0/PseudoCraft-1.1.0-Windows-x64.zip";

struct World {
    installed: Installed,
    server: Server,
    signer: Signer,
    settings: tempfile::TempDir,
}

impl World {
    /// Version 1.1.0 is published, for an installation of 1.0.0.
    fn new() -> Self {
        let world = Self {
            installed: Installed::new(),
            server: Server::start(),
            signer: Signer::new(),
            settings: tempfile::tempdir().unwrap(),
        };
        world.publish("1.1.0");
        world
    }

    fn publish(&self, version: &str) {
        support::list(
            &self.server,
            &[support::entry(&format!("v{version}"), false, false)],
        );
        support::publish(&self.server, &self.signer, version, &support::zip_of(&GOOD));
    }

    fn updater(&self) -> Updater {
        self.with(Some(self.installed.installation()), true, FRESH)
    }

    fn with(&self, installation: Option<Installation>, key: bool, fresh: Duration) -> Updater {
        Updater::new(
            installation,
            self.server.origin(),
            key.then(|| self.signer.public()),
            Version::parse("1.0.0"),
            Some(self.settings.path().to_path_buf()),
            fresh,
        )
    }

    fn write_work(&self, name: &str, content: &str) {
        fs::create_dir_all(self.installed.work("")).unwrap();
        fs::write(self.installed.work(name), content).unwrap();
    }

    fn requests_for(&self, part: &str) -> usize {
        let requests = self.server.requests();
        requests
            .iter()
            .filter(|request| request.contains(part))
            .count()
    }
}

fn version(text: &str) -> Version {
    support::version(text)
}

fn run(updater: &Updater, job: Option<Job>) -> Phase {
    updater.run(job.expect("something to do"));
    updater.status().phase
}

fn available(text: &str, refused: bool) -> Phase {
    Phase::Available {
        version: version(text),
        refused,
    }
}

#[test]
fn a_check_then_a_download_end_ready() {
    let world = World::new();
    let updater = world.updater();
    assert_eq!(updater.status().phase, Phase::Idle);
    let job = updater.begin_startup();
    assert_eq!(updater.status().phase, Phase::Checking);
    assert_eq!(run(&updater, job), available("1.1.0", false));
    let job = updater.begin_download();
    assert_eq!(
        updater.status().phase,
        Phase::Downloading {
            version: version("1.1.0"),
            received: 0,
            total: support::zip_of(&GOOD).len() as u64,
        }
    );
    assert_eq!(
        run(&updater, job),
        Phase::Ready {
            version: version("1.1.0")
        }
    );
    assert!(world.installed.work("pret").is_file());
    world.installed.assert_application_untouched();
    // Nothing else starts once a version is ready.
    assert!(updater.begin_check().is_none());
    assert!(updater.begin_download().is_none());
}

#[test]
fn one_check_or_preparation_at_a_time() {
    let world = World::new();
    let updater = world.updater();
    let check = updater.begin_check();
    assert!(updater.begin_check().is_none());
    assert!(updater.begin_download().is_none());
    run(&updater, check);
    let download = updater.begin_download();
    assert!(updater.begin_download().is_none());
    assert!(updater.begin_check().is_none());
    run(&updater, download);
    assert_eq!(world.requests_for(ZIP_PATH), 1);
}

#[test]
fn a_cancelled_download_is_offered_again_and_leaves_nothing() {
    let world = World::new();
    let updater = world.updater();
    run(&updater, updater.begin_check());
    let job = updater.begin_download();
    updater.cancel();
    assert_eq!(run(&updater, job), available("1.1.0", false));
    world.installed.assert_untouched();
    // The cancellation does not outlive its download.
    assert_eq!(
        run(&updater, updater.begin_download()),
        Phase::Ready {
            version: version("1.1.0")
        }
    );
}

#[test]
fn after_a_failure_the_release_is_searched_again_before_downloading() {
    let world = World::new();
    let updater = world.updater();
    run(&updater, updater.begin_check());
    world.server.set(ZIP_PATH, Reply::ok("not what was signed"));
    assert_eq!(
        run(&updater, updater.begin_download()),
        Phase::Failed {
            reason: Failure::Invalid
        }
    );
    world.installed.assert_untouched();
    assert_eq!(world.requests_for("per_page"), 1);
    world.publish("1.1.0");
    assert_eq!(
        run(&updater, updater.begin_download()),
        Phase::Ready {
            version: version("1.1.0")
        }
    );
    assert_eq!(world.requests_for("per_page"), 2);
}

#[test]
fn an_old_description_is_searched_again_and_a_recent_one_is_not() {
    for (fresh, searches) in [(FRESH, 1), (Duration::ZERO, 2)] {
        let world = World::new();
        let updater = world.with(Some(world.installed.installation()), true, fresh);
        run(&updater, updater.begin_check());
        run(&updater, updater.begin_download());
        assert_eq!(world.requests_for("per_page"), searches);
    }
}

#[test]
fn a_startup_failure_is_silent_and_a_requested_one_is_told() {
    let world = World::new();
    let updater = world.updater();
    world.server.set(support::LIST, Reply::redirect("/nowhere"));
    assert_eq!(run(&updater, updater.begin_startup()), Phase::Idle);
    assert_eq!(run(&updater, updater.begin_check()), Phase::CheckFailed);
    // There is nothing to download.
    assert!(updater.begin_download().is_none());
}

#[test]
fn nothing_newer_is_up_to_date() {
    let world = World::new();
    support::list(&world.server, &[]);
    let updater = world.updater();
    assert_eq!(run(&updater, updater.begin_check()), Phase::UpToDate);
}

#[test]
fn turned_off_the_startup_asks_nothing_and_a_requested_check_still_does() {
    let world = World::new();
    world.updater().set_check_at_startup(false).unwrap();
    let updater = world.updater();
    assert!(!updater.status().check_at_startup);
    assert!(updater.begin_startup().is_none());
    assert_eq!(updater.status().phase, Phase::Idle);
    assert!(world.server.requests().is_empty());
    assert_eq!(
        run(&updater, updater.begin_check()),
        available("1.1.0", false)
    );
}

#[test]
fn turning_the_check_off_does_not_stop_a_started_download() {
    let world = World::new();
    let updater = world.updater();
    run(&updater, updater.begin_check());
    let job = updater.begin_download();
    updater.set_check_at_startup(false).unwrap();
    assert_eq!(
        run(&updater, job),
        Phase::Ready {
            version: version("1.1.0")
        }
    );
}

#[test]
fn a_version_already_prepared_is_reported_without_asking() {
    let world = World::new();
    world.write_work("pret", "1.1.0");
    let updater = world.updater();
    assert!(updater.begin_startup().is_none());
    let ready = Phase::Ready {
        version: version("1.1.0"),
    };
    assert_eq!(updater.status().phase, ready);
    world.publish("1.2.0");
    assert!(updater.begin_check().is_none());
    assert_eq!(updater.status().phase, ready);
    assert!(world.server.requests().is_empty());
}

#[test]
fn a_preparation_which_is_not_newer_is_ignored() {
    let world = World::new();
    world.write_work("pret", "1.0.0");
    let updater = world.updater();
    assert_eq!(
        run(&updater, updater.begin_startup()),
        available("1.1.0", false)
    );
}

#[test]
fn a_refused_version_is_only_offered_when_asked_for() {
    for refused in ["1.1.0", "1.2.0"] {
        let world = World::new();
        world.write_work("refuse", refused);
        let updater = world.updater();
        assert_eq!(run(&updater, updater.begin_startup()), Phase::Idle);
        assert!(updater.begin_download().is_none());
        assert_eq!(
            run(&updater, updater.begin_check()),
            available("1.1.0", refused == "1.1.0")
        );
        assert_eq!(
            run(&updater, updater.begin_download()),
            Phase::Ready {
                version: version("1.1.0")
            }
        );
        assert!(world.installed.work("refuse").is_file());
    }
}

#[test]
fn a_version_newer_than_the_refused_one_is_offered() {
    let world = World::new();
    world.write_work("refuse", "1.0.5");
    let updater = world.updater();
    assert_eq!(
        run(&updater, updater.begin_startup()),
        available("1.1.0", false)
    );
}

#[test]
fn without_a_portable_layout_or_a_key_nothing_is_ever_asked() {
    let world = World::new();
    for updater in [
        world.with(None, true, FRESH),
        world.with(Some(world.installed.installation()), false, FRESH),
    ] {
        assert!(updater.begin_startup().is_none());
        assert!(updater.begin_check().is_none());
        assert!(updater.begin_download().is_none());
        assert_eq!(updater.status().phase, Phase::Unavailable);
    }
    assert!(world.server.requests().is_empty());
}

#[test]
fn the_setting_is_on_until_chosen_and_off_when_it_cannot_be_read() {
    let directory = tempfile::tempdir().unwrap();
    assert!(read_setting(directory.path()));
    for enabled in [false, true, false] {
        write_setting(directory.path(), enabled).unwrap();
        assert_eq!(read_setting(directory.path()), enabled);
    }
    for content in ["", "On", "on\n", "yes", &"on".repeat(40)] {
        fs::write(directory.path().join(SETTING), content).unwrap();
        assert!(!read_setting(directory.path()), "{content:?}");
    }
    fs::remove_file(directory.path().join(SETTING)).unwrap();
    fs::create_dir(directory.path().join(SETTING)).unwrap();
    assert!(!read_setting(directory.path()));
}

#[test]
fn a_setting_which_cannot_be_written_is_reported_and_unchanged() {
    let world = World::new();
    let updater = world.updater();
    fs::create_dir(world.settings.path().join(SETTING)).unwrap();
    let before = updater.status().check_at_startup;
    assert_eq!(updater.set_check_at_startup(!before), Err(Failure::Other));
    assert_eq!(updater.status().check_at_startup, before);
}

#[test]
fn the_interface_receives_typed_codes_only() {
    let json = |phase| {
        serde_json::to_value(Status {
            phase,
            check_at_startup: true,
        })
        .unwrap()
    };
    assert_eq!(
        json(Phase::Downloading {
            version: version("1.2.3"),
            received: 1,
            total: 2,
        }),
        serde_json::json!({"state": "downloading", "version": "1.2.3",
            "received": 1, "total": 2, "check_at_startup": true})
    );
    assert_eq!(
        json(Phase::Failed {
            reason: Failure::DiskFull
        }),
        serde_json::json!({"state": "failed", "reason": "disk_full", "check_at_startup": true})
    );
    for (error, reason) in [
        (Error::Network, Failure::Network),
        (Error::DiskFull, Failure::DiskFull),
        (Error::NotWritable, Failure::NotWritable),
        (Error::Integrity, Failure::Invalid),
        (Error::Archive, Failure::Invalid),
        (Error::Busy, Failure::Busy),
        (Error::TrialPending, Failure::Busy),
        (Error::UnsafeFolder, Failure::Other),
        (Error::Response, Failure::Other),
        (Error::Disk, Failure::Other),
    ] {
        assert_eq!(Failure::from(error), reason);
    }
}
