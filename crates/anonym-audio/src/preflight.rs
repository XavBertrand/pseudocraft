//! Structural check of the container before anything is decoded.
//!
//! The type comes from the content. Every length a container declares is compared
//! with the bytes actually there: a cut file must never pass for a whole one.

use std::io::{BufReader, Read, Seek, SeekFrom};

use crate::Refusal;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Wav,
    Mp4,
    Mp3,
    /// Bare AAC frames, as some phone recorders write them.
    Adts,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Preflight {
    pub kind: Kind,
    /// Duration announced by the container, when it announces one.
    pub declared_seconds: Option<f64>,
}

/// Largest `moov` box read in memory. Three hours of AAC need a few mebibytes.
const MAX_MOOV: u64 = 64 << 20;
const MAX_TOP_LEVEL_ITEMS: usize = 10_000;

pub(crate) fn inspect<R: Read + Seek>(source: &mut R, length: u64) -> Result<Preflight, Refusal> {
    let mut head = [0u8; 64];
    let read = read_up_to(source, 0, &mut head)?;
    let head = &head[..read];
    if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WAVE") {
        return wav(source, length);
    }
    if head.get(4..8) == Some(b"ftyp") {
        return mp4(source, length);
    }
    if let Some(refusal) = recognised(head) {
        return Err(refusal);
    }
    if matches!(head, [0xff, second, ..] if second & 0xf6 == 0xf0) {
        return adts(source, length);
    }
    if head.starts_with(b"ID3") || head.len() >= 4 && Frame::parse(head).is_some() {
        return mp3(source, length);
    }
    Err(Refusal::NotARecording)
}

/// A recording of a kind which is not read, known by how it starts.
fn recognised(head: &[u8]) -> Option<Refusal> {
    // The first page of an Ogg stream names its codec right after its header.
    if head.starts_with(b"OggS") {
        return Some(match head.get(28..36) {
            Some(b"OpusHead") => Refusal::UnsupportedOpus,
            _ => Refusal::UnsupportedOgg,
        });
    }
    let starts: [(&[u8], Refusal); 7] = [
        (b"#!AMR", Refusal::UnsupportedAmr),
        (b"fLaC", Refusal::UnsupportedFlac),
        (&[0x1a, 0x45, 0xdf, 0xa3], Refusal::UnsupportedMatroska),
        (&[0x30, 0x26, 0xb2, 0x75], Refusal::UnsupportedWma),
        (b"FORM", Refusal::UnsupportedAiff),
        (b"caff", Refusal::UnsupportedCaf),
        (b"RF64", Refusal::UnsupportedFormat),
    ];
    starts
        .into_iter()
        .find(|(start, _)| head.starts_with(start))
        .map(|(_, refusal)| refusal)
}

fn io(_: std::io::Error) -> Refusal {
    Refusal::Unreadable
}

fn read_up_to<R: Read + Seek>(
    source: &mut R,
    offset: u64,
    buffer: &mut [u8],
) -> Result<usize, Refusal> {
    source.seek(SeekFrom::Start(offset)).map_err(io)?;
    let mut filled = 0;
    while filled < buffer.len() {
        match source.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(io(error)),
        }
    }
    Ok(filled)
}

