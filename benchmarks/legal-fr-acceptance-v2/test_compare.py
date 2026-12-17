import unittest

from compare import add_identity_evidence, pair_counts


def pair(same=1, correct=1, split=0):
    return dict(pairs=same, same_gold=same, distinct_gold=0, correct_same=correct,
                correct_distinct=0, false_merge=0, false_split=split,
                unobserved_same=same-correct-split, unobserved_distinct=0)


class Consistency(unittest.TestCase):
    def row(self, cross):
        ref = dict(known_mentions=2, ambiguous_mentions=0, distinct_known_identities=1,
                   person_identities=1, organization_identities=0)
        return [{"id": "ACC-02", "completed": True, "exported": True, "restored_exact": True,
                 "identity_reference": ref,
                 "owner_consistency": {"all": cross, "cross_form": cross, "different_graphy": cross}}], {"ACC-02": ref}

    def test_correct_different_forms(self):
        arm = {"failures": []}
        add_identity_evidence(arm, *self.row(pair()))
        self.assertTrue(arm["all_checks_pass"])

    def test_no_observations_do_not_imply_coherence(self):
        arm = {"failures": []}
        add_identity_evidence(arm, *self.row(pair(correct=0)))
        self.assertFalse(arm["all_checks_pass"])
        self.assertIn("no observable", arm["failures"][0])

    def test_confirmed_split_is_blocking(self):
        arm = {"failures": []}
        add_identity_evidence(arm, *self.row(pair(correct=0, split=1)))
        self.assertFalse(arm["all_checks_pass"])

    def test_incomplete_pair_partition_rejected(self):
        broken = pair()
        broken["unobserved_same"] = 1
        with self.assertRaises(ValueError):
            pair_counts(broken)
