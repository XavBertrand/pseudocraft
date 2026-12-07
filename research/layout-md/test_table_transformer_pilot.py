import unittest

from table_transformer_pilot import (
    bounds, groups_from_rectangles, independent_regions, qualify,
)


def grid(x, y, rows=3, cols=2):
    return [[x+22*c, y+14*r, x+22*(c+1), y+14*(r+1)]
            for r in range(rows) for c in range(cols)]


class TablePilotTest(unittest.TestCase):
    def test_three_islands_ignore_a_combined_detection_and_keep_neighbors(self):
        evidence = grid(10, 10) + grid(65, 10) + grid(10, 68)
        islands = groups_from_rectangles(evidence)
        self.assertEqual(len(islands), 3)
        detections = [[8, 8, 112, 55], [8, 65, 55, 113]]
        regions = independent_regions(detections, islands)
        self.assertEqual([len(cells) for _, cells in regions], [6, 6, 6])
        self.assertEqual(regions[0][0], bounds(islands[0][1]))
        self.assertEqual(regions[1][0], bounds(islands[1][1]))

    def test_overlapping_islands_are_not_independent(self):
        a, b, c = grid(10, 10), grid(20, 20), grid(100, 10)
        islands = [(bounds(g), g) for g in (a, b, c)]
        self.assertEqual(independent_regions([], islands), [(bounds(c), c)])

    def test_empty_row_is_structural_and_extra_blank_is_not_a_cell(self):
        evidence = grid(10, 10)
        cells = [((i//2, i%2, 1, 1), b) for i, b in enumerate(evidence)]
        # No text at all was provided, including in the middle row.
        outside = ((3, 0, 1, 1), [10, 60, 32, 74])
        self.assertEqual(qualify([*cells, outside], evidence, lambda _: True),
                         tuple(k for k, _ in cells))
        self.assertIsNone(qualify([*cells, outside], evidence, lambda _: False))
        self.assertIsNone(qualify(cells[:2] + cells[4:], evidence, lambda _: True))

    def test_collision_does_not_get_an_arbitrary_owner(self):
        evidence = grid(10, 10)
        cells = [((i//2, i%2, 1, 1), b) for i, b in enumerate(evidence)]
        duplicate = ((3, 0, 1, 1), evidence[0])
        self.assertIsNone(qualify([*cells, duplicate], evidence, lambda _: True))

    def test_prose_and_decorations_are_not_table_proof(self):
        evidence = [[10, 10, 190, 30], [10, 40, 190, 60], [10, 70, 190, 90]]
        islands = groups_from_rectangles(evidence)
        self.assertEqual(islands, [])
        self.assertEqual(independent_regions([[10, 10, 190, 90]], islands), [])


if __name__ == "__main__":
    unittest.main()
