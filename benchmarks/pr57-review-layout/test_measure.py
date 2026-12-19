from pathlib import Path
import struct
from unittest.mock import patch
import unittest
from measure import verify_geometry, ratio_summary, summarize_scroll

def sample(ids, tokens, w=1920, h=1080):
    area=w*h
    return {'geometry':{'viewport_client_css':[w,h],'window_inner_css':[w,h],
      'window_outer_css':[w+20,h+30],'screen_js_logical_css':[1920,1080],'device_pixel_ratio':1.25},
      'visible_area_css_px2':{'source_content':area//2,'candidate_content':area-area//2},
      'estimator':{'ambiguous_source_candidate_samples':0,'missing':[]},
      'contexts':[{'id':k,'total_tokens':4,'visible_tokens':tokens[i]} for i,k in enumerate(ids)]}

class Verify(unittest.TestCase):
    def test_not_physical_claim_without_probe(self):
        fake=b'\x89PNG\r\n\x1a\n'+b'\x00\x00\x00\rIHDR'+struct.pack('>II',2400,1350)
        with patch.object(Path,'read_bytes',return_value=fake):
            p=Path('receipt.png')
            got=verify_geometry(sample([],[]),p,'full_hd',requested_space='physical_display_px')
            self.assertEqual(got['attainment'],'target_not_verified')
            self.assertEqual(got['png_bitmap_px'],[2400,1350])
            self.assertIsNone(got['physical_display_px'])
            self.assertEqual(verify_geometry(sample([],[]),p,'full_hd')['attainment'],'target_verified')

    def test_disjoint_partition(self):
        s=sample([],[])
        self.assertEqual(ratio_summary(s),dict(source_content=.5,candidate_content=.5))
        s['estimator']['ambiguous_source_candidate_samples']=1
        with self.assertRaises(ValueError):ratio_summary(s)

    def test_scroll_reversals_context_union_and_outside(self):
        a,b=sample(['a','b'],[[0,1],[0,1,2,3]]),sample(['a','b'],[[2,3],[]])
        moves=[{'requested_y_css_px':120,'effective_by_region_css_px':{'candidate':30,'window':0}},
               {'requested_y_css_px':120,'effective_by_region_css_px':{'candidate':0,'window':0}},
               {'requested_y_css_px':-120,'effective_by_region_css_px':{'candidate':-12,'window':-17}}]
        r=summarize_scroll(moves,[a,b],expected_candidate_contexts=2)
        self.assertEqual(r['direction_reversals'],1)
        self.assertEqual(r['no_effect_wheels'],1)
        self.assertEqual(r['effective_scroll_by_region']['window']['up_css_px'],17)
        self.assertEqual(r['distinct_contexts_all_tokens_exposed_over_path'],2)
        self.assertEqual(r['distinct_contexts_all_tokens_exposed_single_sample'],1)
        self.assertEqual(r['outside_candidate_not_counted_as_read'],88)

    def test_never_use_45_as_denominator_for_90(self):
        with self.assertRaises(ValueError):
            summarize_scroll([], [sample(['a'],[[0,1]])])

if __name__=='__main__':unittest.main()
