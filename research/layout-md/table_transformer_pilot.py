"""Offline geometry experiment. Reads a raster plus independent painted boxes.

The boxes input is synthetic or locally measured evidence, NOT a production
LPAC certificate. No OCR, PDF parser, network lookup, or text export.
"""
import argparse
from collections import Counter
import hashlib
import importlib.util
import json
import math
import os
from pathlib import Path
import time

MAX_TABLES = 16
MAX_EVIDENCE = 512
MAX_IMAGE_PIXELS = 6_000_000
MODEL_HASHES = {
    "det": "8f1aa73170102c038d40155e2734b343bf07e0fe12594228a8590943b01dccf7",
    "structure": "9df416575a3a36ebd0129342d4f597f14d6e5170268f3d52d28584ab4466a501",
}
POSTPROCESS_SHA = "a7b3bdf0b0f9ea4b2ccd04bb0acca4bb05b1809d120edf556526a6d976d027db"


def measured(box):
    return len(box) == 4 and all(math.isfinite(x) for x in box) and box[0] < box[2] and box[1] < box[3]


def area(a):
    return max(0, a[2] - a[0]) * max(0, a[3] - a[1])


def intersection(a, b):
    return [max(a[0], b[0]), max(a[1], b[1]), min(a[2], b[2]), min(a[3], b[3])]


def iou(a, b):
    shared = area(intersection(a, b))
    return shared / (area(a) + area(b) - shared) if shared else 0.


def bounds(boxes):
    return [min(b[0] for b in boxes), min(b[1] for b in boxes),
            max(b[2] for b in boxes), max(b[3] for b in boxes)]


def groups_from_rectangles(outlines, epsilon=2.):
    """Separate edge-sharing islands; diagonal touch is not connectivity."""
    if len(outlines) > MAX_EVIDENCE:
        return []
    if any(not measured(a) for a in outlines):
        return []
    parent = list(range(len(outlines)))

    def find(i):
        while parent[i] != i:
            parent[i] = parent[parent[i]]
            i = parent[i]
        return i

    for i, a in enumerate(outlines):
        for j, b in enumerate(outlines[:i]):
            vertical = min(a[3], b[3]) - max(a[1], b[1])
            horizontal = min(a[2], b[2]) - max(a[0], b[0])
            share_x = (min(abs(a[0]-b[2]), abs(a[2]-b[0])) <= epsilon
                       and vertical >= .7 * min(a[3]-a[1], b[3]-b[1]))
            share_y = (min(abs(a[1]-b[3]), abs(a[3]-b[1])) <= epsilon
                       and horizontal >= .7 * min(a[2]-a[0], b[2]-b[0]))
            if share_x or share_y:
                parent[find(j)] = find(i)

    islands = {}
    for i, a in enumerate(outlines):
        islands.setdefault(find(i), []).append(a)
    results = []
    for group in islands.values():
        if len(group) < 6:
            continue
        x = Counter(round(a[0]/epsilon) for a in group)
        y = Counter(round(a[1]/epsilon) for a in group)
        if sum(v >= 2 for v in x.values()) < 2 or sum(v >= 2 for v in y.values()) < 3:
            continue
        box = bounds(group)
        if sum(map(area, group)) / area(box) < .80:
            continue
        if any(area(intersection(a, b)) > .02 * min(area(a), area(b))
               for i, a in enumerate(group) for b in group[:i]):
            continue
        results.append((box, group))
    return sorted(results, key=lambda a: (a[0][1], a[0][0]))


