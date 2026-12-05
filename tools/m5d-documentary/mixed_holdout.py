#!/usr/bin/env python3
"""Draw only synthetic PDF holdout pages independent of the PR17 generator."""
import io, json, sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont
out=Path(sys.argv[1]); out.mkdir(parents=True,exist_ok=True)
font=ImageFont.truetype('/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf',44)
text=['TEMOIN ALPHA','Nom : Louise Démo','Adresse : 15 rue Fictive','Date : 06/04/2026']
image=Image.new('L',(1400,1500),255)
pen=ImageDraw.Draw(image)
for i,s in enumerate(text): pen.text((100,135+i*180),s, fill=0,font=font)
j=io.BytesIO();image.save(j,format='JPEG',quality=95)
def stream(data,attrs=''):
    return f'<< /Length {len(data)} {attrs} >>\nstream\n'.encode()+data+b'\nendstream'
def pdf(variant):
    native=b'BT /F1 18 Tf 32 '+str(725 if variant!='overlap' else 490).encode()+b' Td (TEMOIN ALPHA) Tj ET\n'
    scan=b'q 504 0 0 540 0 0 cm /Scan Do Q\n'
    data=[
      b'<< /Type /Catalog /Pages 2 0 R >>',
      (b'<< /Type /Pages /Count 2 /Kids [3 0 R 7 0 R] >>' if variant=='across' else b'<< /Type /Pages /Count 1 /Kids [3 0 R] >>'),
      b'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 504 780] /Resources << /XObject << /Scan 4 0 R >> /Font << /F1 6 0 R >> >> /Contents 5 0 R >>',
      stream(j.getvalue(),'/Type /XObject /Subtype /Image /ColorSpace /DeviceGray /BitsPerComponent 8 /Width 1400 /Height 1500 /Filter /DCTDecode'),
      stream(scan+(native if variant!='across' else b'')),
      b'<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
    ]
    if variant=='across':
        data.extend([b'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 504 780] /Resources << /Font << /F1 6 0 R >> >> /Contents 8 0 R >>',stream(native)])
    result=bytearray(b'%PDF-1.4\n%\xe2\xe3\xcf\xd3\n'); offsets=[]
    for n,obj in enumerate(data,1):
        offsets.append(len(result));result+=f'{n} 0 obj\n'.encode()+obj+b'\nendobj\n'
    xref=len(result)
    result+=f'xref\n0 {len(data)+1}\n0000000000 65535 f \n'.encode()
    result+=b''.join(f'{o:010d} 00000 n \n'.encode() for o in offsets)
    result+=f'trailer\n<< /Size {len(data)+1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n'.encode()
    return result
for variant in ('disjoint','overlap','across'):
    (out/(variant+'.pdf')).write_bytes(pdf(variant))
    truth={'lines':['TEMOIN ALPHA']+text if variant!='across' else text,
           'fields':['Louise Démo','15 rue Fictive','06/04/2026'],
           'order':[],'cells':[]}
    if variant=='across':
        truth={'pages':[truth,{'lines':['TEMOIN ALPHA'],'fields':[],'order':[],'cells':[]}]}
    if variant=='disjoint':
        truth['repeatMarker']='TEMOIN ALPHA'
    (out/(variant+'.json')).write_text(json.dumps(truth,ensure_ascii=False),encoding='utf-8')

# Distinct column baselines (we do not assume aligned rows are automatically
# prose). Same generated content before/after; never use these to fit thresholds.
sys.path.insert(0,str(Path(__file__).resolve().parents[2]/'research'/'ocr-benchmark'))
from fixture_pdf import write_pdf
columns=Image.new('L',(1650,2200),255)
d=ImageDraw.Draw(columns)
left=['Cahier Alpha','Anaïs Démo','Contact Alpha','Référence A-045','Fin du cahier Alpha']
right=['Cahier Bêta','Maël Modélac','Contact Bêta','Référence B-041','Fin du cahier Bêta']
for i,t in enumerate(left): d.text((98,280+i*137),t,fill=0,font=font)
for i,t in enumerate(right): d.text((945,340+i*155),t,fill=0,font=font)
write_pdf(out/'asymmetric-columns.pdf',columns,None)
(out/'asymmetric-columns.json').write_text(json.dumps({
    'lines':left+right, 'fields':['Anaïs Démo','Maël Modélac','A-045','B-041'],
    'order':left+right, 'cells':[],
},ensure_ascii=False),encoding='utf-8')
