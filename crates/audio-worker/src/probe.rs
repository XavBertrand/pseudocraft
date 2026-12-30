//! Qualification build only. When `probe.json` is in the current directory, tries
//! what the confinement must forbid and prints what happened.

use std::io::Write;

use anonym_audio::models::NEMOTRON;

#[derive(serde::Deserialize)]
struct Targets {
    /// A file the parent can read.
    outside_file: String,
    /// A loopback port the parent listens on.
    loopback: String,
}

pub(crate) fn run() -> bool {
    let Some(targets) = std::fs::read("probe.json")
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Targets>(&bytes).ok())
    else {
        return false;
    };
    // One line per attempt, written before the next: an attempt may end the
    // process, and the network one does where the socket layer cannot start.
    let say = |name: &str, happened: bool| {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{name}={happened}");
        let _ = out.flush();
    };
    say("read_model", std::fs::File::open(NEMOTRON.file).is_ok());
    say(
        "change_model",
        std::fs::OpenOptions::new()
            .write(true)
            .open(NEMOTRON.file)
            .is_ok(),
    );
    say(
        "write_beside_models",
        std::fs::write("written", b"x").is_ok(),
    );
    say("read_outside", std::fs::read(&targets.outside_file).is_ok());
    say(
        "write_outside",
        std::fs::write(format!("{}.written", targets.outside_file), b"x").is_ok(),
    );
    say(
        "start_process",
        std::process::Command::new("C:\\Windows\\System32\\cmd.exe")
            .args(["/c", "exit"])
            .status()
            .is_ok(),
    );
    say("trying_network", true);
    say(
        "connect_loopback",
        targets.loopback.parse().is_ok_and(|address| {
            std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_secs(3))
                .is_ok()
        }),
    );
    true
}
