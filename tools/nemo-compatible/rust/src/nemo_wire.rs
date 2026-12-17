//! N1-compatible loopback transport and strict synthetic replay (no remote fallback).
use crate::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

pub const LLM_MODEL: &str = "pseudocraft-qwen-n1";
pub const MAX_OUTPUT: usize = 2048;
pub const CONTEXT: usize = 16384;
pub const RESERVE: usize = 32;
pub const TIMEOUT: Duration = Duration::from_secs(300);
pub const TEMPLATE_SHA256: &str =
    "4e9918361c284a93880606d182d64da6a9fe97cdc1f5c5a78c1c8840444246fc";
const MAX_WIRE_BYTES: u64 = 2_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Validation,
    Augmentation,
}

/// Prompt/sampling profile only; never changes the NeMo label or admission policy.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptProfile {
    #[default]
    Reference,
    QwenCompact,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RecordedCall {
    pub stage: Stage,
    pub wire_prompt_sha256: String,
    pub rendered_prompt_sha256: String,
    pub finish_reason: String,
    pub reply: String,
    pub parsed: Value,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Recipes {
    validation: String,
    augmentation: String,
}

impl Recipes {
    pub fn render_wire_prompt(&self, stage: Stage, uncooked_prompt: &str) -> String {
        match stage {
            Stage::Validation => uncooked_prompt.to_owned() + &self.validation,
            Stage::Augmentation => uncooked_prompt.to_owned() + &self.augmentation,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Completion {
    pub wire_prompt_sha256: String,
    pub rendered_prompt_sha256: String,
    pub finish_reason: String,
    pub prompt_tokens: Option<usize>,
    pub reply: String,
    pub usage: Option<Value>,
}

pub struct Replay<'a> {
    calls: &'a [RecordedCall],
    cursor: usize,
}

impl<'a> Replay<'a> {
    pub fn new(calls: &'a [RecordedCall]) -> Self {
        Self { calls, cursor: 0 }
    }

    pub fn complete(&mut self, stage: Stage, wire_prompt: &str) -> Result<Completion> {
        let wire_prompt_sha256 = digest(wire_prompt);
        let call = self
            .calls
            .get(self.cursor)
            .ok_or("replay attempted more calls than the reference")?;
        if stage != call.stage || wire_prompt_sha256 != call.wire_prompt_sha256 {
            return Err(format!("replay call {} does not match the recorded stage and exact prompt SHA-256 (actual {wire_prompt_sha256}, expected {})", self.cursor + 1, call.wire_prompt_sha256).into());
        }
        self.cursor += 1;
        Ok(Completion {
            wire_prompt_sha256,
            rendered_prompt_sha256: call.rendered_prompt_sha256.clone(),
            finish_reason: call.finish_reason.clone(),
            prompt_tokens: None,
            reply: call.reply.clone(),
            usage: None,
        })
    }

    pub fn finish(&self) -> Result<()> {
        if self.cursor != self.calls.len() {
            return Err("unconsumed reference responses".into());
        }
        Ok(())
    }
}

pub struct LocalQwen {
    address: SocketAddr,
}

impl LocalQwen {
    pub fn connect(port: u16) -> Result<Self> {
        let local = Self {
            address: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        };
        let props = local.call("GET", "/props", None)?;
        let params = &props["default_generation_settings"]["params"];
        if props["model_alias"] != LLM_MODEL
            || props["total_slots"] != 1
            || props["default_generation_settings"]["n_ctx"] != CONTEXT
            || params["seed"] != 42
            || params["top_k"] != 40
            || params["min_p"]
                .as_f64()
                .is_none_or(|v| (v - 0.05).abs() > 1e-8)
            || props["chat_template"].as_str().map(digest).as_deref() != Some(TEMPLATE_SHA256)
        {
            return Err(
                "local llama-server differs from the pinned N1 settings or template".into(),
            );
        }
        Ok(local)
    }

    pub fn complete(&self, wire_prompt: &str) -> Result<Completion> {
        let request = json!({
            "model": LLM_MODEL, "messages": [{"role":"user","content":[{"type":"text","text":wire_prompt}]}],
            "temperature": 0.3, "top_p": 0.95, "max_tokens": MAX_OUTPUT,
        });
        let template = self.call("POST", "/apply-template", Some(&request))?;
        let rendered = template["prompt"]
            .as_str()
            .ok_or("missing rendered Qwen prompt")?;
        let response = self.call(
            "POST",
            "/tokenize",
            Some(&json!({
                "content":rendered, "add_special":true, "parse_special":true,
            })),
        )?;
        let tokens = response["tokens"]
            .as_array()
            .ok_or("invalid Qwen tokenization")?
            .len();
        if tokens + MAX_OUTPUT + RESERVE > CONTEXT {
            return Err("Qwen request exceeds the N1 context budget (not silently split)".into());
        }
        let response = self.call("POST", "/v1/chat/completions", Some(&request))?;
        let choices = response["choices"]
            .as_array()
            .ok_or("missing Qwen choices")?;
        let [choice] = choices.as_slice() else {
            return Err("unexpected Qwen choice count".into());
        };
        let usage = response["usage"].clone();
        if usage["prompt_tokens"] != tokens {
            return Err("Qwen runtime prompt token count differs from applied template".into());
        }
        Ok(Completion {
            wire_prompt_sha256: digest(wire_prompt),
            rendered_prompt_sha256: digest(rendered),
            prompt_tokens: Some(tokens),
            finish_reason: choice["finish_reason"]
                .as_str()
                .ok_or("missing Qwen finish reason")?
                .to_owned(),
            reply: choice["message"]["content"]
                .as_str()
                .ok_or("missing Qwen response content")?
                .to_owned(),
            usage: Some(usage),
        })
    }

    fn call(&self, method: &str, path: &str, data: Option<&Value>) -> Result<Value> {
        let mut connection = TcpStream::connect_timeout(&self.address, TIMEOUT)?;
        connection.set_read_timeout(Some(TIMEOUT))?;
        connection.set_write_timeout(Some(TIMEOUT))?;
        let body = if let Some(value) = data {
            serde_json::to_vec(value)?
        } else {
            Vec::new()
        };
        if body.len() as u64 > MAX_WIRE_BYTES {
            return Err("local request too large".into());
        }
        let header = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.address,
            body.len()
        );
        connection.write_all(header.as_bytes())?;
        connection.write_all(&body)?;
        let mut raw = Vec::new();
        connection
            .take(MAX_WIRE_BYTES + 32_769)
            .read_to_end(&mut raw)?;
        let bytes = http_body(&raw)?;
        Ok(serde_json::from_slice(&bytes)?)
    }
}

const CRLF: &[u8] = b"\r\n";
fn find_bytes(input: &[u8], needle: &[u8]) -> Option<usize> {
    input.windows(needle.len()).position(|w| w == needle)
}

fn http_body(raw: &[u8]) -> Result<Vec<u8>> {
    let split = find_bytes(raw, b"\r\n\r\n")
        .filter(|p| *p <= 32768)
        .ok_or("invalid local response headers")?;
    let header = std::str::from_utf8(&raw[..split])?;
    let mut lines = header.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .ok_or("missing local HTTP status")?;
    if status != "200" {
        return Err(format!("local llama-server HTTP {status}").into());
    }
    let body = &raw[split + 4..];
    if body.len() as u64 > MAX_WIRE_BYTES {
        return Err("local response too large".into());
    }
    let mut lengths = Vec::new();
    let mut encodings = Vec::new();
    for line in lines {
        let (key, value) = line
            .split_once(':')
            .ok_or("invalid local response header")?;
        if key.eq_ignore_ascii_case("Content-Length") {
            lengths.push(value.trim().parse::<usize>()?);
        }
        if key.eq_ignore_ascii_case("Transfer-Encoding") {
            encodings.push(value.trim());
        }
        if key.eq_ignore_ascii_case("Content-Encoding")
            && !value.trim().eq_ignore_ascii_case("identity")
        {
            return Err("unexpected local response compression".into());
        }
    }
    match (lengths.as_slice(), encodings.as_slice()) {
        ([], []) => Ok(body.to_vec()),
        ([len], []) if *len == body.len() => Ok(body.to_vec()),
        ([], [enc]) if enc.eq_ignore_ascii_case("chunked") => dechunk(body),
        _ => Err("invalid or ambiguous local response framing".into()),
    }
}

fn dechunk(mut body: &[u8]) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    loop {
        let end = find_bytes(body, CRLF).ok_or("invalid local chunk header")?;
        let header = std::str::from_utf8(&body[..end])?
            .split(';')
            .next()
            .ok_or("missing local chunk length")?;
        let size = usize::from_str_radix(header, 16)?;
        body = &body[end + 2..];
        if size == 0 {
            return Ok(output);
        }
        if size > body.len().saturating_sub(2) || &body[size..size + 2] != CRLF {
            return Err("invalid local response chunk size".into());
        }
        output.extend_from_slice(&body[..size]);
        body = &body[size + 2..];
    }
}

pub fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_must_match_stage_prompt_and_call_count() {
        let entries = [RecordedCall {
            stage: Stage::Validation,
            wire_prompt_sha256: digest("exact"),
            rendered_prompt_sha256: digest("rendered"),
            finish_reason: "stop".into(),
            reply: "{}".into(),
            parsed: json!({}),
        }];
        let mut replay = Replay::new(&entries);
        assert!(replay.finish().is_err());
        assert!(replay.complete(Stage::Augmentation, "exact").is_err());
        assert!(replay.complete(Stage::Validation, "wrong").is_err());
        assert_eq!(
            replay.complete(Stage::Validation, "exact").unwrap().reply,
            "{}"
        );
        assert!(replay.complete(Stage::Validation, "exact").is_err());
        replay.finish().unwrap();
    }
    #[test]
    fn accepts_fixed_and_chunked_loopback_responses_but_never_redirects() {
        assert_eq!(
            http_body(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}").unwrap(),
            b"{}"
        );
        assert_eq!(http_body(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\n{\r\n1\r\n}\r\n0\r\n\r\n").unwrap(),b"{}");
        assert!(
            http_body(b"HTTP/1.1 302 Moved\r\nLocation: https://example.test/\r\n\r\n").is_err()
        );
        assert!(http_body(b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\n\r\n{}").is_err());
    }
}
