"""The early build path must never promote an unverified Core to the updater."""

import hashlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import core_artifact as core


TAG = "v1.2.3"
SHA = "a" * 40
ASSET = core.ASSETS["x86_64-pc-windows-msvc"]
DATA = b"sample binary"
HASH = hashlib.sha256(DATA).hexdigest()


class CoreArtifactTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.directory = Path(temp.name)
        self.run = dict(id=23, event="push", path=".github/workflows/release.yml",
                        head_branch=TAG, head_sha=SHA, head_repository=dict(full_name=core.REPO),
                        conclusion=None)
        self.item = dict(id=10, name=ASSET.removesuffix(".exe"), expired=False,
                         workflow_run=dict(id=23, head_sha=SHA))

    def test_lock_requires_a_unique_official_tag_and_full_revision(self):
        lock = ('[[package]]\nname = "tw-api"\nversion = "1.2.3"\n'
                f'source = "git+https://github.com/{core.REPO}.git?tag={TAG}#{SHA}"\n')
        self.assertEqual(core.pin(lock), (TAG, SHA))
        for other in [lock * 2, lock.replace("tag=", "rev="), lock.replace(SHA, SHA[:8]),
                      lock.replace(core.REPO, "other/Core")]:
            self.assertRaises(ValueError, core.pin, other)

    def test_annotated_tag_must_still_point_to_lock(self):
        ref = {"object": {"type": "tag", "sha": "tag-object"}}
        commit = {"object": {"type": "commit", "sha": SHA}}
        with patch.object(core, "api", side_effect=[ref, commit, commit]):
            core.check_tag(TAG, SHA)
            self.assertRaises(ValueError, core.check_tag, TAG, "b" * 40)

    def candidate(self):
        with patch.object(core, "api", side_effect=[{"workflow_runs": [self.run]},
                                                   {"artifacts": [self.item]}]):
            return core.candidate(TAG, SHA, ASSET)

    def test_only_official_run_and_its_own_artifact(self):
        self.assertEqual(self.candidate(), self.item)
        for obj, field, value in [
            (self.run, "event", "workflow_dispatch"), (self.run, "head_branch", "main"),
            (self.run, "head_sha", "other"), (self.run, "path", "other.yml"),
            (self.run["head_repository"], "full_name", "other/repo"),
            (self.item, "expired", True), (self.item, "name", "other"),
            (self.item["workflow_run"], "id", 99), (self.item["workflow_run"], "head_sha", "other"),
        ]:
            with self.subTest(field=field):
                old, obj[field] = obj[field], value
                self.assertIsNone(self.candidate())
                obj[field] = old
        self.run["conclusion"] = "failure"
        self.assertRaises(ValueError, self.candidate)

    def test_both_archive_and_payload_must_match(self):
        archive = self.directory / "input.zip"
        for checksum in [HASH, "b" * 64]:
            with zipfile.ZipFile(archive, "w") as z:
                z.writestr(ASSET, DATA)
                z.writestr(ASSET + ".sha256", f"{checksum}  {ASSET}\n")
                z.writestr("unrelated", "not extracted")
            digest = "sha256:" + hashlib.sha256(archive.read_bytes()).hexdigest()
            self.assertRaises(ValueError, core.unpack, archive, "wrong", ASSET, self.directory)
            if checksum == HASH:
                core.unpack(archive, digest, ASSET, self.directory)
                self.assertEqual((self.directory / "twcore").read_bytes(), DATA)
                self.assertFalse((self.directory / "unrelated").exists())
            else:
                self.assertRaises(ValueError, core.unpack, archive, digest, ASSET, self.directory)

    def test_published_build_needs_no_actions_access(self):
        with patch.object(core, "published", return_value={ASSET: HASH, ASSET + ".sha256": "x"}), \
                patch.object(core, "candidate") as search:
            self.assertTrue(core.stage(TAG, SHA, ASSET, self.directory))
            search.assert_not_called()
            self.assertEqual(list(self.directory.iterdir()), [])

    def test_never_publish_against_a_draft_or_prerelease(self):
        for field in ["draft", "prerelease"]:
            page = dict(tag_name=TAG, draft=False, prerelease=False, assets=[])
            page[field] = True
            with patch.object(core, "api", return_value=page):
                self.assertRaises(ValueError, core.published, TAG)

    def test_publish_waits_for_all_platforms_and_rejects_a_rebuild(self):
        ready = {}
        for asset in core.ASSETS.values():
            (self.directory / (asset + ".input")).write_text(HASH)
            ready[asset] = "sha256:" + HASH
            ready[asset + ".sha256"] = "checksum"
        with patch.object(core, "published", return_value=ready):
            self.assertTrue(core.verify(TAG, self.directory))
            del ready[ASSET]
            self.assertFalse(core.verify(TAG, self.directory))
            ready[ASSET] = "sha256:" + "b" * 64
            self.assertRaises(ValueError, core.verify, TAG, self.directory)
            (self.directory / (ASSET + ".input")).unlink()
            self.assertRaises(FileNotFoundError, core.verify, TAG, self.directory)

    def test_unavailable_actions_access_falls_back_to_the_public_release(self):
        with patch.object(core, "published", side_effect=[{}, {ASSET: HASH, ASSET + ".sha256": "x"}]), \
                patch.object(core, "candidate", side_effect=core.Unavailable()), \
                patch.object(core.time, "sleep") as sleep:
            core.wait_for(lambda: core.stage(TAG, SHA, ASSET, self.directory))
            sleep.assert_called_once()
            self.assertEqual(list(self.directory.iterdir()), [])

    def test_timeout_is_bounded(self):
        self.assertRaises(TimeoutError, core.wait_for, lambda: False, 0)


if __name__ == "__main__":
    unittest.main()