fn le16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn be64(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

fn wav<R: Read + Seek>(source: &mut R, length: u64) -> Result<Preflight, Refusal> {
    let mut riff = [0u8; 8];
    read_up_to(source, 0, &mut riff)?;
    // A recorder writing a stream leaves 0 or all ones where sizes belong: the
    // length is unknown, which is not the same as a cut.
    if matches!(le32(&riff, 4), 0 | u32::MAX) {
        return Err(Refusal::UnsupportedFormat);
    }
    let end = u64::from(le32(&riff, 4)) + 8;
    if end > length {
        return Err(Refusal::Truncated);
    }
    let mut at = 12;
    let mut format: Option<(u32, u16)> = None; // byte rate, block alignment
    let mut data: Option<u64> = None;
    for _ in 0..MAX_TOP_LEVEL_ITEMS {
        if at + 8 > end {
            break;
        }
        let mut chunk = [0u8; 8];
        read_up_to(source, at, &mut chunk)?;
        let size = u64::from(le32(&chunk, 4));
        let unsized_data =
            &chunk[..4] == b"data" && (size == u64::from(u32::MAX) || size == 0 && at + 8 < end);
        if unsized_data {
            return Err(Refusal::UnsupportedFormat);
        }
        if at + 8 + size > end {
            return Err(Refusal::Truncated);
        }
        match &chunk[..4] {
            b"fmt " => {
                let mut fmt = [0u8; 40];
                let wanted = size.min(40) as usize;
                if wanted < 16 || read_up_to(source, at + 8, &mut fmt[..wanted])? < wanted {
                    return Err(Refusal::Damaged);
                }
                let mut tag = le16(&fmt, 0);
                if tag == 0xfffe && wanted >= 26 {
                    tag = le16(&fmt, 24);
                }
                // PCM, floating point, A-law, mu-law. ADPCM and GSM are not read.
                if !matches!(tag, 1 | 3 | 6 | 7) {
                    return Err(Refusal::UnsupportedWav);
                }
                let (channels, rate) = (le16(&fmt, 2), le32(&fmt, 4));
                let (byte_rate, align) = (le32(&fmt, 8), le16(&fmt, 12));
                let bits = le16(&fmt, 14);
                // Fields that contradict each other make the reader overflow.
                if !(1..=8).contains(&channels)
                    || !(1..=384_000).contains(&rate)
                    || !matches!(bits, 8 | 16 | 24 | 32 | 64)
                    || u32::from(align) != u32::from(channels) * u32::from(bits / 8)
                    || u64::from(byte_rate) != u64::from(rate) * u64::from(align)
                {
                    return Err(Refusal::Damaged);
                }
                format = Some((byte_rate, align));
            }
            b"data" if data.is_none() => data = Some(size),
            b"data" => return Err(Refusal::Damaged),
            _ => {}
        }
        at += 8 + size + (size & 1);
    }
    // Bytes after the declared end: a recorder that stopped before rewriting the
    // header leaves them, and they would be lost without a word.
    if end + (end & 1) < length {
        return Err(Refusal::Damaged);
    }
    let (Some((byte_rate, align)), Some(data)) = (format, data) else {
        return Err(Refusal::Damaged);
    };
    if data == 0 {
        return Err(Refusal::NoAudio);
    }
    if data % u64::from(align) != 0 {
        return Err(Refusal::Truncated);
    }
    Ok(Preflight {
        kind: Kind::Wav,
        declared_seconds: Some(data as f64 / f64::from(byte_rate)),
    })
}

struct Atom<'a> {
    kind: [u8; 4],
    body: &'a [u8],
}

/// Boxes held in `bytes`; a box that overruns its parent is damage.
fn atoms(mut bytes: &[u8]) -> Result<Vec<Atom<'_>>, Refusal> {
    let mut found = Vec::new();
    while bytes.len() >= 8 {
        let short = be32(bytes, 0).ok_or(Refusal::Damaged)?;
        let (header, size) = match short {
            0 => (8, bytes.len() as u64),
            1 => (16, be64(bytes, 8).ok_or(Refusal::Damaged)?),
            size => (8, u64::from(size)),
        };
        if size < header || size > bytes.len() as u64 || found.len() >= MAX_TOP_LEVEL_ITEMS {
            return Err(Refusal::Damaged);
        }
        found.push(Atom {
            kind: bytes[4..8].try_into().map_err(|_| Refusal::Damaged)?,
            body: &bytes[header as usize..size as usize],
        });
        bytes = &bytes[size as usize..];
    }
    Ok(found)
}

fn child<'a>(bytes: &'a [u8], kind: &[u8; 4]) -> Result<Option<&'a [u8]>, Refusal> {
    Ok(atoms(bytes)?
        .into_iter()
        .find(|atom| &atom.kind == kind)
        .map(|atom| atom.body))
}

