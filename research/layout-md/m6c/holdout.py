#!/usr/bin/env python3
"""Independent, fictional M6C acceptance cases in top-left PDF points.

This file defines fixture geometry, not an inference algorithm. Truth was
hand-annotated before looking at reconstructor code.
"""
import json
from pathlib import Path


def strokes(x, y, omit=()):
    """Fixture drawing shorthand. Options name a single omitted divider segment."""
    return [
        [[y0, z], [y1, z]]
        for j, z in enumerate(y)
        for i, (y0, y1) in enumerate(zip(x, x[1:]))
        if ("h", j, i) not in omit
    ] + [
        [[z, x0], [z, x1]]
        for j, z in enumerate(x)
        for i, (x0, x1) in enumerate(zip(y, y[1:]))
        if ("v", j, i) not in omit
    ]


def cell(row, col, run_indices=(), *, rs=1, cs=1, state=None):
    return dict(row=row, col=col, row_span=rs, col_span=cs,
                run_indices=list(run_indices), state=state or ("elements" if run_indices else "empty"))


def table(bbox, rows, columns, cells):
    return dict(bbox=bbox, rows=rows, columns=columns, cells=cells)


def case(case_id, edges, runs, tables, fallback, *, coverage=True, **details):
    return dict(id=case_id, native_coverage_proved=coverage, strokes=edges,
                runs=runs, expected=dict(tables=tables, literal_run_indices=fallback), **details)


def cases():
    adjacent_edges = strokes([20, 75, 120], [20, 47, 83]) + strokes([148, 212, 260], [20, 47, 83])
    merged_edges = strokes([30, 106, 192, 264], [25, 55, 92, 130],
                           [("v", 1, 0), ("v", 2, 0), ("h", 2, 0)])
    # Almost complete divider; the two visible portions are positive evidence
    # of the intended division, not an intentionally merged pair of cells.
    ambiguous_edges = strokes([30, 132, 235], [20, 55, 90], [("v", 1, 1)])
    ambiguous_edges += [[[132, 55], [132, 62]], [[132, 77], [132, 90]]]
    rotation_runs = [
        [[42, 30, 85, 39], "Repère"], [[131, 30, 166, 39], "Écart"],
        [[39, 68, 61, 77], "Vïo"], [[129, 68, 179, 77], "−9,06"],
    ]
    rotation_edges = strokes([31, 119, 204], [21, 54, 91])
    def rotate_bbox(box):
        l,t,r,b = box
        return [140-b,l,140-t,r]
    def rotate_point(pt):
        x,y = pt
        return [140-y,x]
    return [
        case("adjacent_grids_same_y", adjacent_edges, [
            [[25, 22, 57, 32], "Lot"], [[83, 22, 103, 32], "Nb"],
            [[25, 63, 54, 74], "Q-IV"], [[82, 63, 104, 74], "71"],
            [[154, 22, 177, 32], "Code"], [[220, 22, 248, 32], "Total"],
            [[154, 56, 179, 68], "R-V"], [[219, 55, 253, 67], "−52,18"],
            [[19, 110, 67, 121], "Annexe fictive"],
        ], [
            table([20,20,120,83],2,2,[cell(0,0,[0]),cell(0,1,[1]),cell(1,0,[2]),cell(1,1,[3])]),
            table([148,20,260,83],2,2,[cell(0,0,[4]),cell(0,1,[5]),cell(1,0,[6]),cell(1,1,[7])]),
        ], [8]),
        case("proven_spans_multiline_empty", merged_edges, [
            [[45, 37, 83, 46], "Bilan synthétique"],
            [[36, 79, 81, 87], "Série É"],
            [[112, 63, 176, 72], "Îlot cuivre"], [[112, 77, 172, 86], "deuxième ligne"],
            [[213, 71, 248, 81], "-3\u202f019,47"],
            [[217, 101, 249, 112], "098,01"],
        ], [
            table([30,25,264,130],3,3,[
                cell(0,0,[0],cs=3),cell(1,0,[1],rs=2),cell(1,1,[2,3]),
                cell(1,2,[4]),cell(2,1),cell(2,2,[5]),
            ]),
        ], []),
        case("same_geometry_unverified_blank", strokes([21, 96, 188], [20, 59, 97]), [
            [[27, 35, 57, 44], "Indice"], [[99, 35, 156, 44], "Mesure"],
            [[26, 74, 61, 83], "Synth A"],
        ], [
            table([21,20,188,97],2,2,[
                cell(0,0,[0]),cell(0,1,[1]),cell(1,0,[2]),cell(1,1,state="unknown"),
            ]),
        ], [], coverage=False, conservative_full_abstention_allowed=True),
        case("interrupted_divider_is_not_merge", ambiguous_edges, [
            [[37, 34, 95, 43], "Composant"], [[143, 34, 223, 43], "Montant"],
            [[38, 67, 89, 77], "Azur fictif"], [[142, 67, 185, 77], "92,31"],
        ], [], [0,1,2,3], printed_truth="Complete divider intended, but erased in a section."),
        case("complete_number_crosses_boundary", strokes([20, 114, 226], [20, 55, 94]), [
            [[33, 38, 68, 47], "Unité"], [[123, 38, 152, 47], "Total"],
            [[99, 68, 145, 78], "-2103,80"],
        ], [], [0,1,2], printed_truth="The complete numeric run straddles the divider; no safe cell claim."),
        case("native_form_short_prose_aligned", [
            [[21, 28],[205,28]], [[21,118],[205,118]],
        ], [
            [[23, 35, 78, 44], "Origine"], [[120, 35, 172, 44], "Édition"],
            [[23, 49, 64, 58], "Simu 37"], [[120, 49, 173, 58], "Test 06"],
            [[23, 75, 64, 84], "Message court."], [[120, 75, 171, 84], "Autre avis."],
            [[23, 94, 64, 103], "Note annexe."], [[120, 94, 175, 103], "Rien de plus."],
        ], [], list(range(8))),
        case("quarter_turn_display_normalized", rotation_edges, rotation_runs, [
            table([31,21,204,91],2,2,[
                cell(0,0,[0]),cell(0,1,[1]),cell(1,0,[2]),cell(1,1,[3]),
            ]),
        ], [], normalized_frame=[230,140], unnormalized_fixture=dict(
            frame=[140,230], clockwise_rotation=90,
            strokes=[[rotate_point(a),rotate_point(b)] for a,b in rotation_edges],
            runs=[[rotate_bbox(coords), text] for coords,text in rotation_runs],
            note="Input is already in one displayed frame; test original-to-displayed mapping separately if API exposes it.",
        )),
    ]


if __name__ == "__main__":
    path = Path(__file__).with_name("holdout.json")
    path.write_text(json.dumps(cases(),ensure_ascii=False,indent=2)+"\n", encoding="utf-8")
