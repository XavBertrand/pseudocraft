"""Markdown projection and a small source→replacement range check for M6A."""
import re


def escape(text):
    return (text.replace("&","&amp;").replace("<","&lt;").replace(">","&gt;")
            .replace("\\","\\\\").replace("|","\\|").replace("`","\\`")
            .replace("[","\\[").replace("]","\\]").replace("\n","<br>"))


def dump_table(table):
    cells = table["cells"]
    if any(c["rowspan"]!=1 or c["colspan"]!=1 for c in cells):
        # GFM pipe tables cannot describe row/column spans.
        return "\n".join(
            f"- Ligne {c['row']+1}, colonne {c['col']+1}"
            + (f" (fusion {c['rowspan']}×{c['colspan']})" if max(c['rowspan'],c['colspan'])>1 else "")
            + f" : {escape(c['text'])}" for c in cells
        )
    m, n = max(c["row"] for c in cells)+1, max(c["col"] for c in cells)+1
    values = {(c["row"],c["col"]):escape(c["text"]) for c in cells}
    row = lambda i: "| " + " | ".join(values.get((i,j),"") for j in range(n)) + " |"
    return "\n".join([row(0), "| " + " | ".join(["---"]*n) + " |", *(row(i) for i in range(1,m))])


def fenced_literal(text):
    # A longer fence cannot be terminated by document content.
    width=max(3,1+max(map(len,re.findall(r"`+",text)),default=0))
    return "`"*width + "\n" + text + "\n" + "`"*width


def emit(tables, remainder, notices=()):
    parts = [dump_table(t) for t in tables]
    if notices:
        parts.append("> Couverture ou structure à vérifier : " + ", ".join(sorted(set(notices))) + ".")
    if remainder.strip():
        parts.append("**Texte non associé au tableau**\n\n"+fenced_literal(remainder))
    return "\n\n".join(parts)+"\n"


def canonical_cells(cells):
    """Emit UTF-8 bytes and the half-open cell intervals. Keep empty cells."""
    out=bytearray()
    ranges=[]
    previous=None
    for cell in sorted(cells,key=lambda c:(c["row"],c["col"])):
        if previous is not None:
            out.extend(b"\t" if cell["row"]==previous else b"\n")
        start=len(out)
        out.extend(cell["text"].encode())
        ranges.append((start,len(out)))
        previous=cell["row"]
    return bytes(out),ranges


def associate_ranges(source, output, cells, edits):
    """Rebase cell intervals through exact replacements, or abstain entirely."""
    cursor=out_cursor=0
    markers=[]
    for edit in edits:
        a,b=edit["source"]
        x,y=edit["output"]
        if not (cursor<=a<b<=len(source) and out_cursor<=x<y<=len(output)):
            return None
        if source[cursor:a]!=output[out_cursor:x]:
            return None
        if not any(start<=a<b<=end for start,end in cells):
            return None
        markers.append((b,(y-b)))
        cursor,out_cursor=b,y
    if source[cursor:]!=output[out_cursor:]:
        return None
    def rebase(i):
        d=0
        for end,deviation in markers:
            if end>i:break
            d=deviation
        return i+d
    return [output[rebase(a):rebase(b)].decode() for a,b in cells]
