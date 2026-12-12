// Adapted from NVIDIA NeMo Anonymizer regex_detection.py at 9fbf71351c4a5b9c94334eb655e6c8f6f7579bc9.
// SPDX-FileCopyrightText: Copyright (c) 2026 NVIDIA CORPORATION & AFFILIATES.
// SPDX-License-Identifier: Apache-2.0
use pcre2::bytes::{Regex, RegexBuilder};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use unicode_normalization::UnicodeNormalization;

use crate::Result;

const LOCAL: &str = r"[\p{L}\p{N}.!#$%&'*+/=?^_`{|}~-]+$";
const BUILTINS: [(&str, &str, &str); 6] = [
    (
        "credit_debit_card",
        "credit-card-luhn",
        r"(?<![0-9])(?:[0-9]{13,19}|[0-9]{4}(?P<sep>[ -])[0-9]{4}(?P=sep)[0-9]{4}(?P=sep)[0-9]{1,7}|[0-9]{4}(?P<amex_sep>[ -])[0-9]{6}(?P=amex_sep)[0-9]{4,5})(?![0-9])",
    ),
    (
        "email",
        "email",
        r"(?<![\p{L}\p{N}.!#$%&'*+/=?^_`{|}~-])[\p{L}\p{N}!#$%&'*+/=?^_`{|}~-]+(?:\.[\p{L}\p{N}!#$%&'*+/=?^_`{|}~-]+)*@[\p{L}\p{N}](?:[\p{L}\p{N}\p{M}-]{0,61}[\p{L}\p{N}\p{M}])?(?:\.[\p{L}\p{N}](?:[\p{L}\p{N}\p{M}-]{0,61}[\p{L}\p{N}\p{M}])?)+(?![A-Za-z0-9_-])",
    ),
    (
        "ipv4",
        "ipv4",
        r"(?<![0-9.])(?:[0-9]{1,3}\.){3}[0-9]{1,3}(?![0-9]|\.[0-9])",
    ),
    (
        "ipv6",
        "ipv6",
        r"(?:(?<![\w:])|(?<=^:)|(?<=[^0-9A-Fa-f:]:))(?!:(?!:))(?!:::)(?:(?:[0-9A-Fa-f]{0,4}:){2,6}(?:[0-9]{1,3}\.){3}[0-9]{1,3}|(?:[0-9A-Fa-f]{0,4}:){2,7}[0-9A-Fa-f]{0,4})(?![\w:]|\.[0-9])",
    ),
    (
        "mac_address",
        "mac-address",
        r"(?<![0-9A-Fa-f])(?:[0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}(?![0-9A-Fa-f])|(?<![0-9A-Fa-f])(?:[0-9A-Fa-f]{4}\.){2}[0-9A-Fa-f]{4}(?![0-9A-Fa-f])",
    ),
    (
        "url",
        "url",
        r#"(?i)(?:(?<![A-Za-z0-9_+./:@-])|(?<=(?<![\w+./:@-])url:))(?:(?:http|https|ftp|ftps|sftp|ws|wss)://|www\.)[^\s<>"'`\\]+"#,
    ),
];

fn compile(pattern: &str) -> std::result::Result<Regex, pcre2::Error> {
    RegexBuilder::new().utf(true).ucp(true).build(pattern)
}

static REGEXES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    BUILTINS
        .iter()
        .map(|(_, _, pattern)| compile(pattern).expect("constant built-in regex"))
        .collect()
});
static LOCAL_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(LOCAL).expect("constant reverse-email token"));

fn validated(label: &str, value: &str) -> bool {
    match label {
        "credit_debit_card" => luhn(value),
        "email" => email(value),
        "ipv4" => value.parse::<Ipv4Addr>().is_ok(),
        "ipv6" => value.trim_matches(['[', ']']).parse::<Ipv6Addr>().is_ok(),
        "mac_address" => mac(value),
        "url" => url(value),
        _ => false,
    }
}

fn luhn(value: &str) -> bool {
    let digits: Vec<_> = value
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|d| d - b'0')
        .collect();
    if !(13..=19).contains(&digits.len()) || digits.iter().all(|d| *d == digits[0]) {
        return false;
    }
    let parity = digits.len() % 2;
    let sum: u32 = digits
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let v = u32::from(v);
            if i % 2 == parity && v >= 5 {
                v * 2 - 9
            } else if i % 2 == parity {
                v * 2
            } else {
                v
            }
        })
        .sum();
    sum.is_multiple_of(10)
}

