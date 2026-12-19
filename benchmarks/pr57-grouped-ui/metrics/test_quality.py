import unittest
from quality import compare_actual, verify_restore,sha
S="Êve — Êve — autre €.".encode()
p1=S.index("Êve".encode());p2=S.index("Êve".encode(),p1+1)
money=S.index("€".encode())
D={"source_sha256":sha(S), "annotations":[
  {"start":p1,"end":p1+4,"text":"Êve","decision":"protect","holder":"a"},
  {"start":p2,"end":p2+4,"text":"Êve","decision":"protect","holder":"b"},
  {"start":money,"end":money+3,"text":"€","decision":"preserve"}]}
def replacements(owners=["u","v"]):
    return [dict(start=p,end=p+4,replacement=repl,owner=o) for p,repl,o in zip([p1,p2],["Aa","Bb"],owners)]
class Check(unittest.TestCase):
    def test_exact_bytes_and_distinct_homonyms(self):
        actual="Aa — Bb — autre €.".encode()
        self.assertEqual(compare_actual(S,actual,D,replacements())["identities"],2)
        self.assertEqual(verify_restore(S,S,10,20),sha(S))
    def test_false_merge(self):
        with self.assertRaisesRegex(ValueError,"False merge"):
            compare_actual(S,"Aa — Bb — autre €.".encode(),D,replacements(["u","u"]))
    def test_actual_export_mismatch(self):
        with self.assertRaisesRegex(ValueError,"actual export bytes"):
            compare_actual(S,S,D,replacements())
    def test_vacuous(self):
        r=replacements()
        r[0]["replacement"]="Êve"
        with self.assertRaisesRegex(ValueError,"Vacuous"):
            compare_actual(S,"Êve — Bb — autre €.".encode(),D,r)
if __name__=="__main__":
    unittest.main()
