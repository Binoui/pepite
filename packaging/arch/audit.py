"""Check the source download or report on a locally built Arch package."""

import hashlib
import os
import re
import subprocess
import sys
import tarfile
import tomllib
from pathlib import Path

from notices import EXTRA_TEXTS, FALLBACKS, LICENSES, ROOT, TARGET, cargo


# Pépite's own code and material with terms beyond the enclosing crate's manifest.
COMPONENT_LICENSES = {"MIT", "Apache-2.0 WITH LLVM-exception", "IJG",
                      "LGPL-2.1-or-later", "LicenseRef-NeuQuant", "MIT-CMU"}
PINNED = {"THIRD_PARTY.txt", "COPYRIGHT-library.html"}
ARCH_RECIPES = {
    ("mpv", "1:0.42.0-4"): "776d87182e44ea24be0759528fd8b021ba2f7752",
    ("ffmpeg", "2:9.1-4"): "3e54f8055bd27eb1d4b025c715f26588307c25f2",
}


def inventory(edges="normal"):
    # Ask Cargo for the declarations independently of the metadata used to generate the file.
    tree = cargo("tree", "--target", TARGET, "--edges", edges, "--prefix", "none", "--format", "{p}\t{l}")
    crates = set()
    for line in tree.splitlines():
        package, expression = line.removesuffix(" (*)").split("\t")
        name, version = package.split()[:2]
        crates.add((name, version, expression))
    root = tomllib.loads((ROOT / "native/Cargo.toml").read_text())["package"]
    if root["license"] != "MIT":
        raise SystemExit("Review the change to Pépite's own license")
    crates.remove((root["name"], "v" + root["version"], root["license"]))
    return crates


def check_notices(data, crates):
    found = set(re.findall(r"^([\w-]+) (v\S+) \((.+)\)$", data.decode(), re.MULTILINE))
    if found != crates:
        raise SystemExit(f"Notice mismatch. Missing {sorted(crates - found)}, unexpected {sorted(found - crates)}")


def check_texts(directory):
    pins = {}
    for line in (LICENSES / "SHA256SUMS").read_text().splitlines():
        digest, name = line.split()
        pins[name] = digest
    if pins.keys() != PINNED:
        raise SystemExit("Review the list of pinned licenses")
    for name, digest in pins.items():
        if hashlib.sha256((directory / name).read_bytes()).hexdigest() != digest:
            raise SystemExit(f"{name} changed. Review the text and provenance in packaging/arch/licenses/.")
    return pins


def check_source_files(directory, version):
    prefix = f"pepite-{version}"
    archive = f"{prefix}.tar.gz"
    expected = PINNED | {archive, "PKGBUILD", "COMMIT", "SHA256SUMS", "INSTALL.md", "LICENSE", "DEPENDENCIES.txt"}
    actual = {p.name for p in directory.iterdir()}
    if actual != expected:
        raise SystemExit(f"Unexpected source bundle contents: {sorted(actual ^ expected)}")
    for path in directory.iterdir():
        if path.is_symlink() or not path.is_file():
            raise SystemExit(f"Expected a regular file: {path.name}")
        if path.name != archive:
            check_text(path.name, path.read_bytes())

    # All current repository sources, fixtures and artwork are text. Also
    # check tracked files inside the tarball, where a binary could be hidden.
    required = {f"{prefix}/{name}" for name in ("LICENSE", "native/Cargo.toml", "native/Cargo.lock")}
    with tarfile.open(directory / archive, "r:gz") as source:
        for entry in source:
            path = Path(entry.name)
            if not path.is_relative_to(prefix) or ".." in path.parts or ".pkg.tar" in path.name:
                raise SystemExit(f"Unexpected source archive path: {entry.name}")
            if entry.isdir():
                continue
            if entry.issym() and entry.name == f"{prefix}/native/LICENSE" and entry.linkname == "../LICENSE":
                continue
            if not entry.isfile():
                raise SystemExit(f"Unexpected source archive entry: {entry.name}")
            check_text(entry.name, source.extractfile(entry).read())
            required.discard(entry.name)
    if required:
        raise SystemExit(f"Missing source files: {sorted(required)}")


