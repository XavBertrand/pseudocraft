import json
from pathlib import Path
import tempfile
import unittest

from bench import norm, score, transform
from corpus import generate
from geometry import Word, assign, grid_tables, pdf_words, pdfium, vector_segments
from markdown import associate_ranges, canonical_cells, dump_table, emit, fenced_literal


class GeometryTests(unittest.TestCase):
    def test_partial_divider_is_not_a_merge(self):
        h=[(y,0,60) for y in (0,25,50)]
        v=[(x,0,50) for x in (0,60)] + [(30,0,37)]
        self.assertEqual(grid_tables(h,v,"test"),([],["partial_divider"]))

    def test_merged_cells_come_from_bounded_geometry(self):
        h=[(y,0,60) for y in (0,25,50)]
        v=[(x,0,50) for x in (0,60)] + [(30,25,50)]
        grids,warnings=grid_tables(h,v,"test")
        self.assertFalse(warnings)
        self.assertEqual([(c["row"],c["col"],c["rowspan"],c["colspan"]) for c in grids[0]["cells"]],
                         [(0,0,1,2),(1,0,1,1),(1,1,1,1)])
        word=Word("couvre deux cellules", (19,30,41,40),"test")
        orphaned,count=assign([word],grids)
        self.assertEqual(orphaned,[word])
        self.assertEqual(count,1)

    def test_negative_and_wrong_cell_are_separate(self):
        table=dict(bbox=[0,0,10,10],cells=[
            dict(row=0,col=i,rowspan=1,colspan=1,bbox=[i*5,0,(i+1)*5,10],text=value)
            for i,value in enumerate(("15,70","20,40"))
        ])
        swapped={**table,"cells":[{**c,"text":table["cells"][1-i]["text"]} for i,c in enumerate(table["cells"])]}
        metrics=score([table],[swapped],"15,70 20,40")
        self.assertEqual(metrics["grid_exact"],1)
        self.assertEqual(metrics["numeric_cell"],0)
        self.assertEqual(metrics["words_retained"],2)
        self.assertEqual(score([], [table], "")["false_tables"],1)

    def test_rotated_bounds(self):
        for x,y in zip(transform((.1,.2,.3,.4),90),(.2,.7,.4,.9)):
            self.assertAlmostEqual(x,y)

    def test_fixture_native_amounts_keep_punctuation(self):
        with tempfile.TemporaryDirectory() as d:
            root=Path(d)
            manifest=generate(root)
            doc=next(d for d in manifest if d["id"]=="native_invoice_ruled")
            with pdfium.PdfDocument(root/doc["file"]) as pdf:
                p=pdf[0]
                tables,_=grid_tables(*vector_segments(p),"test")
                assign(pdf_words(p),tables)
            values={norm(c["text"]) for t in tables for c in t["cells"]}
            self.assertIn("719,27 EUR",values)


class MarkdownTests(unittest.TestCase):
    def test_escape_and_fallback(self):
        cell=dict(row=0,col=0,rowspan=1,colspan=2,text="<img> | M\nN")
        md=dump_table({"cells":[cell]})
        self.assertIn(r"&lt;img&gt; \| M<br>N",md)
        self.assertIn("fusion",md)
        self.assertTrue(fenced_literal("foo```bar").startswith("````\n"))
        self.assertIn("structure à vérifier",emit([], "Reste", ["alignement"]))

    def test_exact_utf8_mapping_and_cross_cell_rejection(self):
        src,cells=canonical_cells([dict(row=0,col=0,text="Équipe"),dict(row=0,col=1,text="42,15")])
        dst="Alias-fictif\t42,15".encode()
        end=len("Équipe".encode())
        self.assertEqual(associate_ranges(src,dst,cells,[dict(source=[0,end],output=[0,12])]),["Alias-fictif","42,15"])
        self.assertIsNone(associate_ranges(src,b"X",cells,[dict(source=[0,len(src)],output=[0,1])]))
        self.assertIsNone(associate_ranges(src,b"Alias-fictif\t43,15",cells,[dict(source=[0,end],output=[0,12])]))


if __name__=="__main__":
    unittest.main()
