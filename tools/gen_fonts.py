#!/usr/bin/env python3
"""Convert X11 PCF bitmap fonts to the compact format read by xv-ui.

Usage: gen_fonts.py input.pcf.gz output.fnt

Output: ascent u8, descent u8, then for each code point 32..=255:
advance i8, left i8, width u8, ascent i8, descent i8,
followed by (ascent+descent) rows of ceil(width/8) bytes, MSB first.
"""
import gzip, struct, sys

def main(src, dst):
    data = gzip.open(src).read()
    assert data[:4] == b"\x01fcp"
    n, = struct.unpack_from("<i", data, 4)
    toc = {}
    for i in range(n):
        kind, _fmt, _size, off = struct.unpack_from("<4i", data, 8 + 16 * i)
        toc[kind] = off

    def table(kind):
        off = toc[kind]
        fmt, = struct.unpack_from("<i", data, off)
        return off + 4, fmt, (">" if fmt & 4 else "<")

    p, fmt, e = table(4)  # metrics
    metrics = []
    if fmt & 0x100:
        count, = struct.unpack_from(e + "h", data, p); p += 2
        for i in range(count):
            metrics.append([b - 0x80 for b in data[p + 5 * i:p + 5 * i + 5]])
    else:
        count, = struct.unpack_from(e + "i", data, p); p += 4
        for i in range(count):
            metrics.append(list(struct.unpack_from(e + "5h", data, p + 12 * i)))

    p, fmt, e = table(8)  # bitmaps
    count, = struct.unpack_from(e + "i", data, p); p += 4
    offsets = struct.unpack_from(e + "%di" % count, data, p); p += 4 * count
    p += 16
    pad, msbit, msbyte, unit = 1 << (fmt & 3), bool(fmt & 8), bool(fmt & 4), 1 << ((fmt >> 4) & 3)

    p2, fmt2, e2 = table(32)  # encodings
    lo2, hi2, lo1, hi1, _default = struct.unpack_from(e2 + "5h", data, p2); p2 += 10
    cols = hi2 - lo2 + 1
    def glyph_index(cp):
        b1, b2 = cp >> 8, cp & 255
        if not (lo1 <= b1 <= hi1 and lo2 <= b2 <= hi2):
            return None
        g, = struct.unpack_from(e2 + "H", data, p2 + 2 * ((b1 - lo1) * cols + b2 - lo2))
        return None if g == 0xFFFF else g

    p3, _f, e3 = table(2)  # accelerators: 8 flag bytes, then ascent, descent
    ascent, descent = struct.unpack_from(e3 + "2i", data, p3 + 8)

    out = bytearray([ascent, descent])
    for cp in range(32, 256):
        g = glyph_index(cp)
        if g is None:
            out += bytes(5)
            continue
        left, right, adv, asc, desc = metrics[g][:5]
        width, height = max(right - left, 0), max(asc + desc, 0)
        out += struct.pack("bbBbb", adv, left, width, asc, desc)
        row_bytes = (width + 7) // 8
        stride = (row_bytes + pad - 1) // pad * pad
        for y in range(height):
            row = bytearray(data[p + offsets[g] + y * stride:][:stride])
            if not msbit:
                row = bytearray(int(f"{b:08b}"[::-1], 2) for b in row)
            if msbit != msbyte and unit > 1:
                for i in range(0, len(row), unit):
                    row[i:i + unit] = row[i:i + unit][::-1]
            out += row[:row_bytes]
    open(dst, "wb").write(out)

if __name__ == "__main__":
    main(*sys.argv[1:])