def independent_regions(detections, islands):
    """A combined detection cannot annex two independent contour groups."""
    if len(detections) + len(islands) > 2 * MAX_TABLES or len(islands) > MAX_TABLES:
        return []
    # Contour islands with overlapping extents are not independent.
    # Reject only the competing islands and retain every disjoint region.
    original = islands
    islands = [(box, outlines) for i, (box, outlines) in enumerate(original)
               if all(i == j or not area(intersection(box, other))
                      for j, (other, _) in enumerate(original))]
    linked = [[] for _ in islands]
    for det in detections:
        neighbours = [i for i, (box, _) in enumerate(islands)
                      if area(intersection(det, box)) >= .5 * area(box)]
        if len(neighbours) == 1:
            linked[neighbours[0]].append(det)
    result = []
    for (box, outlines), proposals in zip(islands, linked):
        exact = [p for p in proposals if iou(p, box) >= .65]
        # With one independently attested island, vector bounds are a better
        # crop than a combined/ambiguous detector proposal.
        crop = exact[0] if len(exact) == 1 and area(intersection(exact[0], box)) >= .98 * area(box) else box
        result.append((crop, outlines))
    return result


def qualify(cells, evidence, is_blank_outside):
    """Return logical keys if every physical rectangle has one unique owner.

    Blank bordered cells must match just like written cells. Unsupported
    proposals can be excluded only outside the whole painted group and in
    a region with no detected ink; ambiguity never changes the transcript.
    """
    claims = {}
    occupied = set()
    for key, box in cells:
        r, c, rs, cs = key
        if not measured(box) or not (0 <= r < 32 and 0 <= c < 16
                                     and 0 < rs <= 32-r and 0 < cs <= 16-c):
            return None
        match = [i for i, proof in enumerate(evidence) if iou(box, proof) >= .45]
        if len(match) != 1:
            if (not match
                    and sum(area(intersection(box, proof)) for proof in evidence) <= .01 * area(box)
                    and is_blank_outside(box)):
                continue
            return None
        slots = {(y, x) for y in range(r, r+rs) for x in range(c, c+cs)}
        if match[0] in claims or slots & occupied:
            return None
        claims[match[0]] = key
        occupied |= slots
    return tuple(claims[i] for i in range(len(evidence))) if len(claims) == len(evidence) else None


class LocalModels:
    def __init__(self, models, reference):
        os.environ["HF_HUB_OFFLINE"] = "1"
        os.environ["TRANSFORMERS_OFFLINE"] = "1"
        import torch
        import numpy as np
        from transformers import TableTransformerForObjectDetection
        self.torch, self.np = torch, np
        torch.set_num_threads(2)
        torch.set_num_interop_threads(1)
        self.models = {}
        for role, expected in MODEL_HASHES.items():
            path = models / role
            with (path / "model.safetensors").open("rb") as file:
                if hashlib.file_digest(file, "sha256").hexdigest() != expected:
                    raise ValueError(f"{role}: wrong model SHA-256")
            self.models[role] = TableTransformerForObjectDetection.from_pretrained(
                path, local_files_only=True, use_pretrained_backbone=False).eval()
        if hashlib.sha256(reference.read_bytes()).hexdigest() != POSTPROCESS_SHA:
            raise ValueError("wrong reference postprocessing SHA-256")
        spec = importlib.util.spec_from_file_location("reference_postprocess", reference)
        self.ref = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.ref)

    def objects(self, image, mode):
        from PIL import Image
        np, torch = self.np, self.torch
        width, height = image.size
        target = 800 if mode == "det" else 1200
        ratio = target / max(width, height)
        fitted = tuple(max(1, round(d * ratio)) for d in image.size)
        rgb = np.asarray(image.convert("RGB").resize(fitted, Image.Resampling.BILINEAR),
                         dtype=np.float32) / 255
        data = (rgb - np.array([.485, .456, .406], dtype=np.float32)) / np.array(
            [.229, .224, .225], dtype=np.float32)
        model = self.models[mode]
        with torch.inference_mode():
            output = model(pixel_values=torch.from_numpy(data.transpose(2, 0, 1).copy())[None])
            scores, labels = output.logits.softmax(-1)[0].max(-1)
        objects = []
        for confidence, label, (x, y, w, h) in zip(
                scores.tolist(), labels.tolist(), output.pred_boxes[0].tolist()):
            if confidence < .5 or label not in model.config.id2label:
                continue
            box = [(x-w/2)*width, (y-h/2)*height, (x+w/2)*width, (y+h/2)*height]
            if measured(box):
                objects.append(dict(label=label, score=confidence, page_num=0, bbox=box))
        return objects, model.config.id2label

    def detect(self, image):
        objects, labels = self.objects(image, "det")
        return [obj["bbox"] for obj in objects if labels[obj["label"]] == "table"]

    def cells(self, image, crop):
        l, t, _, _ = crop
        objects, labels = self.objects(image.crop(crop), "structure")
        tables = [o for o in objects if labels[o["label"]] == "table"]
        if len(tables) != 1:
            return []
        table = tables[0]
        selected = [o for o in objects if self.ref.iob(o["bbox"], table["bbox"]) >= .5]
        try:
            # Empty row/column must not disappear because text was not read.
            _, cells, _ = self.ref.objects_to_cells(
                table, selected, [], labels, {name: .5 for name in labels.values()})
        except (ValueError, ZeroDivisionError, IndexError):
            return []
        result = []
        for c in cells:
            x, y, r, b = c["bbox"]
            rids, cids = sorted(c["row_nums"]), sorted(c["column_nums"])
            if (not rids or not cids
                    or rids != list(range(rids[0], rids[-1]+1))
                    or cids != list(range(cids[0], cids[-1]+1))):
                return []
            result.append(((rids[0], cids[0], len(rids), len(cids)), [x+l, y+t, r+l, b+t]))
        return result


