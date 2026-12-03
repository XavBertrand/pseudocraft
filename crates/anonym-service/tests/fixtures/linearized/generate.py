"""Regenerate the two synthetic PDFs with pikepdf 10.18.3 / QPDF."""
from pathlib import Path

import pikepdf

HERE = Path(__file__).resolve().parent
for name, mode in (
    ("legal-stream.pdf", pikepdf.ObjectStreamMode.generate),
    ("legal-table.pdf", pikepdf.ObjectStreamMode.disable),
):
    with pikepdf.Pdf.open(HERE.parent / "legal.pdf") as pdf:
        pdf.save(HERE / name, linearize=True, deterministic_id=True,
                 compress_streams=True, object_stream_mode=mode)
