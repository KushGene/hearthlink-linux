import hashlib
import importlib.util
import tempfile
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("update_manifest", Path(__file__).with_name("write-update-manifest.py"))
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class UpdateManifestTests(unittest.TestCase):
    def test_requires_every_package_and_hashes_the_uploaded_bytes(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            with self.assertRaises(ValueError):
                module.manifest("1.4.0", directory)
            names = ["hearthlink-1.4.0-x86_64.tar.gz", "Hearthlink.amd64.deb", "Hearthlink.x86_64.rpm",
                     "Hearthlink-1.4.0-x86_64.AppImage", "Hearthlink-1.4.0-x86_64.flatpak"]
            for name in names:
                (directory / name).write_bytes(b"package contents")
            manifest = module.manifest("1.4.0", directory)
            self.assertEqual(manifest["version"], "1.4.0")
            self.assertEqual([a["name"] for a in manifest["assets"]], names)
            for asset in manifest["assets"]:
                self.assertEqual(asset["sha256"], hashlib.sha256(b"package contents").hexdigest())
                self.assertEqual(asset["size"], len(b"package contents"))
            (directory / names[0]).write_bytes(b"")
            with self.assertRaises(ValueError):
                module.manifest("1.4.0", directory)

    def test_rejects_unsafe_or_prerelease_versions(self):
        for version in ["v1.4.0", "../1.4.0", "1.4", "1.4.0-beta"]:
            with self.assertRaises(ValueError):
                module.manifest(version, Path("."))

    def test_extracts_changelog_and_builds_compare_link(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            changelog = root / "CHANGELOG.md"
            changelog.write_text(
                "# Changelog\n\n"
                "## 1.6.1 (2026-12-28)\n\n"
                "- Added German and English.\n"
                "- Fixed hotfix re-uploads.\n\n"
                "## 1.6.0 (2026-12-28)\n\n"
                "- Initial update.\n",
                encoding="utf-8",
            )
            body, prev = module.extract_changelog(changelog, "1.6.1")
            self.assertEqual(body, "- Added German and English.\n- Fixed hotfix re-uploads.")
            self.assertEqual(prev, "1.6.0")
            notes = module.release_notes("1.6.1", changelog)
            self.assertIn("https://github.com/KushGene/hearthlink-linux/compare/v1.6.0...v1.6.1", notes)
            self.assertTrue(notes.startswith("- Added German and English."))
            oldest_notes = module.release_notes("1.6.0", changelog)
            self.assertEqual(oldest_notes, "- Initial update.")
            self.assertNotIn("Full Changelog", oldest_notes)
            with self.assertRaises(ValueError):
                module.extract_changelog(changelog, "9.9.9")

            names = ["hearthlink-1.6.1-x86_64.tar.gz", "Hearthlink.amd64.deb", "Hearthlink.x86_64.rpm",
                     "Hearthlink-1.6.1-x86_64.AppImage", "Hearthlink-1.6.1-x86_64.flatpak"]
            for name in names:
                (root / name).write_bytes(b"pkg")
            m = module.manifest("1.6.1", root, changelog=changelog)
            self.assertEqual(m["notes"], body)


if __name__ == "__main__":
    unittest.main()
