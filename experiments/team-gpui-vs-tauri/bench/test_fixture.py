"""Smoke test the local PTY fixture with 100 actual child processes."""
import time
import unittest

from fixture import Fixture

class FixtureTest(unittest.TestCase):
    def test_100_active_ptys_and_targeted_echo(self):
        import os
        f=Fixture(100,5,"/dev/null")
        try:
            self.assertEqual(100,sum(p.poll() is None for _,p in f.pairs))
            after=f.feed(0)["seq"]
            os.write(f.pairs[42][0],b"synthetic-probe-42")
            deadline=time.monotonic()+4
            found=False
            seen=set()
            while time.monotonic()<deadline and (len(seen)<100 or not found):
                feed=f.feed(after)
                self.assertEqual(0,feed["lost"])
                after=feed["seq"]
                for row in feed["rows"]:
                    if "src/task_" in row["text"]:
                        seen.add(row["id"])
                    if "synthetic-probe-42" in row["text"]:
                        self.assertEqual(42,row["id"])
                        found=True
                time.sleep(.03)
            self.assertEqual(set(range(100)),seen)
            self.assertTrue(found)
        finally:
            f.close()
        self.assertTrue(all(p.poll() is not None for _,p in f.pairs))

if __name__=="__main__":
    unittest.main()
