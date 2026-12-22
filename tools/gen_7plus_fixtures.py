"""Erzeugt die 7plus-Testdateien in crates/hamterm-app/tests/fixtures/7plus/
mit der Python-Referenz `ref7plus.py` (Nachbildung von 7plus v2.25).

Aufruf (aus dem Repo-Wurzelordner): python -I tools/gen_7plus_fixtures.py

Gibt zusätzlich die CRC-16 von b"123456789" aus (Testwert für `crc16`).
"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from ref7plus import crc_buf, dos_time, encode  # noqa: E402

OUT = os.path.join(HERE, '..', 'crates', 'hamterm-app', 'tests', 'fixtures', '7plus')


def write(name, data):
    with open(os.path.join(OUT, name), 'wb') as f:
        f.write(data)


def main():
    os.makedirs(OUT, exist_ok=True)
    ts = dos_time(2024, 5, 17, 13, 45, 30)
    assert ts == 0x58B16DAF, hex(ts)
    (hallo,) = encode(b'Hallo\n', 'hallo.txt', ts, 138, True)
    write('hallo.7pl', hallo)
    (b256,) = encode(bytes(range(256)), 'byte256.bin', ts, 138, True)
    write('byte256.7pl', b256)
    multi = encode(bytes(range(256))[:200], 'multi.bin', ts, 2, False)
    assert len(multi) == 2, len(multi)
    write('multi.p01', multi[0])
    write('multi.p02', multi[1])
    # Erste Datenzeile beginnt mit `.` (POP3/SMTP: Punktverdopplung).
    (punkt,) = encode(b'Puhh! Punkt am Zeilenanfang.\n', 'punkt.txt', ts, 138, True)
    assert punkt.split(b'\n')[2][:1] == b'.', punkt.split(b'\n')[2][:8]
    write('punkt.7pl', punkt)
    print('crc16(b"123456789") = 0x%04X' % crc_buf(b'123456789'))


if __name__ == '__main__':
    main()
