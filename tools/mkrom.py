#!/usr/bin/env python3
"""Pack the ESP32-S3 ROM ELF (from espressif/esp-rom-elfs, Apache-2.0) into the flat
blob the emulator loads: b"XROM" + 0x60000 bytes of ROM + DRAM init records."""
import struct, sys
from elftools.elf.elffile import ELFFile

elf = ELFFile(open(sys.argv[1], 'rb'))
rom = bytearray(0x60000)
inits = []
for s in elf.iter_sections():
    a, n = s['sh_addr'], s['sh_size']
    if not a or not n or s['sh_type'] != 'SHT_PROGBITS':
        continue
    d = s.data()
    if 0x40000000 <= a < 0x40060000:
        rom[a - 0x40000000:a - 0x40000000 + n] = d
    elif 0x3FF00000 <= a < 0x3FF20000:
        o = 0x40000 + a - 0x3FF00000
        rom[o:o + n] = d
    elif 0x3FC80000 <= a < 0x3FD00000:
        inits.append((a, d))
    else:
        print('skip', s.name, hex(a), file=sys.stderr)
out = bytearray(b'XROM') + rom
out += struct.pack('<I', len(inits))
for a, d in inits:
    out += struct.pack('<II', a, len(d)) + d
open(sys.argv[2], 'wb').write(out)
print('wrote', len(out), 'bytes,', len(inits), 'init records')
