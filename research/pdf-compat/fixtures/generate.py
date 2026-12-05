#!/usr/bin/env python3
"""Build a tiny deterministic corpus of invented PDF compatibility fixtures."""
import argparse
import base64
from io import BytesIO
import json
from pathlib import Path
import struct
import zlib

from PIL import Image, ImageDraw, ImageFont
from pypdf import PdfReader, PdfWriter

HEADER=b'%PDF-1.7\n%\xe2\xe3\xcf\xd3\n'
PASSWORD='synthetic-key'
FONTS=Path('/usr/share/fonts/truetype/dejavu')

def quoted(text):
    return b'('+text.encode('cp1252').replace(b'\\',b'\\\\').replace(b'(',b'\\(').replace(b')',b'\\)')+b')'

def stream(data, attrs=b''):
    return b'<< /Length '+str(len(data)).encode()+b' '+attrs+b' >>\nstream\n'+data+b'\nendstream'

def text(s,x=72,y=690,n=18):
    return f'BT /F1 {n} Tf {x} {y} Td '.encode()+quoted(s)+b' Tj ET\n'

def resources(image=False):
    return (b'/Resources << /Font << /F1 3 0 R >>'
            +(b' /XObject << /Im0 6 0 R >>' if image else b'')+b' >>')

def objects(contents, *, image=None, catalog=b'', annots=b''):
    basic={
        1:b'<< /Type /Catalog /Pages 2 0 R '+catalog+b' >>',
        2:b'<< /Type /Pages /Count 1 /Kids [4 0 R] >>',
        3:b'<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        4:b'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] '+resources(image is not None)
          +b' /Contents 5 0 R '+annots+b' >>',
        5:contents,
    }
    if image is not None:
        basic[6]=image
    return basic

def at(obj_id, body):
    return f'{obj_id} 0 obj\n'.encode()+body+b'\nendobj\n'

def direct(objs):
    file=bytearray(HEADER)
    offs={}
    for i, body in sorted(objs.items()):
        offs[i]=len(file); file+=at(i,body)
    return file,offs

def classic(objs):
    file,offs=direct(objs)
    ptr=len(file); size=max(objs)+1
    file+=f'xref\n0 {size}\n'.encode()+b'0000000000 65535 f \n'
    for i in range(1,size):
        file+=(f'{offs[i]:010d} 00000 n \n'.encode() if i in offs else b'0000000000 00000 f \n')
    file+=f'trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{ptr}\n%%EOF\n'.encode()
    return bytes(file),ptr

def xref_stream(objs, packed=()):
    compressed={}
    objs=dict(objs)
    if packed:
        stream_id=max(objs)+1
        payload=b''; table=b''
        for index,i in enumerate(packed):
            compressed[i]=(stream_id,index)
            table+=f'{i} {len(payload)} '.encode()
            payload+=objs.pop(i)+b'\n'
        objs[stream_id]=stream(zlib.compress(table+payload),f'/Type /ObjStm /N {len(packed)} /First {len(table)} /Filter /FlateDecode'.encode())
    file,offs=direct(objs)
    xref_id=max(objs)+1; size=xref_id+1; offs[xref_id]=len(file)
    entries=[]
    for i in range(size):
        if i in compressed: entries.append(struct.pack('>BIH',2,*compressed[i]))
        elif i in offs: entries.append(struct.pack('>BIH',1,offs[i],0))
        else: entries.append(struct.pack('>BIH',0,0,(65535 if i==0 else 0)))
    attrs=f'/Type /XRef /Size {size} /W [1 4 2] /Root 1 0 R /Filter /FlateDecode'.encode()
    file+=at(xref_id,stream(zlib.compress(b''.join(entries)),attrs))
    file+=f'startxref\n{offs[xref_id]}\n%%EOF\n'.encode()
    return bytes(file)

def incremental(before,after):
    file, old_xref = classic(objects(stream(text(before))))
    changed_obj=at(5,stream(text(after)))
    ptr=len(file)+len(changed_obj)
    update=f'xref\n5 1\n{len(file):010d} 00000 n \ntrailer\n<< /Size 6 /Root 1 0 R /Prev {old_xref} >>\nstartxref\n{ptr}\n%%EOF\n'.encode()
    return file+changed_obj+update

