from PIL import Image, ImageDraw, ImageFont
F='/home/user/haikuos/fonts/'
S=2
def f(n,sz): return ImageFont.truetype(F+n,sz*S)
ser=lambda s:f('SourceSerif4/SourceSerif4-Regular.ttf',s)
sans=lambda s:f('AtkinsonHyperlegible/AtkinsonHyperlegible-Regular.ttf',s)
INK=(16,33,57);PAPER=(255,253,248);SEAL=(222,123,99);MUTE=(110,120,135);LINE=(224,218,206)
W,H=360,780
def grad(im,a,b):
    d=ImageDraw.Draw(im)
    for y in range(H*S):
        t=y/(H*S);d.line([(0,y),(W*S,y)],fill=tuple(int(a[i]+(b[i]-a[i])*t) for i in range(3)))
def sc(x):return int(x*S)
def rr(d,box,r,fill,outline=None):
    d.rounded_rectangle([sc(v) for v in box],sc(r),fill=fill,outline=outline,width=S)
def txt(d,xy,s,font,fill=INK,anchor='la'):d.text((sc(xy[0]),sc(xy[1])),s,font=font,fill=fill,anchor=anchor)
def status(d):
    txt(d,(20,12),'16:25',sans(13));txt(d,(W-20,12),'82%',sans(12),MUTE,'ra');[d.rectangle([sc(W-70+i*5),sc(24-i*2.5),sc(W-67+i*5),sc(24)],fill=MUTE) for i in range(4)]
def icon(d,k,x,y):
    if k=='s':
        d.ellipse([sc(x-7),sc(y-8),sc(x+5),sc(y+4)],outline=INK,width=S*2);d.line([sc(x+3),sc(y+3),sc(x+9),sc(y+9)],fill=INK,width=S*2)
    if k=='m':
        for o in(-6,0,6): d.line([sc(x-9),sc(y+o),sc(x+9),sc(y+o)],fill=INK,width=S*2)
    if k=='u':
        d.arc([sc(x-9),sc(y-8),sc(x+9),sc(y+8)],200,520,fill=INK,width=S*2);d.polygon([(sc(x-12),sc(y-4)),(sc(x-3),sc(y-6)),(sc(x-8),sc(y+3))],fill=INK)
def seal(d,cx,cy,r=30,attn=False):
    # alone, sigillo d'inchiostro con segno
    for k in range(6,0,-1):
        c=(255,253,248);d.ellipse([sc(cx-r-k*2),sc(cy-r-k*2),sc(cx+r+k*2),sc(cy+r+k*2)],outline=(238,232,220),width=1)
    d.ellipse([sc(cx-r),sc(cy-r),sc(cx+r),sc(cy+r)],fill=INK)
    d.ellipse([sc(cx-r+6),sc(cy-r+6),sc(cx+r-6),sc(cy+r-6)],outline=(247,239,231),width=S)
    txt(d,(cx,cy),'H',ser(24),(247,239,231),'mm')
    if attn: d.ellipse([sc(cx+r-12),sc(cy-r-2),sc(cx+r+4),sc(cy-r+14)],fill=SEAL)
def horizon(d,y,tabs):
    rr(d,(0,y,W,H),0,PAPER);d.line([0,sc(y),sc(W),sc(y)],fill=LINE,width=S)
