import json
import re
import subprocess
from collections import defaultdict
from pathlib import Path
from xml.etree import ElementTree

ROOT = Path(__file__).resolve().parents[2]
TARGET = "x86_64-unknown-linux-gnu"
LICENSES = Path(__file__).with_name("licenses")
# Every exception is specific to a published archive. See licenses/README.md.
APACHE = ("Apache-2.0.txt",)
FALLBACKS = {
    ("harfrust", "0.5.2"): ("harfrust.txt",),
    ("seahash", "4.1.0"): ("seahash.txt",),
    ("taffy", "0.16.1"): ("taffy.txt",),
    ("zed-xim-ctext", "0.3.0"): ("xim.txt",),
    ("zed-xim-parser", "0.3.0"): ("xim.txt",),
    ("accesskit", "0.24.1"): APACHE + ("accesskit-chromium.txt",),
    ("accesskit_atspi_common", "0.19.1"): APACHE + ("accesskit-chromium.txt",),
    ("accesskit_consumer", "0.38.0"): APACHE + ("accesskit-chromium.txt",),
    ("accesskit_unix", "0.22.1"): APACHE + ("accesskit-mit.txt",),
    ("lyon_geom", "1.0.20"): APACHE + ("paperjs.txt",),
    ("lyon_path", "1.0.19"): APACHE,
    ("pathfinder_geometry", "0.5.1"): APACHE,
    ("pathfinder_simd", "0.5.7"): APACHE,
    ("profiling", "1.0.18"): APACHE,
    ("profiling-procmacros", "1.0.18"): APACHE,
    ("spirv", "0.4.0+sdk-1.4.341.0"): APACHE,
    ("svg_fmt", "0.4.5"): APACHE,
    ("zune-inflate", "0.2.54"): APACHE,
}

# These crates ship third-party sources below the crate root.
SUPPLEMENTS = {
    "regex-syntax": ["src/unicode_tables/LICENSE-UNICODE"],
    "tracing-core": ["src/spin/LICENSE"],
    "wayland-protocols": ["protocols/COPYING"],
    "wayland-protocols-plasma": ["plasma-wayland-protocols/COPYING.LIB"],
}

# Additional texts for material credited inside the published sources.
EXTRA_TEXTS = {
    ("etagere", "0.2.15"): APACHE,  # LICENSE-APACHE only contains a pointer to the terms.
    ("gpui", "0.3.0"): ("terminal.txt",),
    ("gpui_renderer_wgpu", "0.3.0"): ("terminal.txt", "slug.txt"),
}

# Keep whole grants and disclaimers. Group //, /// and //! lines separately
# so adjacent Rust documentation stays out of an ordinary license header.
COMMENT = re.compile(
    r"^[ \t]*(?:/\*(?s:.*?)\*/|(?P<marker>//[!/]?)(?![!/]).*"
    r"(?:\n(?:[ \t]*\n)*[ \t]*(?P=marker)(?![!/]).*)*)", re.M,
)
CREDIT = re.compile(r"^[ \t*/!]*(?:copyright (?!notice\b|file\b)|permission (?:is hereby|to (?:use|copy))"
                    r"|redistribution and use )", re.M | re.I)


def source_notices(source):
    for path in (source / "src").rglob("*"):
        if path.suffix not in {".rs", ".wgsl"} or not path.is_file():
            continue
        data = path.read_text()
        # Most files contain no credit keywords. Use fast literal searches
        # on ASCII only, preserving re.IGNORECASE's Unicode matching rules.
        if data.isascii():
            lower = data.lower()
            if "copyright " not in lower and "permission " not in lower and "redistribution " not in lower:
                continue
        if CREDIT.search(data):
            for match in COMMENT.finditer(data):
                block = match.group()
                if CREDIT.search(block):
                    yield block.strip()


def cargo(*args):
    return subprocess.check_output(["cargo", *args, "--locked", "--color", "never"], cwd=ROOT / "native", text=True)


def rust_docs():
    sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], cwd=ROOT / "native", text=True)
    return Path(sysroot.strip()) / "share/doc/rust"


def notices(package):
    source = Path(package["manifest_path"]).parent
    name = package["name"]
    key = name, package["version"]
    files = {p for p in source.iterdir() if p.is_file() and p.name.upper().startswith(
        ("LICENSE", "LICENCE", "COPYING", "UNLICENSE"))}
    if package["license_file"]:
        files.add(source / package["license_file"])
    if not files:
        fallback = FALLBACKS.get(key, ())
        expected = "Apache-2.0" if "Apache-2.0.txt" in fallback else "MIT"
        if not fallback or expected not in (package["license"] or "").replace("/", " OR ").split(" OR "):
            raise SystemExit(f"Missing license for {key}")
        files.update(LICENSES / filename for filename in fallback)

    yield from source_notices(source)
    files.update(p for p in source.iterdir() if p.is_file() and p.name.upper().startswith(
        ("COPYRIGHT", "NOTICE", "AUTHORS")))
    files.update(source / path for path in SUPPLEMENTS.get(name, []))
    files.update(LICENSES / path for path in EXTRA_TEXTS.get(key, ()))
    if name.startswith("wayland-protocols"):
        files.update(source.glob("*/LICENSES/*.txt"))
        for path in sorted(source.rglob("*.xml")):
            copyright = ElementTree.parse(path).findtext("copyright")
            if copyright:
                yield f"{path.relative_to(source)}\n{copyright.strip()}"
    if key == ("option-ext", "0.2.0"):
        yield "Unmodified source available at https://static.crates.io/crates/option-ext/option-ext-0.2.0.crate"
    if key == ("image", "0.25.10"):
        yield "This software is based in part on the work of the Independent JPEG Group."

    for path in sorted(files):
        text = path.read_text().strip()
        if not text:
            raise SystemExit(f"Empty notice for {key} in {path}")
        yield text


def main():
    tree = cargo("tree", "--target", TARGET, "--edges", "normal", "--prefix", "none", "--format", "{p}")
    wanted = {tuple(line.split()[:2]) for line in tree.splitlines()}
    data = json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", TARGET))
    texts = defaultdict(set)
    for package in data["packages"]:
        name = package["name"], "v" + package["version"]
        if name not in wanted:
            continue
        wanted.remove(name)
        if package["id"] == data["resolve"]["root"]:
            continue
        for text in notices(package):
            texts[text].add(f"{' '.join(name)} ({package['license']})")
    if wanted:
        raise SystemExit(f"Missing crate metadata for {sorted(wanted)}")
    # Rust's standard library is linked into the executables outside the Cargo graph.
    # Its copyright inventory ships alongside this file.
    licenses = rust_docs() / "licenses"
    for name in ("Apache-2.0", "BSD-2-Clause", "LLVM-exception", "MIT", "Unicode-3.0"):
        path = licenses / f"{name}.txt"
        texts[path.read_text().strip()].add(f"Rust standard library — {path.name}")
    for crates, text in sorted((sorted(crates), text) for text, crates in texts.items()):
        print(*crates, sep="\n")
        print(f"\n{text}\n")


if __name__ == "__main__":
    main()
