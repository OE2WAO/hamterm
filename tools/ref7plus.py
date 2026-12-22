import os, random, sys
# --- tables
code = bytes(list(range(0x21,0x2a))+list(range(0x2b,0x7f))+list(range(0x80,0x91))+[0x92]+list(range(0x94,0xfd)))
assert len(code)==216
decode = {c:i for i,c in enumerate(code)}
bit = [0x9188,0x48C4,0x2462,0x1231,0x8108,0x4084,0x2042,0x1021]
crctab=[]
for n in range(256):
    r=0
    for m in range(8):
        if n & (0x80>>m): r ^= bit[m]
    crctab.append(r)
def crc_upd(c,y): return crctab[c>>8] ^ (((c&255)<<8)|y)
def crc_buf(bs,c=0):
    for y in bs: c=crc_upd(c,y)
    return c
def add_crc2(line):  # line: bytearray len>=67, uses [0..66] reversed
    c=0
    for i in range(66,-1,-1): c=crc_upd(c,line[i])
    c&=0x7fff
    return bytes(line[:67])+bytes([code[c%216],code[c//216]])
def mcrc_line(prefix):  # prefix up to and incl. marker+ext char (66 bytes)
    c=crc_buf(prefix)%216
    return prefix+bytes([code[c]])
def enc_line(group62, lineno):
    g=group62.ljust(62,b'\0'); out=bytearray()
    for i in range(2):
        af=[]
        blk=g[i*31:(i+1)*31]
        for j in range(8):
            n=4 if j<7 else 3
            v=int.from_bytes(blk[j*4:j*4+n],'big'); af.append(v)
        af[7]=af[7]|((af[6]&127)<<24)
        af[6]=(af[6]>>7)|((af[5]&63)<<25)
        af[5]=(af[5]>>6)|((af[4]&31)<<26)
        af[4]=(af[4]>>5)|((af[3]&15)<<27)
        af[3]=(af[3]>>4)|((af[2]&7)<<28)
        af[2]=(af[2]>>3)|((af[1]&3)<<29)
        af[1]=(af[1]>>2)|((af[0]&1)<<30)
        af[0]=af[0]>>1
        for v in af:
            for _ in range(3):
                out.append(code[v%216]); v//=216
            out.append(code[v])
    cs=crc_buf(bytes(out))&0x3fff
    v=((lineno&0x1ff)<<14)|cs
    for _ in range(2):
        out.append(code[v%216]); v//=216
    out.append(code[v])
    return add_crc2(out)
def dec_line(line):
    assert crc_buf(line[:64])&0x3fff == ((decode[line[64]]+216*decode[line[65]]+46656*decode[line[66]])&0x3fff)
    cs=decode[line[64]]+216*decode[line[65]]+46656*decode[line[66]]
    lineno=cs>>14
    after=[]
    for k in range(16):
        v=0
        for j in range(4*k+3,4*k-1,-1): v=v*216+decode[line[j]]
        after.append(v)
    out=bytearray()
    for i in range(2):
        af=after[i*8:i*8+8]
        af=list(af)
        af[0]=((af[0]<<1)|(af[1]>>30))&0xffffffff
        af[1]=((af[1]<<2)|(af[2]>>29))&0xffffffff
        af[2]=((af[2]<<3)|(af[3]>>28))&0xffffffff
        af[3]=((af[3]<<4)|(af[4]>>27))&0xffffffff
        af[4]=((af[4]<<5)|(af[5]>>26))&0xffffffff
        af[5]=((af[5]<<6)|(af[6]>>25))&0xffffffff
        af[6]=((af[6]<<7)|(af[7]>>24))&0xffffffff
        af[7]=(af[7]<<8)&0xffffffff
        for j in range(8):
            out+=af[j].to_bytes(4,'big')[:4 if j<7 else 3]
    return lineno,bytes(out)
def dos_time(y,mo,d,h,mi,s): return ((y-1980)<<25)|(mo<<21)|(d<<16)|(h<<11)|(mi<<5)|(s//2)
def encode(data,name,ts,blocklines=138,extended=True,delim=b'\n'):
    # name: original (<=60), 8.3 header name derived by caller rule
    base,_,ext=name.rpartition('.') if '.' in name else (name,'','')
    f8=base.lower()[:8]; e3=ext.lower()[:3]
    hdr=(f8+('.'+e3 if e3 else '')).upper()
    size=len(data); bs=blocklines*62
    if bs>size: bs=size
    if bs>512*62: bs=512*62
    bl=(bs+61)//62; parts=(size+bs-1)//bs
    files=[]
    for part in range(1,parts+1):
        cur=bs
        if part==parts and parts>1:
            if size%bs: cur=size%bs
            cur=((cur+61)//62)*62
        h=(" go_7+. %03d of %03d %-12s %07d %04X %03X (7PLUS v2.2) "%(part,parts,hdr,size,((cur+61)//62)*64,bl)).encode('latin1')
        h+=b'\xb0\xb1\xb2'+(b'*' if extended else b'\xdb')
        lines=[add_crc2(bytearray(mcrc_line(h)))]
        if part==1 and extended:
            l=bytearray(b'/'*62+b'\xb0\xb1\xb2*'); nb=name.encode('latin1'); l[1:1+len(nb)]=nb
            lines.append(add_crc2(bytearray(mcrc_line(bytes(l)))))
        chunk=data[(part-1)*bs:part*bs]
        for n in range(0,len(chunk),62):
            lines.append(enc_line(chunk[n:n+62],n//62))
        if parts>1: s=" stop_7+. (%s.P%02X/%02X) [%X]"%(base.lower()[:8].upper(),part,parts,ts)
        else: s=" stop_7+. (%s.7PL) [%X]"%(base.lower()[:8].upper(),ts)
        l=bytearray(s.encode().ljust(62,b' ')+b'\xb0\xb1\xb2\xdb')
        lines.append(add_crc2(bytearray(mcrc_line(bytes(l)))))
        files.append(delim.join(lines)+delim)
    return files
def decode_files(files):
    out=bytearray(); total=None
    for f in files:
        ls=f.replace(b'\r\n',b'\n').replace(b'\r',b'\n').split(b'\n')
        i=0
        while not ls[i].startswith(b' go_7+. '): i+=1
        hd=ls[i]; i+=1
        fld=hd[8:].split()
        part,parts,fname,size=int(fld[0]),int(fld[2]),fld[3],int(fld[4]); total=size
        if fld[-1][:3]==b'\xb0\xb1\xb2' and fld[-1][3:4]==b'*' and part==1: i+=1
        for l in ls[i:]:
            if l.startswith(b' stop_7+.'): break
            if len(l)<67: continue
            n,d=dec_line(l[:69] if len(l)>=69 else l); out+=d
    return bytes(out[:total])
if __name__=='__main__':
    random.seed(1)
    for t in [b'H',b'Hallo\n',bytes(range(256)),bytes(62),bytes(range(62))*3,os.urandom(20000)]:
        for ext in (True,False):
            for bl in (138,5,512):
                fs=encode(t,'test.dat',0x3A2B1C0D,bl,ext)
                assert decode_files(fs)==t,(len(t),ext,bl)
    print('roundtrip ok')
    ts=dos_time(2024,5,17,13,45,30); print(hex(ts))
    for d,n in [(b'Hallo\n','hallo.txt'),(bytes(range(256)),'byte256.bin')]:
        fs=encode(d,n,ts,138,True)
        print(n)
        for f in fs:
            for x in f.split(b'\n'): print(repr(x))
    fs=encode(bytes(range(256))[:200],'multi.bin',ts,2,False)
    print(len(fs))
    for x in fs[0].split(b'\n')[:3]: print(repr(x))
    for x in fs[-1].split(b'\n')[-3:]: print(repr(x))