# A inizio
A=Image.new('RGB',(W*S,H*S));grad(A,(191,221,238),(238,242,234));d=ImageDraw.Draw(A);status(d)
txt(d,(24,70),'Martedì',ser(40));txt(d,(24,118),'1 dicembre',ser(26),MUTE)
rr(d,(20,190,W-20,300),6,PAPER);txt(d,(36,204),'Oggi',sans(13),MUTE);txt(d,(36,226),'Nessun evento',ser(20));txt(d,(36,258),'12° sereno · sera alle 17:12',sans(13),MUTE)
rr(d,(20,314,(W-20)//2+6,420),6,PAPER);txt(d,(36,328),'Musica',sans(13),MUTE);txt(d,(36,352),'Neve sul lago',ser(17));txt(d,(36,380),'Lumen Trio',sans(13),MUTE)
rr(d,((W)//2+14,314,W-20,420),6,PAPER);txt(d,(W//2+30,328),'Posta',sans(13),MUTE);txt(d,(W//2+30,352),'2 persone',ser(17));txt(d,(W//2+30,380),'Marta, Luca',sans(13),MUTE)
# pila fogli a destra (bordi)
for k in range(3): d.line([sc(W-4-k*3),sc(470),sc(W-4-k*3),sc(560)],fill=(247,239,231),width=S*2)
rr(d,(0,640,W,H),0,PAPER);d.line([0,sc(640),sc(W),sc(640)],fill=LINE,width=S)
for i,(n,on) in enumerate([('Casa',0),('Testo',1),('Foto',0)]):
    x=18+i*70;rr(d,(x,652,x+62,676),6,(240,235,224) if on else PAPER,LINE);txt(d,(x+31,664),n,sans(12),INK,'mm')
icon(d,'s',W-30,664)
seal(d,W/2,722)
txt(d,(30,716),'Cerca',sans(13),MUTE);txt(d,(W-30,716),'Fogli 3',sans(13),MUTE,'ra')
A.save('/tmp/mk/a.png')
# B foglio
B=Image.new('RGB',(W*S,H*S),PAPER);d=ImageDraw.Draw(B);status(d)
# angolo piegato
d.polygon([(0,sc(44)),(sc(34),sc(44)),(0,sc(78))],fill=(236,228,214))
txt(d,(52,54),'‹',sans(26),INK)
txt(d,(24,110),'Lista della spesa',ser(34))
txt(d,(24,156),'sigillato alle 16:20',sans(12),MUTE)
body=['Pane di segale','Latte e uova','Arance','Caffè in grani','Carta da regalo']
for i,t in enumerate(body):
    y=200+i*58;d.line([sc(24),sc(y+42),sc(W-24),sc(y+42)],fill=LINE,width=S);txt(d,(24,y+6),t,ser(19))
for k in range(3): d.line([sc(W-4-k*3),sc(300),sc(W-4-k*3),sc(420)],fill=(225,218,205),width=S*2)
d.line([0,sc(650),sc(W),sc(650)],fill=LINE,width=S)
txt(d,(34,700),'Aa',sans(16));txt(d,(34,722),'Stile',sans(11),MUTE,'la')
icon(d,'s',112,708);txt(d,(104,722),'Cerca',sans(11),MUTE)
seal(d,W/2,708)
icon(d,'u',270,708);txt(d,(250,722),'Annulla',sans(11),MUTE)
icon(d,'m',W-32,708);txt(d,(W-22,722),'Menu',sans(11),MUTE,'ra')
B.save('/tmp/mk/b.png')
# C indice
C=Image.new('RGB',(W*S,H*S));grad(C,(191,221,238),(238,242,234));d=ImageDraw.Draw(C);status(d)
rr(d,(0,150,W,H),14,PAPER);d.line([sc(150),sc(160),sc(210),sc(160)],fill=LINE,width=S*3)
cats=['Recenti','Nuovo','App','Luoghi','Comandi']
for i,c in enumerate(cats): txt(d,(24+i*64,182),c,sans(14),INK if c=='App' else MUTE)
d.line([sc(24+2*64),sc(204),sc(24+2*64+30),sc(204)],fill=INK,width=S*2)
apps=[('Anteprima','Immagini'),('Browser','Siti e pagine'),('Calcolatrice','Calcoli'),('Calendario','Mese e agenda'),('Carta','Scrittura'),('Contatti','Rubrica')]
for i,(n,s) in enumerate(apps):
    y=222+i*60;rr(d,(24,y,64,y+40),8,(236,230,218));txt(d,(78,y+2),n,sans(16));txt(d,(78,y+23),s,sans(12),MUTE)
rr(d,(20,628,W-20,676),24,(243,238,228),LINE);txt(d,(44,652),'Cerca app, file e comandi',sans(15),MUTE,'lm')
seal(d,W/2,722,26)
C.save('/tmp/mk/c.png')
sh=Image.new('RGB',((W*3+20)*S,H*S),(60,60,60))
for i,im in enumerate((A,B,C)): sh.paste(im,(i*(W+10)*S,0))
sh.save('/tmp/mk/sheet.png')
