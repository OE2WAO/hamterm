"""Erzeugt crates/hamterm-app/src/transfer/huffman_tables.rs aus LinPac src/comp.cc.

Aufruf: python tools/gen_huffman_tables.py <pfad/zu/comp.cc> crates/hamterm-app/src/transfer/huffman_tables.rs
"""
import re, sys
src = open(sys.argv[1], encoding='latin-1').read()
def block(name):
    s = src.index(name + '[] = {')
    return src[s:src.index('};', s)]
enc = [(int(a, 16), int(b)) for a, b in re.findall(r'\{(0x[0-9a-fA-F]+),\s*(\d+)\}', block('huffencodtab'))]
dec = [(int(a), int(b)) for a, b in re.findall(r'\{\s*(\d+),\s*(\d+)\}', block('huffdecodtab'))]
assert len(enc) == 256, len(enc)
# Plausibilitaet: jede Blattzahl 0..255 genau einmal
leaves = sorted(a for a, b in dec if b == 0)
assert leaves == list(range(256)), 'Blaetter'
out = []
out.append('//! Huffman-Tabellen für //COMP, maschinell erzeugt aus LinPac `src/comp.cc`')
out.append('//! (github.com/srl295/linpac), dort übernommen aus TNT `comp.c`')
out.append('//! (Copyright (C) 1993-1996 Mark Wahl DL4YBG, aktualisiert Johann Hanne;')
out.append('//! LinPac (c) Radek Burget OK2JBG, GPL). Nicht von Hand ändern;')
out.append('//! neu erzeugen mit `tools/gen_huffman_tables.py`.')
out.append('')
out.append('/// Kodiertabelle je Byte: (Bitmuster MSB-bündig, Anzahl Bits).')
out.append('#[rustfmt::skip]')
out.append('pub(super) const ENCODE: [(u16, u8); 256] = [')
for i in range(0, 256, 4):
    out.append('    ' + ' '.join('(0x%04x, %d),' % e for e in enc[i:i+4]))
out.append('];')
out.append('')
out.append('/// Entpack-Baum: (Knoten bei Bit 0, Knoten bei Bit 1); Blatt, wenn das')
out.append('/// zweite Feld 0 ist, dann ist das erste Feld der Bytewert.')
out.append('#[rustfmt::skip]')
out.append('pub(super) const DECODE: [(u16, u16); %d] = [' % len(dec))
for i in range(0, len(dec), 4):
    out.append('    ' + ' '.join('(%d, %d),' % e for e in dec[i:i+4]))
out.append('];')
open(sys.argv[2], 'w', encoding='utf-8', newline='\n').write('\n'.join(out) + '\n')
print(len(enc), len(dec), max(max(a,b) for a,b in dec))
