from PIL import Image, ImageDraw, ImageFilter
S=1024
def lerp(a,b,t): return tuple(int(a[i]+(b[i]-a[i])*t) for i in range(3))
# background gradient (diagonal) on rounded square
bg=Image.new("RGB",(S,S))
top=(18,113,214); bot=(102,46,196)
px=bg.load()
for y in range(S):
    for x in range(0,S):
        t=(x*0.35+y*0.65)/S
        px[x,y]=lerp(top,bot,min(1,t))
mask=Image.new("L",(S,S),0)
m=72
ImageDraw.Draw(mask).rounded_rectangle([m,m,S-m,S-m],radius=200,fill=255)
icon=Image.new("RGBA",(S,S),(0,0,0,0))
# soft shadow
sh=Image.new("RGBA",(S,S),(0,0,0,0)); ImageDraw.Draw(sh).rounded_rectangle([m,m+18,S-m,S-m+18],radius=200,fill=(0,0,0,110))
sh=sh.filter(ImageFilter.GaussianBlur(18)); icon.alpha_composite(sh)
icon.paste(bg,(0,0),mask)
d=ImageDraw.Draw(icon)
# TV screen
x0,y0,x1,y1=232,300,792,690
d.rounded_rectangle([x0,y0,x1,y1],radius=70,fill=(255,255,255,255))
d.rounded_rectangle([x0+34,y0+34,x1-34,y1-34],radius=44,fill=(16,24,48,255))
# antennas
d.line([(430,300),(352,196)],fill=(255,255,255,255),width=34)
d.line([(594,300),(672,196)],fill=(255,255,255,255),width=34)
for c in [(352,196),(672,196)]:
    d.ellipse([c[0]-30,c[1]-30,c[0]+30,c[1]+30],fill=(255,255,255,255))
# stand
d.rounded_rectangle([432,712,592,748],radius=18,fill=(255,255,255,235))
d.rounded_rectangle([372,760,652,800],radius=20,fill=(255,255,255,235))
# play triangle with gradient-ish color
cx,cy=512,495
tri=[(cx-64,cy-92),(cx-64,cy+92),(cx+100,cy)]
d.polygon(tri,fill=(56,200,255,255))
icon.save("/tmp/icon/icon-1024.png")
icon.resize((256,256),Image.LANCZOS).save("/tmp/icon/preview-256.png")
icon.save("/tmp/icon/app.ico",sizes=[(16,16),(24,24),(32,32),(48,48),(64,64),(128,128),(256,256)])
icon.save("/tmp/icon/app.icns")
icon.resize((32,32),Image.LANCZOS).resize((128,128),Image.NEAREST).save("/tmp/icon/preview-32.png")