fn mp4<R: Read + Seek>(source: &mut R, length: u64) -> Result<Preflight, Refusal> {
    let mut at = 0;
    let mut moov: Option<(u64, u64)> = None;
    let mut media = false;
    let mut items = 0;
    while at < length {
        items += 1;
        if items > MAX_TOP_LEVEL_ITEMS {
            return Err(Refusal::Damaged);
        }
        let mut head = [0u8; 16];
        let read = read_up_to(source, at, &mut head)?;
        if read < 8 {
            return Err(Refusal::Truncated);
        }
        let short = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        let (header, size) = match short {
            // "Up to the end of the file": a cut could not be seen.
            0 => return Err(Refusal::Truncated),
            1 if read == 16 => (16, be64(&head, 8).ok_or(Refusal::Damaged)?),
            1 => return Err(Refusal::Truncated),
            size => (8, u64::from(size)),
        };
        if size < header {
            return Err(Refusal::Damaged);
        }
        if size > length - at {
            return Err(Refusal::Truncated);
        }
        match &head[4..8] {
            b"moov" => moov = Some((at + header, size - header)),
            b"mdat" => media = true,
            // Fragmented files can be cut between two fragments without a trace.
            b"moof" => return Err(Refusal::UnsupportedFormat),
            b"pssh" => return Err(Refusal::Encrypted),
            _ => {}
        }
        at += size;
    }
    // Phone recorders write `moov` last: without it the recording was cut.
    let (Some((start, size)), true) = (moov, media) else {
        return Err(Refusal::Truncated);
    };
    if size > MAX_MOOV {
        return Err(Refusal::Damaged);
    }
    let mut bytes = vec![0; size as usize];
    if read_up_to(source, start, &mut bytes)? < bytes.len() {
        return Err(Refusal::Truncated);
    }
    let mut seconds = None;
    for atom in atoms(&bytes)? {
        match &atom.kind {
            b"mvex" => return Err(Refusal::UnsupportedFormat),
            b"pssh" => return Err(Refusal::Encrypted),
            b"trak" => {
                if let Some(duration) = track(atom.body)? {
                    seconds.get_or_insert(duration);
                }
            }
            _ => {}
        }
    }
    let Some(seconds) = seconds else {
        return Err(Refusal::NoAudio);
    };
    Ok(Preflight {
        kind: Kind::Mp4,
        declared_seconds: (seconds > 0.0).then_some(seconds),
    })
}

/// Duration of a sound track; `None` for a track that is neither sound nor image.
fn track(trak: &[u8]) -> Result<Option<f64>, Refusal> {
    let Some(mdia) = child(trak, b"mdia")? else {
        return Ok(None);
    };
    let handler = child(mdia, b"hdlr")?.and_then(|body| body.get(8..12));
    match handler {
        Some(b"vide") => return Err(Refusal::Video),
        Some(b"soun") => {}
        _ => return Ok(None),
    }
    let mdhd = child(mdia, b"mdhd")?.ok_or(Refusal::Damaged)?;
    let (timescale, duration) = if mdhd.first() == Some(&1) {
        (be32(mdhd, 20), be64(mdhd, 24))
    } else {
        (be32(mdhd, 12), be32(mdhd, 16).map(u64::from))
    };
    let (Some(timescale @ 1..), Some(duration)) = (timescale, duration) else {
        return Err(Refusal::Damaged);
    };
    let stsd = match child(mdia, b"minf")? {
        Some(minf) => match child(minf, b"stbl")? {
            Some(stbl) => child(stbl, b"stsd")?,
            None => None,
        },
        None => None,
    };
    let entry = stsd
        .and_then(|body| body.get(12..16))
        .ok_or(Refusal::Damaged)?;
    match entry {
        b"mp4a" => Ok(Some(duration as f64 / f64::from(timescale))),
        b"enca" | b"drms" => Err(Refusal::Encrypted),
        b"samr" | b"sawb" => Err(Refusal::UnsupportedAmr),
        b"Opus" => Err(Refusal::UnsupportedOpus),
        b"alac" => Err(Refusal::UnsupportedAlac),
        b"fLaC" => Err(Refusal::UnsupportedFlac),
        _ => Err(Refusal::UnsupportedFormat),
    }
}

