import hashlib
import io
import tarfile
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from audit import (
    COMPONENT_LICENSES, PINNED, check_linkage, check_media, check_metadata, check_notices,
    check_source_files, check_texts, check_versions, crate_sources, media_sources, payload, selected,
)
from notices import notices


class NoticeTests(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.source = Path(directory.name)
        (self.source / "src").mkdir()
        self.crate = dict(name="lyon_geom", version="1.0.20", license="MIT OR Apache-2.0",
                          license_file=None, manifest_path=self.source / "Cargo.toml")

    def test_only_the_reviewed_version_and_declaration_get_a_fallback(self):
        self.assertIn("Apache License", "\n".join(notices(self.crate)))
        for change in (dict(version="1.0.21"), dict(name="other"), dict(license="MIT")):
            with self.subTest(change=change), self.assertRaisesRegex(SystemExit, "Missing license"):
                list(notices(self.crate | change))

    def test_fallback_keeps_supplemental_terms_and_credits(self):
        (self.source / "src/lib.rs").write_text("// Copyright 2018 The Chromium Authors.\n")
        crate = self.crate | dict(name="accesskit", version="0.24.1")
        text = "\n".join(notices(crate))
        self.assertIn("Apache License", text)
        self.assertIn("Copyright 2018 The Chromium Authors.", text)
        self.assertIn("LICENSE.chromium", text)

    def test_embedded_terms_survive_alongside_top_level_license(self):
        (self.source / "LICENSE").write_text("crate terms")
        block = "/* Copyright 2010\n * Redistribution and use in binary form\n * DISCLAIMER\n */"
        (self.source / "src/lib.rs").write_text(f"{block}\nfn unrelated() {{}}\n")
        shader = "// Copyright 2017\n\n// Permission is hereby granted\n// DISCLAIMER"
        (self.source / "src/render.wgsl").write_text(f"{shader}\nfn main() {{}}\n")
        self.assertCountEqual(notices(self.crate), ["crate terms", block, shader])

    def test_rustdoc_credits_stay_separate_from_neighboring_comments(self):
        (self.source / "LICENSE").write_text("crate terms")
        module = "//! Adapted from a standard library module.\n//!\n//! Copyright 2014 Example"
        item = "/// Vendored macro.\n/// Copyright 2015 Example\n/// Permission is hereby granted"
        (self.source / "src/lib.rs").write_text(f"{module}\n// Unrelated note\n{item}\nfn example() {{}}\n")
        self.assertCountEqual(notices(self.crate), ["crate terms", module, item])

    def test_credit_keywords_alone_and_unicode_case_matching(self):
        (self.source / "LICENSE").write_text("crate terms")
        credits = ["// COPYRIGHT 2026 Example", "// PeRmiSSion to copy", "// REDISTRIBUTION AND USE permitted",
                   "// Perm\u0131ssion is hereby granted"]
        for i, credit in enumerate(credits):
            (self.source / f"src/mod{i}.rs").write_text(credit)
        self.assertCountEqual(notices(self.crate), ["crate terms", *credits])

    def test_gpui_shader_credits_have_their_own_mit_texts(self):
        (self.source / "LICENSE-APACHE").write_text("crate terms")
        crate = self.crate | dict(name="gpui_renderer_wgpu", version="0.3.0", license="Apache-2.0")
        text = "\n".join(notices(crate))
        self.assertIn("Microsoft Corporation", text)
        self.assertIn("Eric Lengyel", text)
        self.assertEqual(text.count("Permission is hereby granted"), 2)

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
        check_notices(text, crates)
        for changed in (text.split(b"two")[0], text + b"extra v1 (ISC)\n", text.replace(b"v2", b"v3"),
                        text.replace(b"MIT OR Apache-2.0", b"MIT")):
            with self.subTest(changed=changed), self.assertRaisesRegex(SystemExit, "Notice mismatch"):
                check_notices(changed, crates)

    def test_edited_notices_fail_even_with_valid_headings(self):
        package = self.source / "installed"
        package.mkdir()
        text = b"example v1.0 (MIT)\n\nterms\n"
        digest = hashlib.sha256(text).hexdigest()
        (self.source / "SHA256SUMS").write_text("".join(f"{digest}  {name}\n" for name in PINNED))
        for name in PINNED:
            (package / name).write_bytes(text)
        with patch("audit.LICENSES", self.source):
            check_texts(package)
            for name in PINNED:
                (package / name).write_bytes(text.replace(b"terms", b""))
                with self.subTest(name=name), self.assertRaises(SystemExit):
                    check_texts(package)
                (package / name).write_bytes(text)


class SourceTests(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.bundle = Path(directory.name)
        for name in PINNED | {"PKGBUILD", "COMMIT", "SHA256SUMS", "INSTALL.md", "LICENSE", "DEPENDENCIES.txt"}:
            (self.bundle / name).write_text("Pépite")
        self.archive()

    def archive(self, name="native/src/main.rs", data=b"fn main() {}"):
        with tarfile.open(self.bundle / "pepite-1.tar.gz", "w:gz") as archive:
            for file in ("LICENSE", "native/Cargo.toml", "native/Cargo.lock"):
                archive.addfile(tarfile.TarInfo(f"pepite-1/{file}"))
            link = tarfile.TarInfo("pepite-1/native/LICENSE")
            link.type = tarfile.SYMTYPE
            link.linkname = "../LICENSE"
            archive.addfile(link)
            entry = tarfile.TarInfo(f"pepite-1/{name}")
            entry.size = len(data)
            archive.addfile(entry, io.BytesIO(data))

    def test_only_the_source_archive_and_regular_text_files_are_published(self):
        check_source_files(self.bundle, "1")
        package = self.bundle / "pepite-1-x86_64.pkg.tar.zst"
        package.touch()
        with self.assertRaisesRegex(SystemExit, "Unexpected source bundle"):
            check_source_files(self.bundle, "1")
        package.unlink()
        recipe = self.bundle / "PKGBUILD"
        recipe.write_bytes(b"\x7fELF\0")
        with self.assertRaisesRegex(SystemExit, "Binary file"):
            check_source_files(self.bundle, "1")
        recipe.unlink()
        recipe.symlink_to("LICENSE")
        with self.assertRaisesRegex(SystemExit, "regular file"):
            check_source_files(self.bundle, "1")

    def test_rejects_binaries_within_the_source_archive(self):
        for file, data in [("pepite.pkg.tar.zst", b""), ("a.rs", b"\x7fELF\0"), ("a.svg", b"\xff")]:
            self.archive(file, data)
            with self.subTest(file=file), self.assertRaises(SystemExit):
                check_source_files(self.bundle, "1")


class PackageTests(unittest.TestCase):
    def test_package_licenses_and_runtime_dependencies(self):
        crates = {("one", "v1", "MPL-2.0"), ("two", "v1", "MIT OR Apache-2.0")}
        metadata = "".join(f"license = {lic}\n" for lic in COMPONENT_LICENSES | {"MPL-2.0", "Apache-2.0"})
        metadata += "depend = mpv\ndepend = ffmpeg\nmakedepend = python\n"
        check_metadata(metadata, crates)
        for changed in (metadata.replace("MPL-2.0", "ISC"), metadata.replace("mpv", "other"),
                        metadata + "license = GPL-3.0-only\n", metadata.replace("Apache-2.0\n", "MIT\n"),
                        metadata + "depend = python\n"):
            with self.subTest(changed=changed), self.assertRaises(SystemExit):
                check_metadata(changed, crates)

    def test_license_alternatives_and_required_terms(self):
        self.assertEqual(selected("MIT / Apache-2.0"), ("Apache-2.0",))
        self.assertEqual(selected("Apache-2.0 OR GPL-2.0-only"), ("Apache-2.0",))
        self.assertEqual(selected("Unlicense OR MIT"), ("MIT",))
        self.assertEqual(selected("(MIT OR Apache-2.0) AND Unicode-3.0"), ("Apache-2.0", "Unicode-3.0"))
        self.assertEqual(selected("(Apache-2.0 OR MIT) AND BSD-3-Clause"), ("Apache-2.0", "BSD-3-Clause"))
        for expr in ("MIT AND Apache-2.0", "MIT WITH custom", "MIT OR Apache-2.0 AND BSD-3-Clause"):
            with self.subTest(expr=expr), self.assertRaisesRegex(SystemExit, "Review license"):
                selected(expr)

    def test_sources_require_the_exact_locked_archive_and_media_version(self):
        crates = {("example", "v2.0+build", "MIT")}
        entry = dict(name="example", version="2.0+build", checksum="digest",
                     source="registry+https://github.com/rust-lang/crates.io-index")
        self.assertEqual(list(crate_sources(crates, {"package": [entry]})),
                         ["digest  https://static.crates.io/crates/example/example-2.0+build.crate"])
        for changed in (dict(version="2.1"), dict(source="git+elsewhere")):
            with self.subTest(change=changed), self.assertRaisesRegex(SystemExit, "Missing locked source"):
                list(crate_sources(crates, {"package": [entry | changed]}))
        self.assertIn("gitlab.archlinux.org", next(media_sources("mpv 1:0.42.0-4")))
        self.assertIn("Review required", next(media_sources("mpv 1:0.42.0-4.1")))

    def test_media_review_checks_the_actual_library_and_configuration(self):
        mpv = "[cplayer] List of enabled features: gpl x11"
        library = b"\x7fELF\x00List of enabled features: gpl x11\n\x00"
        check_media(library, mpv)
        for lib, cli in ((b"", mpv), (library.replace(b"gpl", b"lgpl"), mpv),
                         (library, mpv.replace("x11", "other")), (library, mpv + " extra")):
            with self.subTest(lib=lib, cli=cli), self.assertRaises(SystemExit):
                check_media(lib, cli)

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
            for path in ("usr/bin/ffmpeg", "usr/lib/libmpv.so.2", "opt/mpv", "usr/share/extra.svg"):
                file = Path(directory) / path
                file.parent.mkdir(parents=True, exist_ok=True)
                file.touch()
                with self.subTest(path=path), self.assertRaisesRegex(SystemExit, "Unexpected packaged file"):
                    payload(Path(directory))
                file.unlink()
            link = Path(directory) / "usr/share/licenses/pepite/LICENSE"
            link.parent.mkdir(parents=True)
            link.symlink_to("missing")
            with self.assertRaisesRegex(SystemExit, "Unexpected packaged file"):
                payload(Path(directory))
