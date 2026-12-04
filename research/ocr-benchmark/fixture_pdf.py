"""Minimal PDF writer exclusively for the synthetic benchmark."""
import io

def write_pdf(path,im,caption):
    w,h=im.size
    dw,dh=w*72/200,h*72/200
    jpg=io.BytesIO(); im.convert('L').save(jpg,format='JPEG',quality=95)
    def stream(data, attrs=''):
        return f'<< /Length {len(data)} {attrs} >>\nstream\n'.encode()+data+b'\nendstream'
    paint=f'q {dw:.2f} 0 0 {dh:.2f} 0 0 cm /Scan Do Q\n'.encode()
    if caption:
        paint+=b'BT /F1 18 Tf 37 '+f'{dh-45:.2f}'.encode()+b' Td ('+caption.encode('cp1252')+b') Tj ET\n'
    objs=[b'<< /Type /Catalog /Pages 2 0 R >>',
        b'<< /Type /Pages /Count 1 /Kids [3 0 R] >>',
        (f'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {dw:.2f} {dh:.2f}] /Resources << /XObject << /Scan 4 0 R >> '
         + ('/Font << /F1 6 0 R >> ' if caption else '')+'>> /Contents 5 0 R >>').encode(),
        stream(jpg.getvalue(),f'/Type /XObject /Subtype /Image /ColorSpace /DeviceGray /BitsPerComponent 8 /Width {w} /Height {h} /Filter /DCTDecode'),
        stream(paint)]
    if caption: objs.append(b'<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>')
    out=bytearray(b'%PDF-1.4\n%\xe2\xe3\xcf\xd3\n'); offs=[]
    for n,obj in enumerate(objs,1):
        offs.append(len(out)); out+=f'{n} 0 obj\n'.encode()+obj+b'\nendobj\n'
    start=len(out)
    out+=f'xref\n0 {len(objs)+1}\n0000000000 65535 f \n'.encode()
    out+=b''.join(f'{o:010d} 00000 n \n'.encode() for o in offs)
    out+=f'trailer\n<< /Size {len(objs)+1} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n'.encode()
    path.write_bytes(out)