def check_text(name, data):
    try:
        if b"\0" not in data:
            data.decode("utf-8")
            return
    except UnicodeDecodeError:
        pass
    raise SystemExit(f"Binary file in source release: {name}")


def check_licenses(directory):
    source = (ROOT / "LICENSE").read_bytes()
    if source != (directory / "LICENSE").read_bytes() or source != (ROOT / "native/LICENSE").read_bytes():
        raise SystemExit("Pépite license differs between source, crate and bundle")
    pins = check_texts(directory)
    crates = inventory()
    check_notices((directory / "THIRD_PARTY.txt").read_bytes(), crates)
    return pins, crates


def fields(metadata, name):
    return {line.removeprefix(name + " = ") for line in metadata.splitlines() if line.startswith(name + " = ")}


def selected(expression):
    # Only the forms in the reviewed graph. Never silently drop an AND or WITH.
    if expression == "(MIT OR Apache-2.0) AND Unicode-3.0":
        return ("Apache-2.0", "Unicode-3.0")
    if expression == "(Apache-2.0 OR MIT) AND BSD-3-Clause":
        return ("Apache-2.0", "BSD-3-Clause")
    if re.fullmatch(r"[\w.-]+", expression):
        return (expression,)
    options = set(re.split(r"\s*(?:/| OR )\s*", expression))
    if options == {"MIT", "Unlicense"}:
        return ("MIT",)
    if "Apache-2.0" in options and options <= {
        "0BSD", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause",
        "BSD-3-Clause", "BSL-1.0", "GPL-2.0-only", "MIT", "Zlib",
    }:
        return ("Apache-2.0",)
    raise SystemExit(f"Review license expression {expression}")


def check_metadata(metadata, crates):
    licenses = COMPONENT_LICENSES | {lic for _, _, expression in crates for lic in selected(expression)}
    actual = fields(metadata, "license")
    if actual != licenses:
        raise SystemExit(f"Package licenses {sorted(actual)} differ from {sorted(licenses)}")
    deps = fields(metadata, "depend")
    if not {"mpv", "ffmpeg"} <= deps or any(name.startswith("python") for name in deps):
        raise SystemExit(f"Unexpected runtime dependencies {sorted(deps)}")
    return sorted(licenses)


def check_versions(buildinfo, versions):
    # makepkg records name-version-release-architecture. The architecture can include a CPU level.
    installed = {value.rsplit("-", 1)[0] for value in fields(buildinfo, "installed")}
    for line in versions.splitlines():
        name, version = line.split()
        if f"{name}-{version}" not in installed:
            raise SystemExit(f"{line} does not match package .BUILDINFO")


def crate_sources(crates, lock):
    checksums = {(p["name"], "v" + p["version"]): p["checksum"] for p in lock["package"]
                 if p.get("source") == "registry+https://github.com/rust-lang/crates.io-index"}
    for name, version, _ in sorted(crates):
        digest = checksums.get((name, version))
        if not digest:
            raise SystemExit(f"Missing locked source for {name} {version}")
        yield f"{digest}  https://static.crates.io/crates/{name}/{name}-{version[1:]}.crate"


def media_sources(versions):
    for line in versions.splitlines():
        name, version = line.split()
        revision = ARCH_RECIPES.get((name, version))
        if revision:
            yield f"{line}  https://gitlab.archlinux.org/archlinux/packaging/packages/{name}/-/tree/{revision}"
        else:
            yield f"{line}  Review required. Supply the matching packaging and source before release."


def check_media(library, mpv):
    # Inspect the library itself. A separate mpv executable can have different build options.
    features = re.search(rb"List of enabled features: ([^\x00\n]+)", library)
    if not features or not any(line.endswith(features[0].decode()) for line in mpv.splitlines()):
        raise SystemExit("Review libmpv and mpv build features")
    return features[0].decode()


def check_linkage(name, dynamic):
    needed = set(re.findall(r"\(NEEDED\).*?\[(.*?)\]", dynamic))
    mpv = {lib for lib in needed if lib.startswith("libmpv.")}
    if not needed or mpv != ({"libmpv.so.2"} if name == "pepite-desktop" else set()):
        raise SystemExit(f"Unexpected {name} linkage {sorted(needed)}")
    for lib in needed:
        if lib.startswith(("libpython", "libavcodec.", "libavdevice.", "libavfilter.", "libavformat.",
                           "libavutil.", "libswresample.", "libswscale.", "libpostproc.")):
            raise SystemExit(f"Unexpected direct dependency of {name} on {lib}")


