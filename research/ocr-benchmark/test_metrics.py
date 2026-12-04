import unittest
from bench import distance, score, known
class Metrics(unittest.TestCase):
    def test_distance(self):
        self.assertEqual(distance('Éléonore','Eleonore'),2)
        self.assertEqual(distance('été',''),3)
        self.assertEqual(distance(['one','two'],['two','one']),2)
    def test_boundaries_and_spaces(self):
        self.assertTrue(known('Éléonore Démo','E\u0301le\u0301onore\n Démo!'))
        self.assertFalse(known('TEST-01','TEST-010'))
        self.assertFalse(known('Éléonore Démo','Eleonore Demo'))
    def test_field_order_and_row_are_independent(self):
        truth={'lines':['Éloïse','Adresse','TEST-01'],'fields':['Éloïse','Adresse','TEST-01'],
               'order':['Éloïse','Adresse','TEST-01'],'cells':[['Éloïse','Adresse','TEST-01']]}
        good=score(truth,'Éloïse Adresse TEST-01')
        split=score(truth,'Adresse\nÉloïse\nTEST-01')
        self.assertEqual(good['fields_exact'],split['fields_exact'])
        self.assertEqual(good['rows_colocated'],1)
        self.assertEqual(split['rows_colocated'],0)
        self.assertLess(split['order_pairs_ok'],good['order_pairs_ok'])
