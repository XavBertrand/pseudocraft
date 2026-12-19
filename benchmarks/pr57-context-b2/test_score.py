import copy
import unittest
import score

def row(a,b,category="person",**extra):
    return {"start":a,"end":b,"category":category,**extra}

class FactorialTests(unittest.TestCase):
    def setUp(self):
        self.raw=b"AB/CD/EF/GH"
        self.nominal=[row(0,2),row(3,5),row(6,8)]
        self.reference=[row(9,11,"employee_id")]
        self.all_rows=self.nominal+self.reference
        self.gold=[dict(r,status="sensitive",critical=True,identity="p0" if i<2 else "p1")
                    for i,r in enumerate(self.nominal)]
        self.gold += [dict(self.reference[0],status="preserve",critical=False)]
        self.arms={name:{"pending":copy.deepcopy(self.all_rows),"export":{"verdict":"not_exercised"}}
                   for name in score.ARMS}
    def run_score(self):
        return score.score_document(self.raw,self.gold,self.arms,2)

    def test_group_one_wrong_member_contaminates_entire_group(self):
        self.arms["A"]["groups"]=[{"members":self.nominal}]
        a=self.run_score()["A"]
        self.assertEqual(a["group_quality"],{"contaminated":1})
        self.assertEqual(a["candidate_pair_quality"]["correct"],1)
        self.assertEqual(a["candidate_pair_quality"]["incorrect"],2)
        self.assertEqual(a["pure_group_action_savings_counterfactual"],0)
        self.assertIsNone(a["ui_actions_measured"])

    def test_group_savings_and_b_confirmation_not_rust_rows(self):
        self.arms["A+B"]["groups"]=[{"members":self.nominal[:2]}]
        self.arms["A+B"]["preserve"]=self.reference
        a=self.run_score()["A+B"]
        self.assertEqual(a["pure_group_action_savings_counterfactual"],1)
        self.assertEqual(a["rust_mandatory_rows"],4)
        self.assertEqual(a["rust_row_delta"],0)
        self.assertEqual(a["actions_remaining_counterfactual"],3)
        self.assertEqual(a["preserve_proposal_quality"],{"explicit_preserve":1})

    def test_deduplicates_between_groups_by_failing_closed(self):
        self.arms["A"]["groups"]=[{"members":self.nominal[:2]},{"members":self.nominal[1:]}]
        with self.assertRaisesRegex(ValueError,"repeated"):
            self.run_score()

    def test_unknown_owner_does_not_make_group_pure(self):
        self.gold[1].pop("identity")
        self.arms["A"]["groups"]=[{"members":self.nominal[:2]}]
        self.assertEqual(self.run_score()["A"]["group_quality"],{"unscored":1})

    def test_preservation_proposal_is_not_a_waiver(self):
        self.arms["B"]["preserve"]=[self.nominal[0]]
        v=self.run_score()["B"]
        self.assertEqual(v["preserve_proposal_quality"],{"sensitive_intersection":1})
        self.assertEqual(v["rust_row_delta"],0)
        self.arms["B"]["pending"]=self.all_rows[1:]
        self.assertTrue(self.run_score()["B"]["hard_failure_observed"])

    def test_arguable_export_with_critical_loss_stays_red(self):
        self.arms["B"]["export"]={"verdict":"exported","protected_ranges":self.nominal[:2],
                                   "restored_exact":True}
        self.assertTrue(self.run_score()["B"]["hard_failure_observed"])

if __name__ == "__main__":
    unittest.main()
