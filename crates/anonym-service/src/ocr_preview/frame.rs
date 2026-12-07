//! Strict validation of grayscale frames returned by the isolated renderer.
use super::*;
use std::io::Read;

#[derive(Debug, PartialEq, Eq)]
pub enum FrameError {
    Header,
    Budget,
    Payload,
}

#[derive(Clone)]
pub struct Frame {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

fn header<const N: usize>(input: &mut impl Read, expected: &[u8; N]) -> Result<(), FrameError> {
    let mut bytes = [0; N];
    input
        .read_exact(&mut bytes)
        .map_err(|_| FrameError::Header)?;
    (bytes == *expected).then_some(()).ok_or(FrameError::Header)
}

fn dimension(input: &mut impl Read, delimiter: u8) -> Result<u32, FrameError> {
    let (mut value, mut digits) = (0, 0);
    loop {
        let mut byte = [0];
        input
            .read_exact(&mut byte)
            .map_err(|_| FrameError::Header)?;
        if byte[0] == delimiter && digits != 0 {
            return Ok(value);
        }
        if !byte[0].is_ascii_digit() || (digits == 0 && byte[0] == b'0') {
            return Err(FrameError::Header);
        }
        digits += 1;
        if digits > 4 {
            return Err(FrameError::Budget);
        }
        value = value * 10 + u32::from(byte[0] - b'0');
    }
}

impl Frame {
    /// Accept only the producer's fixed P5 framing:
    /// `P5 LF unsigned SP unsigned LF 255 LF`, then exact pixels and EOF.
    /// Never parses a PDF or tolerates PNM comments, metadata or trailing frames.
    pub fn read(mut input: impl Read) -> Result<Self, FrameError> {
        header(&mut input, b"P5\n")?;
        let width = dimension(&mut input, b' ')?;
        let height = dimension(&mut input, b'\n')?;
        header(&mut input, b"255\n")?;
        let area = width.checked_mul(height).ok_or(FrameError::Budget)?;
        if width > MAX_RASTER_SIDE || height > MAX_RASTER_SIDE || area > MAX_RASTER_AREA {
            return Err(FrameError::Budget);
        }
        let mut pixels = vec![0; area as usize];
        input
            .read_exact(&mut pixels)
            .map_err(|_| FrameError::Payload)?;
        let mut trailing = [0];
        if input.read(&mut trailing).map_err(|_| FrameError::Payload)? != 0 {
            return Err(FrameError::Payload);
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    #[cfg(windows)]
    pub(super) fn write_png(&self, out: &mut Vec<u8>) -> Result<(), Error> {
        PngEncoder::new(out)
            .write_image(&self.pixels, self.width, self.height, ColorType::L8.into())
            .map_err(|_| Error::Render)
    }

    #[cfg(any(windows, test))]
    pub(super) fn crop(&self, region: RasterRegion) -> Option<Self> {
        if region.left >= region.right
            || region.top >= region.bottom
            || region.right > self.width
            || region.bottom > self.height
        {
            return None;
        }
        Some(Self {
            width: region.w(),
            height: region.h(),
            pixels: region.copy(&self.pixels, self.width, 1),
        })
    }

    #[cfg(any(windows, test))]
    pub(super) fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn dimensions(&self) -> [u32; 2] {
        [self.width, self.height]
    }

    #[cfg(any(test, feature = "pdf-compat-research"))]
    /// Count dark pixels in a finite normalized rectangle, stopping near
    /// immediately once the caller's threshold has been met. Invalid boxes
    /// are unknown, not blank. This is never proof a region holds text.
    pub fn dark_pixels(&self, [l, t, r, b]: [f32; 4], tone: u8, stop: usize) -> Option<usize> {
        if !(0. <= l && l < r && r <= 1. && 0. <= t && t < b && b <= 1.) || stop == 0 {
            return None;
        }
        let w = self.width as usize;
        let h = self.height as usize;
        let scale = |p, n| (f64::from(p) * n as f64).clamp(0.0, n as f64);
        let x0 = scale(l, w).floor() as usize;
        let x1 = scale(r, w).ceil() as usize;
        let y0 = scale(t, h).floor() as usize;
        let y1 = scale(b, h).ceil() as usize;
        let mut found = 0;
        for y in y0..y1 {
            for &v in &self.pixels[y * w + x0..y * w + x1] {
                if v < tone {
                    found += 1;
                    if found == stop {
                        return Some(found);
                    }
                }
            }
        }
        Some(found)
    }
}

/// The raster is unknown PDF content, without trusted native provenance.
/// Returned geometry uses the original (unrotated-for-OCR) worker frame,
/// not PDF points. No object here can certify extraction coverage.
pub struct ResultPage {
    pub orientation: Decision,
    pub structure: structure::PageStructure,
}

impl Reader {
    pub fn recognize_worker_frame(
        &mut self,
        frame: Frame,
        manual: Option<QuarterTurn>,
    ) -> Result<ResultPage, Error> {
        let (decision, lines) = self.recognize_worker_lines(frame, manual)?;
        let structure = structure::analyze_with_order_bounds(
            map_ocr_lines(lines, decision.applied, None).collect(),
            PageKind::Unknown,
        );
        Ok(ResultPage {
            orientation: decision,
            structure,
        })
    }

    pub(super) fn recognize_worker_lines(
        &mut self,
        frame: Frame,
        manual: Option<QuarterTurn>,
    ) -> Result<(Decision, Vec<Line>), Error> {
        let Frame {
            width,
            height,
            pixels,
        } = frame;
        let decision = manual.map(Decision::manual).unwrap_or_else(|| {
            self.orientation
                .as_mut()
                .and_then(|classifier| {
                    // LCNet consumes opaque RGB; temporary RGBA allocation is bounded
                    // by the already validated 6 MP frame and drops before recognition.
                    let rgba: Vec<u8> = pixels.iter().flat_map(|&p| [p, p, p, 255]).collect();
                    classifier.classify_rgba(&rgba, width, height).ok()
                })
                .unwrap_or_else(Decision::unavailable)
        });
        let (gray, w, h) = decision
            .applied
            .rotate_gray(pixels, width, height)
            .map_err(|_| Error::Render)?;
        Ok((decision, self.read(&gray, w, h)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targeted_crop_copies_only_its_validated_worker_pixels() {
        let frame = Frame::read(b"P5\n3 2\n255\nABCDEF".as_slice()).unwrap();
        let region = RasterRegion {
            left: 1,
            top: 0,
            right: 3,
            bottom: 2,
        };
        let cropped = frame.crop(region).unwrap();
        assert_eq!(cropped.dimensions(), [2, 2]);
        assert_eq!(cropped.pixels, b"BCEF");
        assert!(frame.crop(RasterRegion { right: 4, ..region }).is_none());
        assert!(frame.crop(RasterRegion { right: 1, ..region }).is_none());
    }

    #[test]
    fn canonical_frame_preserves_payload_whitespace() {
        let f = Frame::read(b"P5\n2 2\n255\n\x0a\x20\x00\xff".as_slice()).unwrap();
        assert_eq!(f.dimensions(), [2, 2]);
        assert_eq!(f.pixels, [10, 32, 0, 255]);
    }

    #[test]
    fn rejects_ambiguous_headers_and_out_of_budget_dimensions() {
        for invalid in [
            b"P5\r\n1 1\r\n255\r\nX".as_slice(),
            b"P5\n# comment\n1 1\n255\nX".as_slice(),
            b"P5\n01 1\n255\nX".as_slice(),
            b"P5\n0 1\n255\nX".as_slice(),
            b"P5\n1  1\n255\nX".as_slice(),
            b"P5\n1 1\n65535\nX".as_slice(),
        ] {
            assert!(matches!(Frame::read(invalid), Err(FrameError::Header)));
        }
        for oversized in [
            b"P5\n3001 1\n255\n".as_slice(),
            b"P5\n3000 2001\n255\n".as_slice(),
            b"P5\n99999999999999999 1\n255\n".as_slice(),
        ] {
            assert!(matches!(Frame::read(oversized), Err(FrameError::Budget)));
        }
    }

    #[test]
    fn rejects_truncated_payload_and_trailing_bytes_or_frames() {
        for invalid in [
            b"P5\n2 1\n255\nX".as_slice(),
            b"P5\n1 1\n255\nX\n".as_slice(),
            b"P5\n1 1\n255\nXP5\n1 1\n255\nX".as_slice(),
        ] {
            assert!(matches!(Frame::read(invalid), Err(FrameError::Payload)));
        }
    }
}