def evidence(*command):
    print("\n$", *command)
    output = subprocess.check_output(command, stderr=subprocess.STDOUT, text=True, env=dict(os.environ, LC_ALL="C"))
    print(output.rstrip())
    return output


def payload(package):
    files = sorted(path.relative_to(package) for path in package.rglob("*") if path.is_symlink() or not path.is_dir())
    for path in files:
        if (package / path).is_symlink() or not (package / path).is_file():
            raise SystemExit(f"Unexpected packaged file {path}")
        if str(path) in {".BUILDINFO", ".PKGINFO", ".MTREE"}:
            continue
        if path.parent == Path("usr/share/licenses/pepite") and path.name in PINNED | {"LICENSE"}:
            continue
        if path.parent == Path("usr/bin") and path.name in {"pepite", "pepite-desktop"}:
            continue
        if str(path) in {"usr/share/applications/pepite-desktop.desktop",
                         "usr/share/icons/hicolor/scalable/apps/pepite-desktop.svg"}:
            continue
        raise SystemExit(f"Unexpected packaged file {path}")
    return files


def audit(package):
    files = payload(package)
    pins, crates = check_licenses(package / "usr/share/licenses/pepite")
    declared = check_metadata((package / ".PKGINFO").read_text(), crates)

    print("\nPépite local Arch build review")
    print("Packaged files", *files, sep="\n")
    print("\nPackage licenses", *declared)
    for name, digest in pins.items():
        print(name, "SHA-256", digest)
    print(f"\n{len(crates)} locked normal dependencies for {TARGET}")
    for name, version, expression in sorted(crates):
        key = name, version[1:]
        extra = ", ".join(FALLBACKS.get(key, ()) + EXTRA_TEXTS.get(key, ()))
        print(f"{name} {version} ({expression}) -> {' AND '.join(selected(expression))}"
              + (f"  [supplemented from {extra}]" if extra else ""))

    sources = inventory("normal,build")
    print(f"\n{len(sources)} Rust sources including build dependencies (SHA-256 and URL)")
    print(*crate_sources(sources, tomllib.loads((ROOT / "native/Cargo.lock").read_text())), sep="\n")
    toolchain = tomllib.loads((ROOT / "native/rust-toolchain.toml").read_text())["toolchain"]["channel"]
    print(f"Standard library sources: rustup component add rust-src --toolchain {toolchain}")
    versions = evidence("pacman", "-Q", "mpv", "ffmpeg")
    check_versions((package / ".BUILDINFO").read_text(), versions)
    print("\nArch recipes, upstream source references and patches")
    print(*media_sources(versions), sep="\n")
    evidence("pacman", "-Qo", "/usr/lib/libmpv.so.2", "/usr/bin/mpv", "/usr/bin/ffmpeg", "/usr/bin/ffprobe")
    evidence("pacman", "-Qi", "mpv", "ffmpeg")
    mpv = evidence("/usr/bin/mpv", "--no-config", "-v", "--version")
    evidence("/usr/bin/ffmpeg", "-buildconf")
    library = Path("/usr/lib/libmpv.so.2").read_bytes()
    print("libmpv.so.2 SHA-256", hashlib.sha256(library).hexdigest())
    print("libmpv.so.2", check_media(library, mpv))
    evidence("readelf", "-d", "/usr/lib/libmpv.so.2")
    for name in ("pepite", "pepite-desktop"):
        check_linkage(name, evidence("readelf", "-d", str(package / "usr/bin" / name)))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--source"]:
        directory = Path(sys.argv[2])
        version = tomllib.loads((ROOT / "native/Cargo.toml").read_text())["package"]["version"]
        check_source_files(directory, version)
        _, crates = check_licenses(directory)
        print(f"Source bundle verified for {version} with notices for {len(crates)} dependencies")
    else:
        audit(Path(sys.argv[1]))