def rl(data):
    return b''.join(bytes([len(data[i:i+128])-1])+data[i:i+128] for i in range(0,len(data),128))+b'\x80'

def lzw_literals(data):
    # Small literal-only valid LZW stream; resets before the first width change.
    codes=[]
    for i in range(0,len(data),240):
        codes.extend([256,*data[i:i+240]])
    bits=''.join(f'{c:09b}' for c in [*codes,257])
    bits += '0'*((-len(bits))%8)
    return bytes(int(bits[i:i+8],2) for i in range(0,len(bits),8))

def image_stream(kind,badge,fonts):
    image=Image.new('L',(800,220),255)
    d=ImageDraw.Draw(image)
    d.text((25,60),badge,font=ImageFont.truetype(str(fonts/'DejaVuSans-Bold.ttf'),36),fill=0)
    d.rectangle((15,18,780,200),outline=30,width=4)
    buf=BytesIO(); more=b''
    if kind=='DCTDecode':
        image.save(buf,format='JPEG',quality=92); data=buf.getvalue(); bits=8
    elif kind=='JPXDecode':
        image.save(buf,format='JPEG2000',irreversible=False); data=buf.getvalue(); bits=8
    elif kind=='CCITTFaxDecode':
        image.convert('1').save(buf,format='TIFF',compression='group4')
        with Image.open(buf) as tif:
            offsets,counts=tif.tag_v2[273],tif.tag_v2[279]
            assert len(offsets)==len(counts)==1
            data=buf.getvalue()[offsets[0]:offsets[0]+counts[0]]
        bits=1
        more=b' /DecodeParms << /K -1 /Columns 800 /Rows 220 /BlackIs1 true >>'
    else:
        raise ValueError(kind)
    attrs=(f'/Type /XObject /Subtype /Image /Width 800 /Height 220 /ColorSpace /DeviceGray '
           f'/BitsPerComponent {bits} /Filter /{kind}').encode()+more
    return stream(data,attrs)

def form(label,visible,actual):
    cat=b'/AcroForm << /Fields [7 0 R] /DA (/F1 18 Tf 0 g) /DR << /Font << /F1 3 0 R >> >> >>'
    pdf=objects(stream(text(label)),catalog=cat,annots=b'/Annots [7 0 R]')
    pdf[7]=(b'<< /Type /Annot /Subtype /Widget /FT /Tx /T (Fixture) /V '+quoted(actual)
            +b' /P 4 0 R /Rect [72 590 540 630] /F 4 /AP << /N 8 0 R >> >>')
    pdf[8]=stream(text(visible,3,14),b'/Type /XObject /Subtype /Form /BBox [0 0 468 40] '+resources())
    return classic(pdf)[0]

def encrypted(plain):
    reader=PdfReader(BytesIO(plain)); out=BytesIO()
    writer=PdfWriter()
    writer.append_pages_from_reader(reader)
    # RC4-128 is intentionally a legacy compatibility fixture, not recommended cryptography.
    writer.encrypt(PASSWORD,owner_password='synthetic-owner-key',algorithm='RC4-128')
    writer.write(out)
    return out.getvalue()

def multipage(n):
    pdf=objects(stream(b''))
    children=[]
    for i in range(n):
        page,content=4+2*i,5+2*i
        children.append(f'{page} 0 R')
        pdf[page]=(f'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {content} 0 R '.encode()
                   +resources()+b' >>')
        pdf[content]=stream(text(f'SYNTH-BUDGET-{i+1:02d}'))
    pdf[2]=f"<< /Type /Pages /Count {n} /Kids [{' '.join(children)}] >>".encode()
    return classic(pdf)[0]