fn domain_idna(domain: &str) -> Option<String> {
    let normalized = domain
        .nfc()
        .collect::<String>()
        .replace(['\u{3002}', '\u{ff0e}', '\u{ff61}'], ".");
    let absolute = normalized.ends_with('.');
    let base = normalized.strip_suffix('.').unwrap_or(&normalized);
    let mut labels = Vec::new();
    for label in base.split('.') {
        if label.is_empty() {
            return None;
        }
        let ascii = if label.is_ascii() {
            label.to_owned()
        } else {
            let mapped = stringprep::nameprep(label).ok()?;
            if mapped.is_ascii() {
                mapped.into_owned()
            } else {
                if mapped.starts_with("xn--") {
                    return None;
                }
                format!("xn--{}", idna::punycode::encode_str(&mapped)?)
            }
        };
        if ascii.is_empty() || ascii.len() > 63 {
            return None;
        }
        labels.push(ascii);
    }
    let mut result = labels.join(".");
    if absolute {
        result.push('.');
    }
    Some(result)
}

fn email(value: &str) -> bool {
    if value.chars().count() > 254 || value.matches('@').count() != 1 {
        return false;
    }
    let Some((local, domain)) = value.rsplit_once('@') else {
        return false;
    };
    if local.is_empty()
        || local.len() > 64
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
    {
        return false;
    }
    domain_idna(domain).is_some_and(|s| {
        s.len() <= 253
            && s.contains('.')
            && s.split('.')
                .all(|label| !label.is_empty() && !label.starts_with('-') && !label.ends_with('-'))
    })
}

