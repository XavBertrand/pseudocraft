"""Draw M2B development precision–recall and character-coverage curves."""
import argparse
from pathlib import Path

from evaluate import load

PALETTE = {
    "m2": ("M2 labels", "#0658a1"),
    "english_descriptive": ("English descriptions", "#a34709"),
    "french_descriptive": ("French descriptions", "#7c36a1"),
    "name_place_only": ("Names and places only", "#15704a"),
}


def draw(report):
    svg = ['<svg xmlns="http://www.w3.org/2000/svg" width="990" height="494" viewBox="0 0 990 494" role="img" aria-labelledby="title desc">',
           '<title id="title">M2B development precision–recall and coverage curves</title>',
           '<desc id="desc">Four GLiNER prompts swept across confidence thresholds. Points mark the M2 reference and frozen candidate.</desc>',
           '<rect width="990" height="494" fill="white"/>',
           '<g font-family="sans-serif" font-size="14" fill="#1b2733">',
           '<text x="32" y="34" font-size="22" font-weight="bold">GLiNER on the M2B development set</text>',
           '<text x="32" y="57" fill="#425467">85 documents · 405 in-scope occurrences · uniform cutoff sweep from 0.10 to 0.975</text>']

    def panel(x, x_label, y_label, x_metric, y_metric):
        y, w, h = 102, 379, 264

        def xy(a, b):
            return x + w * a, y + h * (1 - b)

        for step in range(6):
            value = step / 5
            px, py = xy(value, value)
            svg.extend([
                f'<path d="M{px:.1f},{y}v{h} M{x},{py:.1f}h{w}" stroke="#dce4ec"/>',
                f'<text x="{px:.1f}" y="{y+h+21}" text-anchor="middle">{value:.0%}</text>',
                f'<text x="{x-8}" y="{py+5:.1f}" text-anchor="end">{value:.0%}</text>',
            ])
        svg.extend([
            f'<path d="M{x},{y}v{h}h{w}" stroke="#536575" fill="none"/>',
            f'<text x="{x+w/2}" y="{y+h+44}" text-anchor="middle">{x_label}</text>',
            f'<text x="{x}" y="{y-11}" font-weight="bold">{y_label}</text>',
        ])
        for name, (_, color) in PALETTE.items():
            rows = [r for r in report["curve"]
                    if r["config"]["prompt"] == name and r[y_metric] is not None]
            path = " ".join(f"{px:.2f},{py:.2f}"
                            for px, py in (xy(row[x_metric], row[y_metric]) for row in rows))
            svg.append(f'<polyline points="{path}" fill="none" stroke="{color}" stroke-width="2.5"/>')

        for ident, filled in (("baseline", False), ("selected", True)):
            item = report[ident]
            metrics = {**item["model_scope"], "threshold": item["config"]["threshold"]}
            px, py = xy(metrics[x_metric], metrics[y_metric])
            fill = "#1b2733" if filled else "white"
            svg.append(f'<circle cx="{px:.2f}" cy="{py:.2f}" r="5.5" fill="{fill}" stroke="#1b2733" stroke-width="2"/>')

    for row in report["curve"]:
        row["threshold"] = row["config"]["threshold"]
    panel(75, "Exact recall", "Exact precision", "recall", "precision")
    panel(558, "Uniform cutoff (0–1)", "Sensitive character coverage", "threshold", "coverage")
    for (label, color), x in zip(PALETTE.values(), (74, 250, 475, 691), strict=True):
        svg.extend([
            f'<path d="M{x},440h26" stroke="{color}" stroke-width="3"/>',
            f'<text x="{x+34}" y="445">{label}</text>',
        ])
    svg.extend([
        '<circle cx="83" cy="471" r="5.5" fill="white" stroke="#1b2733" stroke-width="2"/>',
        '<text x="99" y="476">M2 reference (0.55)</text>',
        '<circle cx="306" cy="471" r="5.5" fill="#1b2733" stroke="#1b2733" stroke-width="2"/>',
        '<text x="322" y="476">Frozen candidate (0.60 with category overrides)</text>',
        '</g></svg>',
    ])
    return "\n".join(svg) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("development_json", type=Path)
    parser.add_argument("output_svg", type=Path)
    args = parser.parse_args()
    args.output_svg.write_text(draw(load(args.development_json)), encoding="utf-8")
