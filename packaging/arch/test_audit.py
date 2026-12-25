import hashlib
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from audit import check_linkage, check_metadata, check_notices, check_versions, payload
from notices import notices


class NoticeTests(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.source = Path(directory.name)
        self.crate = dict(name="lyon_geom", version="1.0.20", license="MIT OR Apache-2.0",
                          license_file=None, manifest_path=self.source / "Cargo.toml")

    def test_only_the_reviewed_version_and_declaration_get_a_fallback(self):
        self.assertIn("Apache License", next(notices(self.crate)))
        for change in (dict(version="1.0.21"), dict(name="other"), dict(license="MIT")):
            with self.subTest(change=change), self.assertRaisesRegex(SystemExit, "Missing license"):
                list(notices(self.crate | change))

    def test_fallback_keeps_supplemental_terms_and_credits(self):
        (self.source / "lib.rs").write_text("// Copyright 2018 The Chromium Authors.\n")
        crate = self.crate | dict(name="accesskit", version="0.24.1")
        text = "\n".join(notices(crate))
        self.assertIn("Apache License", text)
        self.assertIn("Copyright 2018 The Chromium Authors.", text)
        self.assertIn("LICENSE.chromium", text)

    def test_notice_cannot_replace_a_license_and_empty_text_fails(self):
        (self.source / "NOTICE").write_text("credit")
        crate = self.crate | dict(name="other")
        with self.assertRaisesRegex(SystemExit, "Missing license"):
            list(notices(crate))
        (self.source / "LICENSE").write_text("  ")
        with self.assertRaisesRegex(SystemExit, "Empty notice"):
            list(notices(crate))
        (self.source / "LICENSE").write_text("permission")
        self.assertCountEqual(notices(crate), ["permission", "credit"])

    def test_grouped_notices_must_cover_exact_versions_and_license_expressions(self):
        crates = {("one", "v1.0.0", "MIT"), ("two", "v2.0.0+build", "MIT OR Apache-2.0")}
        text = b"one v1.0.0 (MIT)\ntwo v2.0.0+build (MIT OR Apache-2.0)\n\nterms\n\none v1.0.0 (MIT)\n\ncredit\n"
        digest = hashlib.sha256(text).hexdigest()
        check_notices(text, crates, digest)
        for changed in (text.split(b"two")[0], text + b"extra v1 (ISC)\n", text.replace(b"v2", b"v3"),
                        text.replace(b"MIT OR Apache-2.0", b"MIT")):
            with self.subTest(changed=changed), self.assertRaisesRegex(SystemExit, "Notice mismatch"):
                check_notices(changed, crates, hashlib.sha256(changed).hexdigest())
        with self.assertRaisesRegex(SystemExit, "THIRD_PARTY.txt changed"):
            check_notices(text.replace(b"terms", b""), crates, digest)


class PackageTests(unittest.TestCase):
    def test_package_licenses_and_runtime_dependencies(self):
        crates = {("one", "v1", "MPL-2.0"), ("two", "v1", "MIT OR Apache-2.0")}
        metadata = "license = MIT\nlicense = MPL-2.0\ndepend = mpv\ndepend = ffmpeg\nmakedepend = python\n"
        check_metadata(metadata, crates)
        for changed in (metadata.replace("MPL-2.0", "ISC"), metadata.replace("mpv", "other"),
                        metadata + "depend = python\n"):
            with self.subTest(changed=changed), self.assertRaises(SystemExit):
                check_metadata(changed, crates)

    def test_buildinfo_checks_epoch_version_and_release(self):
        versions = "mpv 1:0.42.0-4\nffmpeg 2:9.1-4.1\n"
        buildinfo = "installed = mpv-1:0.42.0-4-x86_64\ninstalled = ffmpeg-2:9.1-4.1-x86_64_v3\n"
        check_versions(buildinfo, versions)
        for old in ("mpv 0.42.0-4", "mpv 1:0.42.0-3", "ffmpeg 2:9.1-4"):
            with self.subTest(old=old), self.assertRaisesRegex(SystemExit, "BUILDINFO"):
                check_versions(buildinfo, old)

    def test_mpv_links_only_into_desktop_and_ffmpeg_stays_external(self):
        cli = "(NEEDED) Shared library: [libc.so.6]\n"
        desktop = cli + "(NEEDED) Shared library: [libmpv.so.2]\n"
        check_linkage("pepite", cli)
        check_linkage("pepite-desktop", desktop)
        for name, info in (("pepite", desktop), ("pepite-desktop", cli), ("pepite", ""),
                           ("pepite-desktop", desktop + "(NEEDED) Shared library: [libavcodec.so.63]")):
            with self.subTest(info=info), self.assertRaises(SystemExit):
                check_linkage(name, info)

    def test_bundled_media_tools_or_libraries_fail(self):
        with TemporaryDirectory() as directory:
            for path in ("usr/bin/ffmpeg", "usr/lib/libmpv.so.2", "opt/mpv"):
                file = Path(directory) / path
                file.parent.mkdir(parents=True, exist_ok=True)
                file.touch()
                with self.subTest(path=path), self.assertRaisesRegex(SystemExit, "Unexpected packaged file"):
                    payload(Path(directory))
                file.unlink()
