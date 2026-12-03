# M5B.4: tagged Skia text import (Google Docs)

The native PDF service admits a restricted profile for tagged, text-only exports:
bounded document and page structure, embedded CID TrueType with independently
checked Unicode mappings, positioned horizontal glyphs, opaque colors, scoped
rectangular clipping, simple table strokes and an optional white background.
It does not rely on the producer string or use the structure tree, bookmark
titles or arbitrary `ActualText` as text sources. The permitted U+200B
replacement may wrap one ordinary space; it adds no visible content.

The preflight verifies a one-to-one match between the decoded glyph placements
and PDFCraft's extracted glyphs. It rejects clipped or covered glyphs and
ambiguous placements. A wrapped cell retains its own text: real source spaces
are kept, physical line wraps do not split words or identifiers, and cells and
rows remain separated by tabs and newlines. The prior untagged profile retains
its original limits and layout. Scans, mixed image content, forms, and other
unqualified PDF structures are not enabled.

The committed tests build a synthetic tagged PDF from an existing repository
font fixture. Separately, a direct Google Docs export was checked locally:
all eight pages matched the independently decoded non-whitespace character
sequence, and all 146 populated cells matched the ordered table rows. The
supplied PDF and extracted text are not in the repository. This qualifies the
sample through the Rust import engine, not the Windows distribution.