/// ADTS has no container: the recording is its frames and nothing else, each one
/// stating its own length. No duration is announced, so a cut exactly between
/// two frames cannot be seen.
fn adts<R: Read + Seek>(source: &mut R, length: u64) -> Result<Preflight, Refusal> {
    const RATES: [u32; 13] = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
        8_000, 7_350,
    ];
    source.seek(SeekFrom::Start(0)).map_err(io)?;
    let mut reader = BufReader::with_capacity(64 << 10, source);
    let mut at = 0u64;
    let mut frames = 0u64;
    // Version and protection, profile and rate, channels: the same in every frame.
    let mut shape = None;
    let mut rate = 0;
    while at < length {
        let mut head = [0u8; 7];
        let read = peek(&mut reader, at, &mut head)?;
        // The reader would skip foreign bytes without a word.
        if head[0] != 0xff || read > 1 && head[1] & 0xf6 != 0xf0 {
            return Err(Refusal::Damaged);
        }
        if read < head.len() {
            return Err(Refusal::Truncated);
        }
        let header = if head[1] & 1 == 0 { 9 } else { 7 };
        let size = u64::from(head[3] & 3) << 11 | u64::from(head[4]) << 3 | u64::from(head[5] >> 5);
        if size <= header {
            return Err(Refusal::Damaged);
        }
        if size > length - at {
            return Err(Refusal::Truncated);
        }
        // The private bit carries nothing.
        let these = (head[1], head[2] & 0xfd, head[3] & 0xc0);
        if *shape.get_or_insert(these) != these {
            return Err(Refusal::Damaged);
        }
        rate = *RATES
            .get(usize::from(head[2] >> 2 & 15))
            .ok_or(Refusal::Damaged)?;
        let low_complexity = head[2] >> 6 == 1;
        let channels = (head[2] & 1) << 2 | head[3] >> 6;
        // One block of 1024 samples per frame, as the reader expects.
        if !low_complexity || !(1..=2).contains(&channels) || head[6] & 3 != 0 {
            return Err(Refusal::UnsupportedAac);
        }
        frames += 1;
        at += size;
    }
    if frames == 0 {
        return Err(Refusal::NoAudio);
    }
    Ok(Preflight {
        kind: Kind::Adts,
        declared_seconds: Some((frames * 1024) as f64 / f64::from(rate)),
    })
}

/// Header of one MPEG layer III frame.
#[derive(Clone, Copy)]
struct Frame {
    bytes: u64,
    samples: u32,
    rate: u32,
    mpeg1: bool,
    mono: bool,
}

impl Frame {
    fn parse(head: &[u8]) -> Option<Self> {
        let [first, second, third, fourth, ..] = *head else {
            return None;
        };
        if first != 0xff || second & 0xe0 != 0xe0 || (second >> 1) & 3 != 1 {
            return None;
        }
        let version = (second >> 3) & 3; // 0: 2.5, 2: 2, 3: 1
        let bitrate = usize::from(third >> 4);
        let rate = usize::from((third >> 2) & 3);
        if version == 1 || bitrate == 0 || bitrate == 15 || rate == 3 {
            return None;
        }
        let mpeg1 = version == 3;
        let kilobits: [u32; 15] = if mpeg1 {
            [
                0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
            ]
        } else {
            [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160]
        };
        let shift = match version {
            3 => 0,
            2 => 1,
            _ => 2,
        };
        let rate = [44_100, 48_000, 32_000][rate] >> shift;
        let samples = if mpeg1 { 1152 } else { 576 };
        let padding = u32::from((third >> 1) & 1);
        Some(Self {
            bytes: u64::from(samples / 8 * kilobits[bitrate] * 1000 / rate + padding),
            samples,
            rate,
            mpeg1,
            mono: fourth >> 6 == 3,
        })
    }
}