def generate(dest,fonts):
    dest.mkdir(parents=True,exist_ok=True)
    manifest={}
    def write(key,data,native=None,**meta):
        file=key+'.pdf'
        (dest/file).write_bytes(data)
        manifest[key]={'file':file,'expected_page_count':1,'native_tokens':([native] if native else []),**meta}
    def simple(key,marker,**meta):
        write(key,classic(objects(stream(text(marker))))[0],marker,**meta)
    simple('plain','SYNTH-PLAIN-ÉCHANTILLON',kind='native')
    one='SYNTH-RECOVERABLE-XREF'
    good,ptr=classic(objects(stream(text(one))))
    bad=good.replace(f'startxref\n{ptr}\n'.encode(),b'startxref\n9\n')
    assert bad!=good
    write('startxref-wrong',bad,one,kind='repairable')
    marker='SYNTH-XREF-STREAM'
    write('xref-stream',xref_stream(objects(stream(text(marker)))),marker,kind='native')
    marker='SYNTH-OBJ-STREAM'
    write('object-stream',xref_stream(objects(stream(text(marker))),packed=(1,2,3,4)),marker,kind='native')
    before,after='SYNTH-SUPERSEDED','SYNTH-INCREMENTAL-LATEST'
    write('incremental',incremental(before,after),after,forbidden_tokens=[before],kind='native')
    filters=[
        ('flate',zlib.compress,b'/Filter /FlateDecode'),
        ('ascii85-flate',lambda s:base64.a85encode(zlib.compress(s))+b'~>',b'/Filter [/ASCII85Decode /FlateDecode]'),
        ('asciihex',lambda s:s.hex().encode()+b'>',b'/Filter /ASCIIHexDecode'),
        ('runlength',rl,b'/Filter /RunLengthDecode'),
        ('lzw',lzw_literals,b'/Filter /LZWDecode'),
    ]
    for key,encode,attrs in filters:
        marker=f'SYNTH-FILTER-{key.upper()}'
        write(key,classic(objects(stream(encode(text(marker)),attrs)))[0],marker,kind='native')
    for key,codec in [('jpeg','DCTDecode'),('jpx','JPXDecode'),('ccitt','CCITTFaxDecode')]:
        badge=f'SYNTH-SCAN-{key.upper()}'
        native=f'SYNTH-MIXED-{key.upper()}'
        contents=stream(text(native)+b'q 468 0 0 129 72 430 cm /Im0 Do Q\n')
        write(key,classic(objects(contents,image=image_stream(codec,badge,fonts)))[0],native,
              scan_tokens=[badge],image_filter=codec,kind='mixed',image_rect_pdf=[72,430,540,559])
    marker='SYNTH-ACROFORM-LABEL'; field='SYNTH-FORM-VALUE'
    write('acroform',form(marker,field,field),marker,kind='form',
          form_values=[field],appearance_tokens=[field])
    stale='SYNTH-STALE-LOOK'
    write('acroform-stale',form(marker,stale,field),marker,kind='form-conflict',
          form_values=[field],appearance_tokens=[stale])
    marker='SYNTH-LOCKED-PAYLOAD'
    write('password-rc4',encrypted(classic(objects(stream(text(marker))))[0]),marker,kind='password',
          fixture_password=PASSWORD)
    marker='SYNTH-INERT-ACTIONS'
    cat=b'/OpenAction << /S /JavaScript /JS (void 0) >>'
    pdf=objects(stream(text(marker)),catalog=cat,annots=b'/Annots [7 0 R]')
    pdf[7]=b'<< /Type /Annot /Subtype /Link /Rect [72 665 294 710] /Border [0 0 0] /A << /S /URI /URI (https://example.invalid/synthetic-never-fetch) >> >>'
    write('inert-actions',classic(pdf)[0],marker,kind='active',expected_action_objects=['JavaScript','URI'])
    write('page-budget',multipage(32),kind='budget',expected_page_count=32,probe_page_limit=8,
          native_tokens=['SYNTH-BUDGET-01','SYNTH-BUDGET-32'])
    write('unrecoverable',b'%PDF-1.7\n1 0 obj\n<< /Type /Catalog\n',kind='unrecoverable',expected_page_count=None)
    (dest/'manifest.json').write_text(json.dumps({'fixtures':manifest},ensure_ascii=False,indent=2)+'\n',encoding='utf-8')

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('destination',type=Path)
    p.add_argument('--fonts',type=Path,default=FONTS)
    args=p.parse_args()
    generate(args.destination,args.fonts)
