"""Isolated table geometry and positioned transcription for generated fixtures."""
import ctypes as C
from dataclasses import dataclass
from collections import defaultdict
from statistics import median
import re
import pypdfium2 as pdfium
from pypdfium2 import raw as raw
import numpy as np
from scipy import ndimage


@dataclass(frozen=True)
class Word:
    text: str
    b: tuple
    origin: str

    @property
    def xy(self):
        x0, y0, x1, y1 = self.b
        return (x0 + x1) / 2, (y0 + y1) / 2


def union(boxes):
    return tuple(f(b[i] for b in boxes) for i, f in enumerate((min, min, max, max)))


def within(p, b, tol=0):
    return b[0] - tol <= p[0] <= b[2] + tol and b[1] - tol <= p[1] <= b[3] + tol


def pdf_words(page):
    """Use raw UTF-32 indices (not slicing PDFium's UTF-16 text projection)."""
    text = page.get_textpage()
    height = page.get_height()
    current, boxes, words = [], [], []
    previous_origin = None
    def flush():
        if current:
            words.append(Word("".join(current), union(boxes), "pdfium"))
            current.clear()
            boxes.clear()
    try:
        for i in range(text.count_chars()):
            value = raw.FPDFText_GetUnicode(text, i)
            if not (0 < value <= 0x10ffff) or 0xd800 <= value <= 0xdfff:
                flush()
                continue
            ch = chr(value)
            if ch.isspace():
                # PDFium adds spacing and line terminators heuristically. Use
                # actual character positions to decide gaps for generated spaces.
                if ch != " " or raw.FPDFText_IsGenerated(text,i) != 1:
                    flush()
                continue
            x, y = C.c_double(), C.c_double()
            if not raw.FPDFText_GetCharOrigin(text, i, C.byref(x), C.byref(y)):
                flush()
                continue
            try:
                l, b, r, t = text.get_charbox(i)
            except pdfium.PdfiumError:
                flush()
                continue
            if boxes and (l-boxes[-1][2]>3.6 or x.value<previous_origin[0]-1.5
                          or abs(y.value-previous_origin[1])>2.5):
                flush()
            previous_origin = (x.value,y.value)
            current.append(ch)
            boxes.append((l, height - t, r, height - b))
        flush()
    finally:
        text.close()
    return words


def vector_segments(page):
    """Only top-level, stroked, axis-aligned line segments; no curves or fills."""
    h, horizontal, vertical = page.get_height(), [], []
    for obj in page.get_objects(filter=[raw.FPDF_PAGEOBJ_PATH], max_depth=1):
        fill, stroke = C.c_int(), C.c_int()
        if not raw.FPDFPath_GetDrawMode(obj, C.byref(fill), C.byref(stroke)) or not stroke.value:
            continue
        matrix = raw.FS_MATRIX()
        if not raw.FPDFPageObj_GetMatrix(obj, C.byref(matrix)):
            continue
        rgba = [C.c_uint() for _ in range(4)]
        if (not raw.FPDFPageObj_GetStrokeColor(obj, *(C.byref(v) for v in rgba))
                or rgba[3].value < 128):
            continue
        count = raw.FPDFPath_CountSegments(obj)
        if not 0 < count <= 4096:
            continue
        first = prev = None
        def add(a, b):
            if a is None:
                return
            dx, dy = abs(a[0] - b[0]), abs(a[1] - b[1])
            if dx >= 15 and dy <= 0.6:
                horizontal.append(((a[1] + b[1]) / 2, min(a[0], b[0]), max(a[0], b[0])))
            if dy >= 15 and dx <= 0.6:
                vertical.append(((a[0] + b[0]) / 2, min(a[1], b[1]), max(a[1], b[1])))
        for i in range(count):
            seg = raw.FPDFPath_GetPathSegment(obj, i)
            x, y = C.c_float(), C.c_float()
            if not seg or not raw.FPDFPathSegment_GetPoint(seg, C.byref(x), C.byref(y)):
                prev = None
                continue
            x, y = x.value, y.value
            point = (matrix.a * x + matrix.c * y + matrix.e,
                     h - matrix.b * x - matrix.d * y - matrix.f)
            kind = raw.FPDFPathSegment_GetType(seg)
            if kind == raw.FPDF_SEGMENT_MOVETO:
                first = point
            elif kind == raw.FPDF_SEGMENT_LINETO:
                add(prev, point)
            prev = point if kind != raw.FPDF_SEGMENT_BEZIERTO else None
            if raw.FPDFPathSegment_GetClose(seg):
                add(prev, first)
                prev = first
    return horizontal, vertical


