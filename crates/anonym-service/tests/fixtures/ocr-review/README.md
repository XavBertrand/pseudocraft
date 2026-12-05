# Synthetic OCR review fixtures

All contents are invented. The pages contain no customer records, real handwriting,
or copies of a signature. The black strokes on the signed fixture are drawn from
synthetic coordinates. The PDF metadata carries a conspicuous synthetic marker for
asserting that any rebuilt output does not copy source metadata.

| File | Scenario | What to verify |
| --- | --- | --- |
| `printed.pdf` | One printed scan; the visible text is all raster pixels | The original is shown alongside continuous, editable French text. Fix an invented name and verify the corrected spelling reaches entity review. |
| `signed.pdf` | Printed scan with a handwritten-looking mark and a mock signature | Compare with the source. Ambiguous regions must be resolved by human review; no signature image or original metadata should survive export. The test does not require automatic handwriting detection. |
| `multipage.pdf` | Three printed scans with distinct anchors | Keep corrections on navigation, preserve page order, and require a decision for every page before advancing. |
| `mixed.pdf` | Selectable native heading above a disjoint raster body | Preserve the text of both sources without duplicate lines; a native heading alone must not count as complete coverage. |
| `degraded.pdf` | Weak contrast, blur, streaks and a locally obscured raster | Do not assume complete extraction; compare against the original and transcribe or explicitly omit any unreadable part. |
| `rotated.pdf` | Pixels initially rotated 90° clockwise; no PDF page rotation flag | Verify orientation when the optional model is enabled, and manual correction in all cases. Displayed source overlays should follow the original coordinate frame. |

`manifest.json` records SHA-256, page order, the text programmed before rendering
and the mock handwritten regions. The printed reference is **not** a guarantee of
OCR recall, especially for the degraded document; the obscured content is provided
to testers only as ground truth. These fixtures qualify known shapes, not private
document accuracy.

To regenerate locally from the committed DejaVu Sans font, use Python 3.11+ with
`Pillow==13.0.0` (same dependency used by the research fixtures):

```sh
python3 crates/anonym-service/tests/fixtures/ocr-review/generate.py
python3 crates/anonym-service/tests/fixtures/ocr-review/generate.py --check
cargo test --locked -p anonym-service --features ocr-preview --test ocr_review_fixtures
```

The standard test verifies file digests, the native/raster distinctions and the
strict PDFCraft OCR admission path without any model or runtime download. To also
render all fixtures and recognize their visible lines with the pinned local models:

```sh
PSEUDOCRAFT_OCR_FIXTURE_MODELS=/path/to/ocr \
PSEUDOCRAFT_OCR_FIXTURE_RUNTIME=/path/to/libonnxruntime.so.1.24.3 \
cargo test --locked -p anonym-service --features ocr-preview --test ocr_review_fixtures -- --ignored
```

On Windows use the corresponding absolute local path to `onnxruntime.dll`. The
opt-in test uses the strict compatibility reader and is not the confined desktop
worker test, a DPAPI test, or a full UI-to-export qualification. Recheck those by
the applicable application and storage tests on Windows.