fn mp3<R: Read + Seek>(source: &mut R, length: u64) -> Result<Preflight, Refusal> {
    source.seek(SeekFrom::Start(0)).map_err(io)?;
    let mut reader = BufReader::with_capacity(64 << 10, source);
    let mut at = 0u64;
    // ID3v2 tags and zero padding before the first frame.
    loop {
        let mut head = [0u8; 10];
        let read = peek(&mut reader, at, &mut head)?;
        if read >= 3 && &head[..3] == b"ID3" {
            if read < 10 {
                return Err(Refusal::Truncated);
            }
            let size = head[6..10]
                .iter()
                .fold(0u64, |size, byte| size << 7 | u64::from(byte & 0x7f));
            let footer = if head[5] & 0x10 != 0 { 10 } else { 0 };
            at += 10 + size + footer;
            if at > length {
                return Err(Refusal::Truncated);
            }
        } else if read > 0 && head[0] == 0 && at < 1 << 20 {
            at += 1;
        } else {
            break;
        }
    }

    let mut frames = 0u64;
    let mut announced: Option<u64> = None;
    let mut rate = 0;
    let mut seconds = 0.0;
    while at < length {
        let mut head = [0u8; 4];
        let read = peek(&mut reader, at, &mut head)?;
        let Some(frame) = (read == 4).then(|| Frame::parse(&head)).flatten() else {
            trailer(&mut reader, at, length)?;
            break;
        };
        if frame.bytes > length - at {
            return Err(Refusal::Truncated);
        }
        if rate != 0 && frame.rate != rate {
            return Err(Refusal::Damaged);
        }
        rate = frame.rate;
        if frames == 0 && announced.is_none() {
            // The optional Xing/Info frame counts the frames that follow it.
            let side = match (frame.mpeg1, frame.mono) {
                (true, false) => 32,
                (true, true) | (false, false) => 17,
                (false, true) => 9,
            };
            let mut xing = [0u8; 12];
            if peek(&mut reader, at + 4 + side, &mut xing)? == 12
                && (&xing[..4] == b"Xing" || &xing[..4] == b"Info")
            {
                announced = Some(if xing[7] & 1 != 0 {
                    u64::from(be32(&xing, 8).unwrap_or(0))
                } else {
                    0
                });
                at += frame.bytes;
                continue;
            }
        }
        frames += 1;
        seconds += f64::from(frame.samples) / f64::from(frame.rate);
        at += frame.bytes;
    }
    if announced.is_some_and(|announced| frames < announced) {
        return Err(Refusal::Truncated);
    }
    if frames == 0 {
        return Err(Refusal::NoAudio);
    }
    Ok(Preflight {
        kind: Kind::Mp3,
        declared_seconds: Some(seconds),
    })
}

/// What may follow the last frame: a tag or zero padding. A partial frame is a
/// cut; anything else is damage.
fn trailer<R: Read + Seek>(reader: &mut BufReader<R>, at: u64, length: u64) -> Result<(), Refusal> {
    let remaining = length - at;
    let mut head = [0u8; 8];
    let read = peek(reader, at, &mut head)?;
    let head = &head[..read];
    if head.starts_with(b"TAG") && remaining == 128 || head.starts_with(b"APETAGEX") {
        return Ok(());
    }
    let header_cut = head.len() < 4 && head.first() == Some(&0xff);
    if header_cut || head.starts_with(b"TAG") && remaining < 128 {
        return Err(Refusal::Truncated);
    }
    let mut offset = at;
    let mut block = [0u8; 4096];
    while offset < length {
        let read = peek(reader, offset, &mut block)?;
        if read == 0 || block[..read].iter().any(|byte| *byte != 0) {
            return Err(Refusal::Damaged);
        }
        offset += read as u64;
    }
    Ok(())
}

/// Reads at an absolute offset, keeping the buffer when the target is close.
fn peek<R: Read + Seek>(
    reader: &mut BufReader<R>,
    offset: u64,
    buffer: &mut [u8],
) -> Result<usize, Refusal> {
    let position = reader.stream_position().map_err(io)?;
    reader
        .seek_relative(offset as i64 - position as i64)
        .map_err(io)?;
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(io(error)),
        }
    }
    Ok(filled)
}