fn mac(v: &str) -> bool {
    let valid = |sep, n, width| {
        let parts: Vec<_> = v.split(sep).collect();
        parts.len() == n
            && parts
                .iter()
                .all(|p| p.len() == width && p.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    valid(':', 6, 2) || valid('-', 6, 2) || valid('.', 3, 4)
}

fn url(v: &str) -> bool {
    let lower = v.to_lowercase();
    let (scheme, rest) = if lower.starts_with("www.") {
        ("https", v)
    } else {
        let Some((scheme, rest)) = v.split_once("://") else {
            return false;
        };
        (scheme, rest)
    };
    if !matches!(
        scheme.to_ascii_lowercase().as_str(),
        "http" | "https" | "ftp" | "ftps" | "sftp" | "ws" | "wss"
    ) {
        return false;
    }
    let netloc = rest.split(['/', '?', '#']).next().unwrap_or("");
    if netloc
        .chars()
        .filter(|c| !matches!(c, '@' | ':' | '#' | '?'))
        .collect::<String>()
        .nfkc()
        .any(|c| matches!(c, '/' | '?' | '#' | '@' | ':'))
    {
        return false;
    }
    let authority = netloc.rsplit_once('@').map_or(netloc, |(_, v)| v);
    let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
        let Some((host, after)) = inner.split_once(']') else {
            return false;
        };
        if !matches!(host.parse::<IpAddr>(), Ok(IpAddr::V6(_)))
            && !host
                .strip_prefix('v')
                .and_then(|v| v.split_once('.'))
                .is_some_and(|(version, tail)| {
                    !version.is_empty()
                        && version.bytes().all(|b| b.is_ascii_hexdigit())
                        && !tail.is_empty()
                })
        {
            return false;
        }
        let port = if after.is_empty() {
            ""
        } else if let Some(p) = after.strip_prefix(':') {
            p
        } else {
            return false;
        };
        (host, port)
    } else {
        if authority.contains(['[', ']']) {
            return false;
        }
        authority.split_once(':').unwrap_or((authority, ""))
    };
    if !port.is_empty()
        && (!port.bytes().all(|b| b.is_ascii_digit()) || !port.parse::<u16>().is_ok_and(|v| v > 0))
    {
        return false;
    }
    let Some(host) = domain_idna(&host.to_lowercase()) else {
        return false;
    };
    if host.parse::<IpAddr>().is_ok() {
        return true;
    }
    let dns = host.strip_suffix('.').unwrap_or(&host);
    let dotted_numeric = dns.split('.').collect::<Vec<_>>();
    if dns.contains(':')
        || dns.len() > 253
        || dns.bytes().all(|b| b.is_ascii_digit())
        || (dotted_numeric.len() == 4
            && dotted_numeric
                .iter()
                .all(|p| (1..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit())))
    {
        return false;
    }
    dotted_numeric.iter().all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && label.as_bytes()[0].is_ascii_alphanumeric()
            && label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

fn trim_url(value: &str) -> &str {
    const TRIMMABLE: &str = ".,;:!?>'\"。，、；：！？";
    let mut counts = BTreeMap::<char, usize>::new();
    for c in value.chars() {
        *counts.entry(c).or_default() += 1;
    }
    let mut end = value.len();
    while let Some(c) = value[..end].chars().next_back() {
        if !TRIMMABLE.contains(c) {
            let open = match c {
                ')' => '(',
                ']' => '[',
                '}' => '{',
                '）' => '（',
                '】' => '【',
                '》' => '《',
                '」' => '「',
                '』' => '『',
                _ => break,
            };
            if counts.get(&c) <= counts.get(&open) {
                break;
            }
            *counts.get_mut(&c).expect("closing delimiter counted") -= 1;
        }
        end -= c.len_utf8();
    }
    &value[..end]
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RuleSetting {
    pub enabled: bool,
    pub validate_matches_with_llm: bool,
    pub detect_additional_matches: bool,
}
impl Default for RuleSetting {
    fn default() -> Self {
        Self {
            enabled: true,
            validate_matches_with_llm: true,
            detect_additional_matches: true,
        }
    }
}

#[derive(Default)]
pub struct RegexResult {
    pub detection_results: Vec<Value>,
    pub validation_trace: Vec<Value>,
    pub constrained_labels: Vec<String>,
}

fn find_email(
    pattern: &Regex,
    text: &str,
    mut pos: usize,
    started: Instant,
    timeout: Duration,
) -> Result<Option<(usize, usize)>> {
    while let Some(delta) = text[pos..].find('@') {
        if started.elapsed() >= timeout {
            return Err("regex rule timed out".into());
        }
        let at = pos + delta;
        let local = LOCAL_RE.find_at(&text.as_bytes()[..at], pos)?;
        pos = at + 1;
        if let Some(prefix) = local
            && prefix.end() == at
            && let Some(candidate) = pattern.find_at(text.as_bytes(), prefix.start())?
            && candidate.start() == prefix.start()
            && candidate.start() <= at
            && at < candidate.end()
        {
            return Ok(Some((candidate.start(), candidate.end())));
        }
    }
    Ok(None)
}

/// Default built-ins of the pinned detector, including per-label admission-routing overrides.
pub fn detect(
    text: &str,
    source_text_ref: &Value,
    active: &[String],
    enabled: bool,
    overrides: &BTreeMap<String, RuleSetting>,
) -> Result<RegexResult> {
    let mut result = RegexResult::default();
    if !enabled {
        return Ok(result);
    }
    let labels: BTreeSet<_> = active.iter().map(|l| l.trim().to_lowercase()).collect();
    let mut unicode = BTreeMap::new();
    for (i, (byte, _)) in text.char_indices().enumerate() {
        unicode.insert(byte, i);
    }
    let len = unicode.len();
    unicode.insert(text.len(), len);
    let timeout = Duration::from_secs_f64(0.05_f64.max(len as f64 / 1_000_000.0));
    for ((label, validator, _), pattern) in BUILTINS.iter().zip(REGEXES.iter()) {
        if !labels.contains(*label) {
            continue;
        }
        let setting = overrides.get(*label).cloned().unwrap_or_default();
        if !setting.enabled {
            continue;
        }
        if !setting.detect_additional_matches {
            result.constrained_labels.push((*label).to_owned());
        }
        let slug = label.replace('_', "-");
        let rule_id = format!("nemo-anonymizer.{slug}.v1");
        let result_id = format!("regex:regex_builtin:{rule_id}");
        let mut observations = Vec::new();
        let mut pos = 0;
        let mut spent = Duration::ZERO;
        while pos <= text.len() {
            let started = Instant::now();
            let found = if *label == "email" {
                find_email(pattern, text, pos, started, timeout.saturating_sub(spent))?
            } else {
                pattern
                    .find_at(text.as_bytes(), pos)?
                    .map(|m| (m.start(), m.end()))
            };
            spent += started.elapsed();
            if spent >= timeout {
                return Err(format!("regex rule {rule_id} timed out").into());
            }
            let Some((start, raw_end)) = found else {
                break;
            };
            if start == raw_end {
                return Err("zero-width built-in regex match".into());
            }
            let raw = text
                .get(start..raw_end)
                .ok_or("invalid UTF-8 regex match")?;
            pos = if *label == "credit_debit_card" {
                start + 1
            } else {
                raw_end
            };
            let value = if *label == "url" { trim_url(raw) } else { raw };
            if value.is_empty() {
                continue;
            }
            let start_position = unicode[&start];
            let end_position = unicode[&(start + value.len())];
            let pass = validated(label, value);
            result.validation_trace.push(json!({
                "rule_id":rule_id,"validator_id":format!("nemo-anonymizer.{validator}.v1"),
                "label":label,"start":start_position,"end":end_position,"valid":pass,"reason":null,
            }));
            if !pass {
                continue;
            }
            if observations.len() == 10_000 {
                return Err(format!("regex rule {rule_id} exceeded the match cap").into());
            }
            let route = if setting.validate_matches_with_llm {
                "llm_validation"
            } else {
                "direct_acceptance"
            };
            observations.push(json!({
                "detection_result_id":result_id,"observation_id":format!("o{}",observations.len()+1),
                "source_text_ref":source_text_ref,"value":value,"label":label,
                "start_position":start_position,"end_position":end_position,"source_kind":"regex_builtin","source_instance":rule_id,
                "admission_route":route,"native_score":1.0,
            }));
        }
        if !observations.is_empty() {
            result.detection_results.push(json!({
                "detection_result_id":result_id,"source_kind":"regex_builtin","source_instance":rule_id,
                "source_view":{"source_text_ref":source_text_ref,"start_position":0,"end_position":len},
                "observations":observations,
            }));
        }
    }
    result.constrained_labels.sort();
    result.detection_results.sort_by(|l, r| {
        l["detection_result_id"]
            .as_str()
            .cmp(&r["detection_result_id"].as_str())
    });
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_regex_exact_geometry_and_direct_route() {
        let reference = json!({"record_id":"synth","field_id":"__nemo_anonymizer_text_input__"});
        let out = detect(
            "🧪 Écrire à zoé@example.test. URL:https://example.test/a(b)).",
            &reference,
            &["email".into(), "url".into()],
            true,
            &BTreeMap::from([(
                "email".into(),
                RuleSetting {
                    validate_matches_with_llm: false,
                    ..Default::default()
                },
            )]),
        )
        .unwrap();
        let email = &out.detection_results[0]["observations"][0];
        assert_eq!(email["value"], "zoé@example.test");
        assert_eq!(email["start_position"], 11);
        assert_eq!(email["admission_route"], "direct_acceptance");
        assert_eq!(
            out.detection_results[1]["observations"][0]["value"],
            "https://example.test/a(b)"
        );
    }
    #[test]
    fn validates_active_builtins_and_retains_counterexample() {
        let reference = json!({"record_id":"synth","field_id":"text"});
        let active = BUILTINS
            .iter()
            .map(|(l, _, _)| (*l).to_owned())
            .collect::<Vec<_>>();
        let out = detect(
            "IP 192.0.2.1 / 999.1.1.1 ; IPv6 2001:db8::1 ; DE:AD:BE:EF:00:01 ; 4111-1111-1111-1111",
            &reference,
            &active,
            true,
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(out.detection_results.len(), 4);
        assert!(
            out.validation_trace
                .iter()
                .any(|entry| entry["label"] == "ipv4" && entry["valid"] == false)
        );
        assert!(validated("url", "http://[2001:db8::1]:8080/"));
        assert!(!validated("url", "https://example.test:0"));
        assert!(validated("email", "zoé@exémple.test"));
        assert!(!validated("email", "zoé@-example.test"));
    }
}