def raster_segments(image, width, height):
    dark = np.asarray(image.convert("L")) < 125
    ny, nx = dark.shape
    # Long, thin connected strokes only; small text components do not count.
    hx = max(11, round(nx * 28 / width))
    vy = max(11, round(ny * 28 / height))
    horizontal = ndimage.binary_opening(dark, structure=np.ones((1, hx), bool))
    vertical = ndimage.binary_opening(dark, structure=np.ones((vy, 1), bool))
    h, v = [], []
    for mask, target, is_h in [(horizontal, h, True), (vertical, v, False)]:
        labels, _ = ndimage.label(mask)
        for obj in ndimage.find_objects(labels):
            y, x = obj
            l, r = x.start * width / nx, x.stop * width / nx
            t, b = y.start * height / ny, y.stop * height / ny
            if is_h and b - t <= 4 and r - l >= 27:
                target.append(((t + b) / 2, l, r))
            if not is_h and r - l <= 4 and b - t >= 27:
                target.append(((l + r) / 2, t, b))
    return h, v


def buckets(values, delta=1.5):
    out = []
    for a in sorted(values):
        if out and a - out[-1][0] <= delta:
            out[-1].append(a)
        else:
            out.append([a])
    return [median(v) for v in out]


def intervals_cover(parts, value, start, end):
    strips = sorted((max(a, start), min(b, end)) for v, a, b in parts
                    if abs(v - value) <= 1.8 and max(a, start) < min(b, end))
    used, tail = 0, start
    for a, b in strips:
        if b > tail:
            used += b - max(a, tail)
            tail = b
    return used / (end - start)


class UF:
    def __init__(self, n):
        self.parents = list(range(n))

    def find(self, i):
        while self.parents[i] != i:
            self.parents[i] = self.parents[self.parents[i]]
            i = self.parents[i]
        return i

    def link(self, i, j):
        self.parents[self.find(i)] = self.find(j)


def grid_tables(horizontal, vertical, origin):
    if len(horizontal) + len(vertical) > 1024:
        return [], ["line_budget"]
    n = len(horizontal)
    links = UF(n + len(vertical))
    for k, (y, l, r) in enumerate(horizontal):
        for j, (x, t, b) in enumerate(vertical):
            if l - 2 <= x <= r + 2 and t - 2 <= y <= b + 2:
                links.link(k, n + j)
    parts = defaultdict(lambda: ([], []))
    for i, h in enumerate(horizontal):
        parts[links.find(i)][0].append(h)
    for i, v in enumerate(vertical):
        parts[links.find(n+i)][1].append(v)
    tables, warnings = [], []
    for h, v in parts.values():
        xs, ys = buckets([s[0] for s in v]), buckets([s[0] for s in h])
        k, m = len(xs)-1, len(ys)-1
        if not (2 <= k <= 32 and 2 <= m <= 128 and k*m <= 512):
            continue
        # A missing outer side indicates a partial/non-table pattern, not a merge.
        perimeters = [intervals_cover(h, ys[i], xs[0], xs[-1]) for i in (0,-1)]
        perimeters += [intervals_cover(v, xs[i], ys[0], ys[-1]) for i in (0,-1)]
        if min(perimeters) < 0.91:
            warnings.append("open_grid")
            continue
        cell = UF(k*m)
        ambiguous = False
        for row in range(m):
            for col in range(k):
                for neighbor, strength in [
                    (row*k+col+1 if col+1<k else None,
                     intervals_cover(v, xs[col+1], ys[row],ys[row+1])),
                    ((row+1)*k+col if row+1<m else None,
                     intervals_cover(h, ys[row+1], xs[col],xs[col+1])),
                ]:
                    if neighbor is None:
                        continue
                    if strength <= 0.10:
                        cell.link(row*k+col, neighbor)
                    elif strength < 0.90:
                        ambiguous = True
        if ambiguous:
            warnings.append("partial_divider")
            continue
        joined = defaultdict(list)
        for i in range(k*m):
            joined[cell.find(i)].append(divmod(i,k))
        cells = []
        for coords in sorted(joined.values()):
            rows, cols = zip(*coords)
            a, z, l, r = min(rows), max(rows), min(cols), max(cols)
            rectangle = {(y,x) for y in range(a,z+1) for x in range(l,r+1)}
            if set(coords) != rectangle:
                ambiguous = True
                break
            # A transitive union must not swallow a proven internal stroke.
            if (any(intervals_cover(v, xs[x], ys[y], ys[y+1]) > 0.10
                    for y in range(a,z+1) for x in range(l+1,r+1))
                or any(intervals_cover(h, ys[y], xs[x], xs[x+1]) > 0.10
                       for y in range(a+1,z+1) for x in range(l,r+1))):
                ambiguous = True
                break
            cells.append(dict(row=a,col=l,rowspan=z-a+1,colspan=r-l+1,
                              bbox=[xs[l],ys[a],xs[r+1],ys[z+1]],text=""))
        if ambiguous:
            warnings.append("nonrectangular_merge")
            continue
        tables.append(dict(bbox=[xs[0],ys[0],xs[-1],ys[-1]], cells=cells, origin=origin))
    return sorted(tables,key=lambda t:(t["bbox"][1],t["bbox"][0])),warnings


