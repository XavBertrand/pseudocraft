#!/usr/bin/env python3
"""Generate deterministic, entirely fictional PDF/PNG pairs and scored truth."""
import argparse, io, json, random
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont, ImageFilter
import fitz
from fixture_pdf import write_pdf

p=argparse.ArgumentParser()
p.add_argument('out',type=Path)
p.add_argument('--fonts',type=Path,default=Path('/usr/share/fonts/truetype/dejavu'))
a=p.parse_args()
a.out.mkdir(parents=True,exist_ok=True)
W,H=1650,2200
rng=random.Random(31023)
def paper(): return Image.new('RGB',(W,H),'white')
def ink(im,x,y,s,size=41,strong=False):
    f=ImageFont.truetype(str(a.fonts/('DejaVuSans-Bold.ttf' if strong else 'DejaVuSans.ttf')),size)
    ImageDraw.Draw(im).text((x,y),s,font=f,fill=(25,25,25))
def save(k,im,lines,fields,order=(),cells=(),mixed=False):
    pdf_path=a.out/(k+'.pdf')
    write_pdf(pdf_path,im,lines[0] if mixed else None)
    with fitz.open(pdf_path) as pdf:
        im=Image.open(io.BytesIO(pdf[0].get_pixmap(dpi=200).tobytes('png')))
    im.save(a.out/(k+'.png'))
    (a.out/(k+'.json')).write_text(json.dumps(dict(lines=lines,fields=fields,order=order,cells=cells),ensure_ascii=False,indent=2),encoding='utf-8')
def parcel(i):
    names=['Éléonore Démo','Maël Témoignac','Océane Maquette','Étienne Échantillon','Zoé Fictivelle','Chloé Modélac']
    name=names[i%len(names)]
    fields=[name, f'{11+i} rue des Éprouvettes',f'{4+i:02d}/03/2026',f'TEST-Q0{i}5I']
    ls=['Dossier de démonstration',f'Personne : {fields[0]}',f'Adresse : {fields[1]}',f'Date : {fields[2]}',f'Référence : {fields[3]}',
        'Pièce jointe sans valeur juridique.', 'Ce document est entièrement fictif.', 'Veuillez vérifier les éléments ci-dessus.',
        'Révision pour la séance suivante.', 'Page de contrôle des données imprimées.',
        'La lecture doit préserver les accents.', 'Aucune information réelle ne figure ici.']
    return ls,fields
for i,k in enumerate(['clean','right90','upside180','left270','skew4','degraded']):
    ls,fs=parcel(i); im=paper()
    for j,s in enumerate(ls): ink(im,108,140+j*104,s,49 if j==0 else 41,j==0)
    if i in (1,2,3): im=im.transpose([None,Image.Transpose.ROTATE_270,Image.Transpose.ROTATE_180,Image.Transpose.ROTATE_90][i])
    if i==4: im=im.rotate(4,resample=Image.Resampling.BICUBIC,fillcolor='white')
    if i==5:
        im=im.resize((650,866)).resize((W,H),Image.Resampling.BILINEAR).filter(ImageFilter.GaussianBlur(2.2))
        o=ImageDraw.Draw(im)
        for _ in range(6500):
            x,y=rng.randrange(W),rng.randrange(H)
            o.point((x,y),fill=(160,160,160))
    save(k,im,ls,fs,[ls[0],ls[3],ls[-1]])
for style in ['ruled','unruled','merged']:
    im=paper(); d=ImageDraw.Draw(im)
    ls=['Registre de test des livraisons']; ink(im,96,112,ls[0],47,True)
    rows=[['Contact','Adresse','Dossier'],['Maël Témoignac','14 allée des Essais','TEST-0O51I'],['Zoé Fictivelle','39 rue des Éprouvettes','TEST-O051I'],['Éléonore Démo','26 quai des Contrôles','TEST-215S0'],['Chloé Modélac','35 rue du Banc','TEST-316I0']]
    fs=[]; cells=[]
    xs=[92,520,1085,1560]; y=330
    if style=='merged':
        ink(im,102,263,'Contacts de la région fictive',31,True); ls+=['Contacts de la région fictive']
        d.rectangle((92,248,1560,330),outline='black',width=3)
    for i,row in enumerate(rows):
        if style!='unruled':
            for j in range(3): d.rectangle((xs[j],y,xs[j+1],y+104),outline='black',width=3)
        for j,s in enumerate(row): ink(im,xs[j]+10,y+28,s,33,i==0)
        ls.extend(row)
        if i: fs.extend(row); cells.append(row)
        y+=104
    save(style,im,ls,fs,[r[0] for r in rows],cells)
for i,k in enumerate(['columns','en-columns']):
    im=paper(); title=['Bulletin interne de simulation','Fictional records exercise'][i]
    ink(im,90,116,title,49,True)
    columns=[['Alpha du registre','Camille Exemple','14 rue des Révisions','07/05/2026','Référence DÉMO-05','Fin de la partie Alpha'],
             ['Bêta du registre','Yann Modélac','53 avenue des Ébauches','19/10/2026','Référence DÉMO-08','Fin de la partie Bêta']] if not i else [
             ['Alpha ledger','Avery Example','27 Trial Avenue','03/20/2026','Reference TEST-01','End of the Alpha section'],
             ['Beta ledger','Robin Sample','45 Demo Street','06/13/2026','Reference TEST-02','End of the Beta section']]
    for col,ls in enumerate(columns):
        for j,s in enumerate(ls): ink(im,90+830*col,303+105*j,s,41,j==0)
    ls=[title]+sum(columns,[])
    save(k,im,ls,columns[0][1:5]+columns[1][1:5],columns[0]+columns[1])
im=paper()
ls,fs=parcel(4); ls[0]='Note native : contrôle général'
for j,s in enumerate(ls[1:]): ink(im,108,240+j*115,s)
save('mixed',im,ls,fs,[ls[0],ls[5],ls[-1]],mixed=True)
