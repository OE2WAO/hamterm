#!/usr/bin/env python3
"""Macht aus einem hamterm-Mitschnitt (.pcap, LINKTYPE_AX25) eine bereinigte
Test-Fixture im Format von `crates/hamterm-transport/tests/fixtures/*.hex`.

Nur lokal ausfuehren; der Original-Mitschnitt ist git-ausgeschlossen und wird
NIE eingecheckt (er kann Passwort-Antworten und private Mails enthalten).

    python tools/pcap_to_fixture.py MITSCHNITT.pcap ZIEL.hex --own OE2WAO \
        --redact 10,12,13-26

Ausgabe: eine Zeile je Frame, "TX <hex>" (Quelle = eigenes Rufzeichen, jede
SSID) oder "RX <hex>"; Nutzlast = AX.25-Frame + FCS (wie ein AXUDP-Datagramm).
Bei den Frames in --redact (1-basiert) wird das Info-Feld eines I- oder
UI-Frames durch 'x' ersetzt (CR bleibt, Laenge bleibt); danach wird die FCS
neu berechnet. Rufzeichen im Adressfeld bleiben (oeffentliche Identitaeten).
"""
import argparse
import struct
import sys


def crc16_x25(data):
    crc = 0xFFFF
    for b in data:
        crc ^= b
        for _ in range(8):
            crc = (crc >> 1) ^ 0x8408 if crc & 1 else crc >> 1
    return crc ^ 0xFFFF


def frames(buf):
    magic, _, _, _, _, _, linktype = struct.unpack_from("<IHHiIII", buf, 0)
    if magic != 0xA1B2C3D4 or linktype != 3:
        sys.exit("Kein hamterm-Mitschnitt (pcap, LINKTYPE_AX25) erwartet")
    pos = 24
    while pos + 16 <= len(buf):
        incl = struct.unpack_from("<I", buf, pos + 8)[0]
        yield buf[pos + 16 : pos + 16 + incl]
        pos += 16 + incl


def base_call(addr):
    return "".join(chr(b >> 1) for b in addr[:6]).strip()


def info_offset(frame):
    i = 0
    while not frame[i + 6] & 1:  # Adress-Ende-Bit im letzten SSID-Byte
        i += 7
    i += 7
    ctrl = frame[i]
    if ctrl & 1 == 0 or ctrl & 0xEF == 0x03:  # I- oder UI-Frame
        return i + 2  # Control + PID
    return None


def parse_ranges(text):
    out = set()
    for part in filter(None, text.split(",")):
        a, _, b = part.partition("-")
        out.update(range(int(a), int(b or a) + 1))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("src")
    ap.add_argument("dst")
    ap.add_argument("--own", required=True, help="eigenes Rufzeichen ohne SSID")
    ap.add_argument("--redact", default="", help="z. B. 10,12,13-26")
    args = ap.parse_args()
    redact = parse_ranges(args.redact)
    lines = []
    for n, f in enumerate(frames(open(args.src, "rb").read()), 1):
        frame = bytearray(f)
        if n in redact:
            off = info_offset(frame)
            if off is None:
                sys.exit(f"Frame {n}: kein I-/UI-Frame, nichts zu bereinigen")
            for k in range(off, len(frame)):
                if frame[k] != 0x0D:
                    frame[k] = ord("x")
        tx = base_call(frame[7:14]) == args.own.upper()
        frame += struct.pack("<H", crc16_x25(bytes(frame)))
        lines.append(("TX " if tx else "RX ") + frame.hex())
    open(args.dst, "w", newline="\n").write("\n".join(lines) + "\n")
    print(f"{len(lines)} Frames -> {args.dst} ({len(redact)} bereinigt)")


if __name__ == "__main__":
    sys.exit(main())