def lines(words):
    rows = []
    for word in sorted(words,key=lambda w:(w.xy[1],w.b[0])):
        if rows and abs(rows[-1][0].xy[1] - word.xy[1]) <= 4:
            rows[-1].append(word)
        else:
            rows.append([word])
    return [sorted(r,key=lambda w:w.b[0]) for r in rows]


def render_words(words):
    return "\n".join(" ".join(w.text for w in row) for row in lines(words))


def assign(words, tables):
    words = list(words)
    leftover, crossed = [], 0
    assigned = defaultdict(list)
    for word in words:
        candidates = [(ti,ci,c) for ti,t in enumerate(tables) for ci,c in enumerate(t["cells"])
                      if within(word.xy, c["bbox"])]
        if len(candidates) != 1:
            if candidates:
                crossed += 1
            leftover.append(word)
            continue
        ti,ci,c = candidates[0]
        if not within(word.b[:2], c["bbox"], 2) or not within(word.b[2:], c["bbox"], 2):
            crossed += 1
            leftover.append(word)
            continue
        assigned[ti,ci].append(word)
    for (ti,ci), values in assigned.items():
        tables[ti]["cells"][ci]["text"] = render_words(values)
    return leftover, crossed


def align(words):
    """Repeated left starts and safe horizontal gutters, never a span guess."""
    rows = []
    for row in lines(words):
        chunks = []
        for w in row:
            if chunks and w.b[0] - chunks[-1][-1].b[2] < 16:
                chunks[-1].append(w)
            else:
                chunks.append([w])
        rows.append((row, chunks))
    groups = []
    for row, chunks in rows:
        if len(chunks) < 2:
            continue
        y = row[0].xy[1]
        starts = [c[0].b[0] for c in chunks]
        previous = groups[-1][-1] if groups else None
        if previous and y-previous[0] <= 58 and sum(
            any(abs(a-b)<=11 for b in previous[1]) for a in starts)>=2:
            groups[-1].append((y,starts,chunks))
        else:
            groups.append([(y,starts,chunks)])
    tables, warnings = [], []
    for group in groups:
        if len(group) < 3:
            continue
        row_boxes = [[union([w.b for w in c]) for c in chunks] for _,_,chunks in group]
        starts = [b[0] for row in row_boxes for b in row]
        columns = [x for x in buckets(starts,11) if sum(abs(x-a)<=11 for a in starts)>=2]
        n=len(columns)
        if not 2 <= n <= 12 or min(np.diff(columns)) < 18:
            continue
        if n == 2 and any(
            len(render_words(c).split()) >= 7 for _,_,chunks in group for c in chunks):
            warnings.append("columns_not_table")
            continue
        keyed = {}
        for i,row in enumerate(row_boxes):
            for b in row:
                j=min(range(n),key=lambda j:abs(b[0]-columns[j]))
                if abs(b[0]-columns[j])>11 or (i,j) in keyed:
                    break
                keyed[i,j]=b
        if len(keyed)!=len(starts):
            warnings.append("unstable_starts")
            continue
        bboxes = row_boxes
        xs=[min(b[0] for (i,j),b in keyed.items() if j==0)-2]
        for c in range(n-1):
            a=max(b[2] for (i,j),b in keyed.items() if j==c)
            b=min(b[0] for (i,j),b in keyed.items() if j==c+1)
            if a+2>=b:
                break
            xs.append((a+b)/2)
        if len(xs)!=n:
            warnings.append("unstable_gutter")
            continue
        xs.append(max(b[2] for (i,j),b in keyed.items() if j==n-1)+2)
        ys=[min(b[1] for b in bboxes[0])-2]
        for a,b in zip(bboxes,bboxes[1:]):
            ys.append((max(x[3] for x in a)+min(x[1] for x in b))/2)
        ys.append(max(b[3] for b in bboxes[-1])+2)
        if min(np.diff(ys)) <= 2:
            warnings.append("unstable_rows")
            continue
        # No known topology for continuation-only lines. Deliberately do not claim spans.
        cells=[dict(row=i,col=j,rowspan=1,colspan=1,bbox=[xs[j],ys[i],xs[j+1],ys[i+1]],text="")
               for i in range(len(ys)-1) for j in range(len(xs)-1)]
        tables.append(dict(origin="aligned",bbox=[xs[0],ys[0],xs[-1],ys[-1]],cells=cells))
    return tables,warnings
