#!/usr/bin/env python3
"""Public in-memory Linux native smoke; outputs assertions/aggregates only."""
import argparse
import json
from pathlib import Path
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--worker', required=True, type=Path)
parser.add_argument('--library', required=True, type=Path)
args = parser.parse_args()
def stream(data, attrs=b''):
    return b'<< /Length %d ' % len(data) + attrs + b' >>\nstream\n' + data + b'\nendstream'
def fixture(content, *, rotate=0, crop=b'', extra=()):
    page = (b'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 500] ' + crop
          + f' /Rotate {rotate} /Resources '.encode()
          + b'<< /Font << /F1 4 0 R >> /ExtGState << /G0 6 0 R >> /XObject << /Im 7 0 R /Fm 8 0 R >> >> /Contents 5 0 R >>')
    objs = [
        b'<< /Type /Catalog /Pages 2 0 R >>',
        b'<< /Type /Pages /Count 1 /Kids [3 0 R] >>',
        page,
        b'<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        stream(content),
        b'<< /Type /ExtGState /ca 0 /CA 0 >>',
        stream(bytes([0]), b'/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray'),
        stream(b'0 0 20 20 re f', b'/Type /XObject /Subtype /Form /BBox [0 0 20 20] /Resources << >> '),
        *extra,
    ]
    data = b'%PDF-1.4\n%\xc2\xb5\xc2\xb5\n'
    offsets = []
    for i, obj in enumerate(objs, 1):
        offsets.append(len(data))
        data += f'{i} 0 obj\n'.encode() + obj + b'\nendobj\n'
    xref = len(data)
    data += f'xref\n0 {len(objs) + 1}\n0000000000 65535 f \n'.encode()
    data += b''.join(f'{o:010d} 00000 n \n'.encode() for o in offsets)
    return data + f'trailer\n<< /Size {len(objs) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n'.encode()

def t(word, x=20, y=450, mode=0):
    return f'BT /F1 14 Tf {mode} Tr 1 0 0 1 {x} {y} Tm ({word}) Tj ET\n'.encode()

def run(data):
    result = subprocess.run([args.worker.resolve(strict=True),
                             '--library', args.library.resolve(strict=True), 'native', '0'],
                            input=data, capture_output=True, timeout=15)
    assert result.returncode == 0, (result.returncode, result.stderr)
    assert not result.stderr
    return json.loads(result.stdout)

def texts(v):
    assert v['coverage'] == 'unverified'
    assert all(l['visibility'] == 'candidate' for l in v['lines'])
    return [l['text'] for l in v['lines']]

base_visible = t(r'P\351lagie \"a\" \\ test')
v = run(fixture(base_visible))
assert texts(v) == ['Pélagie "a" \\ test'], v
v = run(fixture(t('Visible') + t('Invisible', y=400, mode=3) + b'q /G0 gs\n' + t('Alpha', y=350) + b'Q\n'))
assert texts(v) == ['Visible'] and v['skipped']['invisible'] == 14, v
v = run(fixture(t('Visible') + b'q 200 300 20 20 re W n\n' + t('Clipped', y=350) + b'Q\n' + t('Overpainted', y=250) + b'1 g 0 200 200 100 re f\n'))
assert texts(v) == ['Visible'] and v['skipped']['uncertain'] >= 18, v
v = run(fixture(t('Visible') + t('Cropped', y=50), crop=b'/CropBox [10 100 250 490]'))
assert texts(v) == ['Visible'] and v['skipped']['uncertain'] >= 7, v
for angle in (0, 90, 180, 270):
    v = run(fixture(t('Visible'), rotate=angle))
    assert texts(v) == ['Visible'], v
    x0,y0,x1,y1 = v['lines'][0]['bounds']
    if angle in (0,180):
        assert (v['width_pt'],v['height_pt']) == (300,500) and x1-x0 > y1-y0
    else:
        assert (v['width_pt'],v['height_pt']) == (500,300) and y1-y0 > x1-x0
v = run(fixture(t('Visible') + b'q 30 0 0 40 80 300 cm /Im Do Q\n'))
assert texts(v) == ['Visible'] and len(v['image_bounds']) == 1 and not v['object_inventory_incomplete'], v
v = run(fixture(t('Visible') + b'q 1 0 0 1 80 300 cm /Fm Do Q\n'))
assert texts(v) == ['Visible'] and v['image_bounds'] == [] and v['object_inventory_incomplete'], v
print('native PDFium: 9 synthetic configurations; accents/escaping; hidden alpha/invisible mode; clipping/crop/overlay; rotations; image/form inventory passed')