def analyze(image, outlines, models):
    started = time.perf_counter()
    width, height = image.size
    if width*height > MAX_IMAGE_PIXELS or len(outlines) > MAX_EVIDENCE:
        return {"status": "budget"}
    detections = models.detect(image)
    islands = groups_from_rectangles(outlines)
    regions = independent_regions(detections, islands)
    if not regions:
        return {"status": "noEvidence", "detections": len(detections), "accepted": 0}

    def blank(a):
        l, t, r, b = a
        if not (0 <= l < r <= width and 0 <= t < b <= height):
            return False
        # Conservative raster check: even a faint foreground pixel blocks
        # this discard. The full image and input text are never modified.
        box = (math.floor(l), math.floor(t), math.ceil(r), math.ceil(b))
        return image.crop(box).convert("L").getextrema()[0] >= 240

    accepted = []
    details = []
    for box, proof in regions:
        l, t, r, b = box
        variants = []
        for margin in (.015, .04):
            m = margin * min(r-l, b-t)
            crop = (max(0, math.floor(l-m)), max(0, math.floor(t-m)),
                    min(width, math.ceil(r+m)), min(height, math.ceil(b+m)))
            variants.append(qualify(models.cells(image, crop), proof, blank))
        agreed = variants[0] is not None and variants[0] == variants[1]
        if agreed:
            accepted.append(len(variants[0]))
        details.append({"evidencedCells": len(proof), "verifiedMargins": sum(v is not None for v in variants),
                        "agreed": agreed})
    return {"status": "reviewOnly", "detections": len(detections), "candidates": len(regions),
            "accepted": len(accepted), "cellsPerTable": accepted, "details": details,
            "elapsedMs": round((time.perf_counter()-started)*1000)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--rectangles", type=Path, required=True)
    parser.add_argument("--models", type=Path, required=True)
    parser.add_argument("--reference", type=Path, required=True)
    args = parser.parse_args()
    from PIL import Image
    if args.rectangles.stat().st_size > 64*1024:
        raise ValueError("rectangle evidence budget")
    evidence = json.loads(args.rectangles.read_text())
    with Image.open(args.image) as image:
        if image.width*image.height > MAX_IMAGE_PIXELS:
            raise ValueError("image budget")
        limits = [image.width, image.height, image.width, image.height]
        if (not isinstance(evidence, list) or len(evidence) > MAX_EVIDENCE
                or any(not measured(b) or any(x < 0 or x > m for x, m in zip(b, limits))
                       for b in evidence)):
            raise ValueError("rectangle evidence outside the display frame")
        print(json.dumps(analyze(image, evidence, LocalModels(args.models, args.reference))))


if __name__ == "__main__":
    main()
