"""One request per process. All paths and font names come from the host."""
import io
import json
import math
import struct
import sys
import warnings

sys.path.insert(0, sys.argv[1])


class Failure(Exception):
    pass


def require(ok, code=1):
    if not ok:
        raise Failure(code)


def pack(n):
    return struct.pack("<q", n)


def count(n):
    return struct.pack("<I", n)


def record(data):
    return count(len(data)) + data


def take(n):
    b = src.read(n)
    require(len(b) == n)
    return b


def integer():
    return struct.unpack("<q", take(8))[0]


def length():
    return struct.unpack("<I", take(4))[0]


def blob():
    n = length()
    require(n <= limit, 2)
    return take(n)


def codec():
    n = length()
    require(n in (0, 1) and length() == 0, 4)
    return ("PNG", "JPEG")[n]


def fits(w, h):
    require(w > 0 and h > 0)
    require(w <= min(pixels, limit // 4) // h, 2)


def extent(w, h):
    return record(pack(w) + pack(h))


def raster(image):
    w, h = image.size
    fits(w, h)
    return record(extent(w, h) + pack(w * 4) + record(image.convert("RGBA").tobytes()))


class Sink(io.BytesIO):
    def write(self, b):
        require(self.tell() + len(b) <= limit, 2)
        return super().write(b)


def decode():
    from PIL import Image
    data, fmt = blob(), codec()
    if fmt == "PNG":
        require(data.startswith(b"\x89PNG\r\n\x1a\n") and data[12:16] == b"IHDR")
        fits(*struct.unpack(">II", data[16:24]))
    else:
        require(data.startswith(b"\xff\xd8") and data.endswith(b"\xff\xd9"))
    with Image.open(io.BytesIO(data), formats=[fmt]) as im:
        fits(*im.size)
        require(getattr(im, "n_frames", 1) == 1, 4)
        if fmt == "PNG":
            im.verify()
            with Image.open(io.BytesIO(data), formats=[fmt]) as verified:
                return raster(verified)
        return raster(im)


def encode():
    from PIL import Image
    length()
    length()
    w, h, stride = integer(), integer(), integer()
    fits(w, h)
    require(w * 4 <= stride <= limit // h, 2)
    data, fmt = blob(), codec()
    require(len(data) == stride * h)
    im = Image.frombytes("RGBA", (w, h), data, "raw", "RGBA", stride, 1)
    if fmt == "JPEG":
        require(im.getextrema()[3] == (255, 255), 4)
        im = im.convert("RGB")
    sink = Sink()
    im.save(sink, format=fmt)
    return record(sink.getvalue())


def pdf():
    import pypdfium2 as pdfium
    data, page = blob(), integer()
    require(data.startswith(b"%PDF-"))
    require(1 <= page <= pages, 2)
    # No form environment, scripting callbacks, attachment or link handling.
    try:
        doc = pdfium.PdfDocument(data)
    except pdfium.PdfiumError as exc:
        raise Failure(3 if "password" in str(exc).lower() else 1) from exc
    with doc:
        total = len(doc)
        require(total <= pages, 2)
        require(page <= total)
        p = doc[page - 1]
        w, h = map(math.ceil, p.get_size())
        fits(w, h)
        bitmap = p.render(scale=1, draw_annots=False)
        require((bitmap.width, bitmap.height) == (w, h))
        return count(1) + record(pack(page) + pack(total) + raster(bitmap.to_pil()))


def layout():
    import uharfbuzz as hb
    value = blob().decode()
    length()
    family, language = blob().decode(), blob().decode()
    rtl, size, width = take(1)[0], integer(), integer()
    require(family in fonts and 0 < size <= 512000 and len(language) <= 64, 4)
    require(len(value) <= min(limit // 48, 100000), 2)
    fits(width, 1)
    with open(fonts[family], "rb") as f:
        face = hb.Face(f.read())
    font = hb.Font(face)
    font.scale = (size, size)
    metrics = font.get_font_extents("ltr")
    line = max(size, metrics.ascender - metrics.descender + metrics.line_gap)
    token = record(pack(list(fonts).index(family)) + pack(size))
    glyphs = bytearray()
    n = start = top = 0
    for paragraph in value.split("\n"):
        buf = hb.Buffer()
        buf.add_codepoints(list(map(ord, paragraph)))
        buf.direction = "rtl" if rtl else "ltr"
        buf.language = language
        buf.guess_segment_properties()
        hb.shape(font, buf)
        infos = buf.glyph_infos or []
        require(n + len(infos) <= min(limit // 48, 100000), 2)
        ends = sorted({g.cluster for g in infos} | {len(paragraph)})
        end = dict(zip(ends, ends[1:]))
        groups = []
        for g, pos in zip(infos, buf.glyph_positions or []):
            require(g.codepoint > 0, 4)
            if not groups or groups[-1][0].cluster != g.cluster:
                groups.append([g, []])
            groups[-1][1].append((g, pos))
        rows, row, used = [], [], 0
        for _, group in (reversed(groups) if rtl else groups):
            advance = sum(pos.x_advance for _, pos in group)
            require(0 <= advance <= width * 1000, 2)
            if used + advance > width * 1000:
                rows.append((row, used))
                row, used = [], 0
            row.append(group)
            used += advance
        rows.append((row, used))
        for row, used in rows:
            fits(width, (top + line + 999) // 1000)
            pen = width * 1000 - used if rtl else 0
            for group in (reversed(row) if rtl else row):
                for g, pos in group:
                    glyphs.extend(record(token + struct.pack(
                        "<5q", g.codepoint, start + g.cluster, start + end[g.cluster],
                        pen + pos.x_offset, top + metrics.ascender - pos.y_offset)))
                    pen += pos.x_advance
                    n += 1
            top += line
        start += len(paragraph) + 1
    return record(extent(width, (top + 999) // 1000) + count(n) + glyphs)


def render():
    import freetype as ft
    from PIL import Image
    length()
    length()
    w, h, n = integer(), integer(), length()
    fits(w, h)
    require(n <= min(limit // 48, 100000), 2)
    image = Image.new("RGBA", (w, h))
    face = None
    for _ in range(n):
        length()
        index, size = struct.unpack("<qq", blob())
        gid, start, end, x, y = struct.unpack("<5q", take(40))
        require(0 <= index < len(fonts) and 0 < size <= 512000)
        if face is None:
            identity = (index, size)
            face = ft.Face(list(fonts.values())[index])
            face.set_char_size(round(size * 64 / 1000))
        require((index, size) == identity and 0 < gid < face.num_glyphs)
        require(0 <= start < end <= 100000)
        face.load_glyph(gid, ft.FT_LOAD_RENDER | ft.FT_LOAD_NO_BITMAP | ft.FT_LOAD_NO_HINTING)
        g = face.glyph
        b = g.bitmap
        if not b.width or not b.rows:
            continue
        require(b.pixel_mode == ft.FT_PIXEL_MODE_GRAY and b.pitch >= b.width, 4)
        require(b.pitch * b.rows <= limit, 2)
        mask = Image.frombytes("L", (b.width, b.rows), bytes(b.buffer), "raw", "L", b.pitch, 1)
        left, up = round(x / 1000) + g.bitmap_left, round(y / 1000) - g.bitmap_top
        image.paste((0, 0, 0, 255), (left, up, left+b.width, up+b.rows), mask)
    return raster(image)


try:
    cfg = json.loads(sys.stdin.buffer.readline())
    limit, pixels, pages, fonts, method = cfg
    src = sys.stdin.buffer
    warnings.simplefilter("error")
    body = (decode, encode, pdf, layout, render)[method]()
    sys.stdout.buffer.write(b"\0" + body)
except Failure as failure:
    sys.exit(failure.args[0])
except MemoryError:
    sys.exit(2)
except ImportError:
    sys.exit(4)
except Exception:
    sys.exit(1)
