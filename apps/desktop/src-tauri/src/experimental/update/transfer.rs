//! Bounded requests to the one origin of this build.
use super::Error;
use anonym_service::model_store;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

const REPOSITORY: &str = "XavBertrand/pseudocraft";
const REDIRECTS: u32 = 5;

#[cfg(feature = "update-trial")]
const TRIAL_ORIGIN: &str = env!("PSEUDOCRAFT_UPDATE_TRIAL_ORIGIN");
// A top-level constant, so that even `cargo check` refuses another origin.
#[cfg(feature = "update-trial")]
const _: () = assert!(
    is_loopback(TRIAL_ORIGIN),
    "the trial origin must be http://127.0.0.1:<port>"
);

/// Where releases are asked for. Outside tests, only [`Origin::built_in`]
/// makes one.
pub(super) struct Origin {
    api: String,
    download: String,
    https_only: bool,
}

impl Origin {
    #[cfg(not(feature = "update-trial"))]
    pub(super) fn built_in() -> Self {
        Self {
            api: "https://api.github.com".into(),
            download: "https://github.com".into(),
            https_only: true,
        }
    }

    /// The trial build, never published, asks a server on this machine.
    #[cfg(feature = "update-trial")]
    pub(super) fn built_in() -> Self {
        Self {
            api: TRIAL_ORIGIN.into(),
            download: TRIAL_ORIGIN.into(),
            https_only: false,
        }
    }

    #[cfg(test)]
    pub(super) fn test(base: &str, https_only: bool) -> Self {
        Self {
            api: base.into(),
            download: base.into(),
            https_only,
        }
    }

    #[cfg(test)]
    pub(super) fn https_only(&self) -> bool {
        self.https_only
    }

    pub(super) fn releases(&self) -> String {
        format!("{}/repos/{REPOSITORY}/releases?per_page=100", self.api)
    }

    /// Built here, never taken from a response.
    pub(super) fn asset(&self, version: impl std::fmt::Display, name: &str) -> String {
        format!(
            "{}/{REPOSITORY}/releases/download/v{version}/{name}",
            self.download
        )
    }

    fn open(&self, url: &str) -> Result<Box<dyn Read + Send + Sync>, Error> {
        // As the model installation, so that a network which lets the models
        // through lets a repair through. Plain HTTP is only a test or trial
        // server on this machine, which no proxy variable may divert.
        let agent = if self.https_only {
            model_store::agent_builder()
        } else {
            ureq::AgentBuilder::new()
        };
        let response = agent
            .https_only(self.https_only)
            .redirects(REDIRECTS)
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(30))
            .user_agent("PseudoCraft")
            .build()
            .get(url)
            .set("Accept-Encoding", "identity")
            .call()
            .map_err(|_| Error::Network)?;
        if response.status() != 200 {
            return Err(Error::Network);
        }
        Ok(response.into_reader())
    }

    /// A small document. Longer than `limit` is [`Error::Response`].
    pub(super) fn small(&self, url: &str, limit: usize) -> Result<Vec<u8>, Error> {
        let mut bytes = Vec::new();
        self.open(url)?
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Error::Network)?;
        if bytes.len() > limit {
            return Err(Error::Response);
        }
        Ok(bytes)
    }

    /// Writes exactly `size` bytes of digest `sha256`, or fails. The first
    /// excess byte stops the transfer.
    pub(super) fn large(
        &self,
        url: &str,
        size: u64,
        sha256: &str,
        target: &mut impl Write,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), Error> {
        let mut source = self.open(url)?;
        let mut digest = Sha256::new();
        let mut received = 0;
        let mut buffer = vec![0; 128 * 1024];
        progress(0, size);
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            let read = source.read(&mut buffer).map_err(|_| Error::Network)?;
            if read == 0 {
                break;
            }
            received += read as u64;
            if received > size {
                return Err(Error::Integrity);
            }
            target.write_all(&buffer[..read])?;
            digest.update(&buffer[..read]);
            progress(received, size);
        }
        if received != size || format!("{:x}", digest.finalize()) != sha256 {
            return Err(Error::Integrity);
        }
        Ok(())
    }
}

/// `http://127.0.0.1:<port>` and nothing else.
#[cfg(any(test, feature = "update-trial"))]
pub(super) const fn is_loopback(origin: &str) -> bool {
    let origin = origin.as_bytes();
    let prefix = b"http://127.0.0.1:";
    if origin.len() <= prefix.len() || origin.len() > prefix.len() + 5 {
        return false;
    }
    let mut at = 0;
    let mut port: u32 = 0;
    while at < origin.len() {
        if at < prefix.len() {
            if origin[at] != prefix[at] {
                return false;
            }
        } else {
            if !origin[at].is_ascii_digit() || (at == prefix.len() && origin[at] == b'0') {
                return false;
            }
            port = port * 10 + (origin[at] - b'0') as u32;
        }
        at += 1;
    }
    port <= 65535
}
