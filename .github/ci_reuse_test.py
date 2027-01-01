import datetime as dt
import unittest

from ci_reuse import lookup


class Reuse(unittest.TestCase):
    def setUp(self):
        self.pr = dict(merge_commit_sha="merged", merged_at="today", base=dict(ref="main"),
                       head=dict(sha="tip", repo=dict(full_name="org/repo")))
        self.run = dict(id=7, event="pull_request", path=".github/workflows/ci.yml",
                        head_sha="tip", head_repository=dict(full_name="org/repo"),
                        created_at="2026-01-01T01:00:00Z", conclusion="success")
        self.step = dict(name="Run browser tests · tree", conclusion="success")
        self.job = dict(name="Browser interactions", conclusion="success", steps=[self.step])

    def check(self, event="push", branch="main", tree="tree"):
        def get(path):
            if path == "commits/main":
                return dict(sha="merged", commit=dict(tree=dict(sha="tree")))
            if path == "commits/merged/pulls":
                return [self.pr]
            if path.startswith("actions/workflows/ci.yml/runs?"):
                return dict(workflow_runs=[self.run])
            if path.startswith("actions/runs/7/jobs?"):
                return dict(jobs=[self.job])
            self.fail(path)
        now = dt.datetime(2026, 1, 1, 2, tzinfo=dt.timezone.utc)
        return lookup("org/repo", event, branch, "merged", tree, now, get)

    def test_merge_and_sync_use_only_the_original_run(self):
        self.assertIsNone(self.check("pull_request"))
        self.assertIsNone(self.check("workflow_dispatch"))
        self.assertEqual(self.check(), 7)
        self.assertEqual(self.check("pull_request", "dev"), 7)
        self.assertEqual(self.check("push", "dev"), 7)
        self.assertIsNone(self.check("pull_request", "dev", "conflict-resolution"))
        self.pr["base"]["ref"] = "dev"
        self.step["name"] = "Run browser tests · feature"
        self.assertEqual(self.check("push", "dev", "feature"), 7)

    def test_incomplete_or_mismatched_evidence(self):
        for obj, key, bad in [
            (self.job, "steps", []), (self.job, "conclusion", "skipped"),
            (self.step, "name", "Run browser tests · other"), (self.step, "conclusion", "skipped"),
            (self.run, "conclusion", "failure"), (self.run, "event", "push"),
            (self.run, "created_at", "2025-12-31T02:00:00Z"), (self.run, "head_sha", "old"),
            (self.pr, "merge_commit_sha", "other"), (self.pr, "merged_at", None),
            (self.pr["head"]["repo"], "full_name", "fork"), (self.pr["base"], "ref", "dev"),
        ]:
            with self.subTest(key=key, bad=bad):
                old, obj[key] = obj[key], bad
                self.assertIsNone(self.check())
                obj[key] = old


if __name__ == "__main__":
    unittest.main()
