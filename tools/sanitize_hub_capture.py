#!/usr/bin/env python3
"""Erzeugt die bereinigte Test-Fixture aus dem privaten Original-Mitschnitt.

Nur lokal ausfuehren (Original liegt im Repo-Root, ist git-ausgeschlossen und
wird NIE eingecheckt). Nicht in CI laufen lassen. Aufruf:

    python tools/sanitize_hub_capture.py

Ausgabe: crates/hamterm-transport/tests/fixtures/hub-capture.hex
Format: eine Zeile je Datagramm, "TX <hex>" (von uns) oder "RX <hex>" (vom Hub);
Nutzlast = AX.25-Frame + FCS. IP-Adressen werden nicht uebernommen.

Bereinigung: Info-Felder der Datagramme in REDACT werden durch 'x' ersetzt
(CR bleibt), danach wird die FCS neu berechnet. Betroffen:
  20 Challenge-Antwort (aus dem Passwort abgeleitet)
  21-23, 26, 29, 30  OpenBCM-Begruessung (Name, letzter Login), Postfachliste,
                     Info-Block (Sysop-Name, Host-/Port-Angaben)
Rufzeichen im Adressfeld bleiben (oeffentliche Identitaeten).
"""
import os, struct, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "hub-capture.pcapng")
DST = os.path.join(ROOT, "crates/hamterm-transport/tests/fixtures/hub-capture.hex")
HUB_IP = bytes([44, 143, 40, 90])  # oeffentlicher Hub; alles andere gilt als lokal (TX)
REDACT = {20, 21, 22, 23, 26, 29, 30}  # 1-basierte Datagramm-Nummern


def crc16_x25(data):
    crc = 0xFFFF
    for b in data:
        crc ^= b
        for _ in range(8):
            crc = (crc >> 1) ^ 0x8408 if crc & 1 else crc >> 1
    return crc ^ 0xFFFF


def packets(buf):
    pos = 0
    while pos + 12 <= len(buf):
        btype, blen = struct.unpack_from("<II", buf, pos)
        if btype == 6:  # Enhanced Packet Block
            caplen = struct.unpack_from("<I", buf, pos + 20)[0]
            yield buf[pos + 28 : pos + 28 + caplen]
        pos += blen


def info_offset(frame):
    i = 0
    while not frame[i + 6] & 1:  # Adress-Ende-Bit im letzten SSID-Byte
        i += 7
    i += 7  # hinter letzter Adresse
    ctrl = frame[i]
    if ctrl & 1 == 0:  # I-Frame
        return i + 2  # Control + PID
    return None


def main():
    if not os.path.exists(SRC):
        sys.exit(f"Original-Mitschnitt fehlt: {SRC} (nur lokal vorhanden, nicht in CI).")
    raw = open(SRC, "rb").read()
    lines = []
    for n, pkt in enumerate(packets(raw), 1):
        ihl = (pkt[14] & 0x0F) * 4
        src = pkt[26:30]
        payload = pkt[14 + ihl + 8 :]
        frame = bytearray(payload[:-2])
        if n in REDACT:
            off = info_offset(frame)
            assert off is not None, f"Datagramm {n}: kein I-Frame"
            for k in range(off, len(frame)):
                if frame[k] != 0x0D:
                    frame[k] = ord("x")
        frame += struct.pack("<H", crc16_x25(bytes(frame)))
        lines.append(("TX " if src != HUB_IP else "RX ") + frame.hex())
    open(DST, "w", newline="\n").write("\n".join(lines) + "\n")
    print(f"{len(lines)} Datagramme -> {DST}")


if __name__ == "__main__":
    sys.exit(main())
