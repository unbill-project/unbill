import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import release
import sign_macos


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.tag = "v1.2.3"
        self.files = self.root / "dist"
        self.files.mkdir()
        for name in release.MAC_FILES:
            (self.files / name).write_bytes(name.encode())
        self.manifest = release.manifest(self.tag, "42", self.files)
        self.assets = dict(self.manifest["sha256"])
        for name in release.TOOLS:
            self.assets[f"{name}-linux-x86_64.tar.gz"] = "a" * 64
        self.latest = {
            "tag_name": self.tag, "draft": False, "prerelease": False,
            "assets": [{"name": name, "state": "uploaded", "digest": "sha256:" + sha}
                       for name, sha in self.assets.items()],
        }

    def test_only_stable_tag_matching_workspace_version(self):
        self.assertEqual(release.version(self.tag, "1.2.3"), "1.2.3")
        for tag in ("1.2.3", "v1.2.3-beta", "v1.2.3/other", "v1.2.4", "nightly-123"):
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                release.version(tag, "1.2.3")

    def test_collector_requires_exact_signed_files_and_hashes(self):
        self.assertEqual(len(self.manifest["sha256"]), 7)
        release.verify(self.tag, self.manifest, self.files)
        for name in release.MAC_FILES:
            path = self.files / name
            path.write_bytes(b"unsigned")
            with self.assertRaises(ValueError):
                release.verify(self.tag, self.manifest, self.files)
            path.write_bytes(name.encode())
        with self.assertRaises(ValueError):
            release.verify("v1.2.4", self.manifest, self.files)
        del self.manifest["sha256"][release.DMG]
        with self.assertRaises(ValueError):
            release.verify(self.tag, self.manifest, self.files)

    def test_tap_checks_the_published_release(self):
        self.assertEqual(release.digests(self.tag, self.manifest, self.latest), self.assets)
        for bad in ({"prerelease": True}, {"draft": True}, {"tag_name": "v2.0.0"},
                    {"assets": self.latest["assets"][:-1]}):
            with self.assertRaises(ValueError):
                release.digests(self.tag, self.manifest, self.latest | bad)
        self.latest["assets"][0]["digest"] = "sha256:" + "0" * 64
        with self.assertRaises(ValueError):
            release.digests(self.tag, self.manifest, self.latest)

    def test_update_preserves_service_and_resets_mac_revision(self):
        base = release.DOWNLOAD
        old = f'      url "{base}/v0.0.10/unbill-daemon-macos-aarch64-signed.tar.gz"\n'
        old += '      sha256 "' + "a" * 64 + '"\n      revision 1\n'
        old += f'      url "{base}/v0.0.10/unbill-daemon-linux-x86_64.tar.gz"\n'
        old += '      sha256 "' + "b" * 64 + '"\n  service do\n    keep_alive true\n  end\n'

        def update(text):
            return release.update_formula(text, "unbill-daemon", self.tag, self.assets)

        new = update(old)
        self.assertIn("/v1.2.3/unbill-daemon-macos-aarch64.tar.gz", new)
        self.assertIn(self.assets["unbill-daemon-macos-aarch64.tar.gz"], new)
        self.assertIn("keep_alive true", new)
        self.assertNotIn("revision 1", new)
        self.assertEqual(new, update(new))
        with self.assertRaises(ValueError):
            update(old.replace("linux-x86_64", "unknown"))

    def test_cask_uses_verified_build_and_stable_image(self):
        text = ('  version "0.0.10,1"\n  sha256 "' + "b" * 64 + '"\n'
                '  url "https://github.com/unbill-project/unbill/releases/download/v#{version.csv.first}/unbill-macos-aarch64-signed.dmg"\n'
                '  depends_on formula: "unbill-project/tap/unbill-daemon"\n')
        new = release.update_cask(text, self.manifest)
        self.assertIn('version "1.2.3,42"', new)
        self.assertIn(self.assets[release.DMG], new)
        self.assertIn("v#{version.csv.first}/" + release.DMG, new)
        self.assertIn("unbill-project/tap/unbill-daemon", new)
        self.assertEqual(new, release.update_cask(new, self.manifest))

    def test_missing_credentials_stop_before_keychain_creation(self):
        with patch.dict(os.environ, {}, clear=True), patch.object(sign_macos, "run") as run:
            with self.assertRaisesRegex(ValueError, "MACOS_CERTIFICATE"):
                with sign_macos.credentials(self.root):
                    self.fail("missing credentials were accepted")
            run.assert_not_called()

    def test_wrong_or_duplicate_identity_deletes_temporary_keychain(self):
        identity = f'  1) {"A" * 40} "Developer ID Application: Example ({sign_macos.TEAM})"\n'
        for result in (identity.replace(sign_macos.TEAM, "OTHERTEAM1"), identity * 2):
            with self.subTest(result=result), patch.dict(os.environ, self.settings(), clear=True):
                with patch.object(sign_macos, "run", return_value=result) as run:
                    with self.assertRaisesRegex(ValueError, "Expected one valid"):
                        with sign_macos.credentials(self.root):
                            self.fail("unexpected identity accepted")
                    self.assertEqual(run.call_args.args[1], "delete-keychain")

    @staticmethod
    def settings():
        return {
            "MACOS_CERTIFICATE_P12_BASE64": "Zml4dHVyZQ==",
            "MACOS_CERTIFICATE_PASSWORD": "fixture",
            "MACOS_NOTARY_KEYCHAIN_BASE64": "Zml4dHVyZQ==",
            "MACOS_NOTARY_KEYCHAIN_PASSWORD": "fixture-password",
        }

    def test_failed_import_deletes_temporary_keychain(self):
        def simulate(*args):
            if args[1] == "import":
                raise RuntimeError("import failed")

        with patch.dict(os.environ, self.settings(), clear=True):
            with patch.object(sign_macos, "run", side_effect=simulate) as run:
                with self.assertRaisesRegex(RuntimeError, "import failed"):
                    with sign_macos.credentials(self.root):
                        self.fail("failed import was accepted")
                self.assertEqual(run.call_args.args[1], "delete-keychain")

    def test_failed_unlock_cleans_up_without_importing_certificate(self):
        def simulate(*args):
            if args[1] == "unlock-keychain":
                raise RuntimeError("unlock failed")

        with patch.dict(os.environ, self.settings(), clear=True):
            with patch.object(sign_macos, "run", side_effect=simulate) as run:
                with self.assertRaisesRegex(RuntimeError, "unlock failed"):
                    with sign_macos.credentials(self.root):
                        self.fail("locked keychain was accepted")
                self.assertEqual([c.args[1] for c in run.call_args_list],
                                 ["unlock-keychain", "delete-keychain"])

    def test_signing_step_receives_only_the_expected_identity(self):
        identity = f'  1) {"A" * 40} "Developer ID Application: Example ({sign_macos.TEAM})"'
        with patch.dict(os.environ, self.settings(), clear=True):
            with patch.object(sign_macos, "run", return_value=identity) as run:
                with sign_macos.credentials(self.root) as (signing, auth):
                    self.assertEqual(signing[-1], "A" * 40)
                    self.assertEqual(auth, ["--keychain-profile", "unbill-notary",
                                            "--keychain", signing[1]])
                    self.assertEqual(signing[1].read_bytes(), b"fixture")
                    self.assertFalse(list(self.root.glob("*.p8")))
                    self.assertFalse((self.root / "certificate.p12").exists())
                    self.assertTrue(set(self.settings()).isdisjoint(os.environ))
                self.assertEqual(run.call_args.args[1], "delete-keychain")

    def test_no_stale_or_unexpected_files_in_signed_set(self):
        extra = self.files / "unbill-macos-aarch64-unsigned.dmg"
        extra.write_bytes(b"extra")
        with self.assertRaises(ValueError):
            release.verify(self.tag, self.manifest, self.files)
        (self.files / release.DMG).unlink()
        with self.assertRaisesRegex(ValueError, "Missing"):
            release.verify(self.tag, self.manifest, self.files)

    def test_rejected_or_incomplete_notarization_fails(self):
        for status in ("Invalid", "Rejected", "In Progress"):
            with patch.object(sign_macos, "run", return_value=json.dumps({"status": status})):
                with self.assertRaisesRegex(ValueError, status):
                    sign_macos.notarize(self.root / "app.zip", [])


if __name__ == "__main__":
    unittest.main()
