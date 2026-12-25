"""Audit the extracted Arch package and print the evidence for its release review."""

import hashlib
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path

from notices import FALLBACKS, LICENSES, ROOT, TARGET, cargo


def inventory():
    # Ask Cargo for the declarations independently of the metadata used to generate the file.
    tree = cargo("tree", "--target", TARGET, "--edges", "normal", "--prefix", "none", "--format", "{p}\t{l}")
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


def check_notices(data, crates, digest):
    found = set(re.findall(r"^([\w-]+) (v\S+) \((.+)\)$", data.decode(), re.MULTILINE))
    if found != crates:
        raise SystemExit(f"Notice mismatch. Missing {sorted(crates - found)}, unexpected {sorted(found - crates)}")
    if hashlib.sha256(data).hexdigest() != digest:
        raise SystemExit("THIRD_PARTY.txt changed. Review the text and provenance in packaging/arch/licenses/.")


def fields(metadata, name):
    return {line.removeprefix(name + " = ") for line in metadata.splitlines() if line.startswith(name + " = ")}


def check_metadata(metadata, crates):
    # The current graph offers at least one of these identifiers for every alternative.
    licenses = {"MIT"} | {lic for _, _, lic in crates if re.fullmatch(r"[\w.-]+", lic)}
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
    files = sorted(path.relative_to(package) for path in package.rglob("*") if path.is_file())
    for path in files:
        if str(path) in {".BUILDINFO", ".PKGINFO", ".MTREE"}:
            continue
        if path.parent == Path("usr/share/licenses/pepite") and path.name in {"LICENSE", "THIRD_PARTY.txt"}:
            continue
        if path.parent == Path("usr/bin") and path.name in {"pepite", "pepite-desktop"}:
            continue
        if path.is_relative_to("usr/share") and path.suffix in {".desktop", ".svg"}:
            continue
        raise SystemExit(f"Unexpected packaged file {path}")
    return files


def audit(package):
    files = payload(package)
    licenses = package / "usr/share/licenses/pepite"
    source = (ROOT / "LICENSE").read_bytes()
    if source != (licenses / "LICENSE").read_bytes() or source != (ROOT / "native/LICENSE").read_bytes():
        raise SystemExit("Pépite license differs between source, crate and package")
    crates = inventory()
    digest = (LICENSES / "THIRD_PARTY.sha256").read_text().split()[0]
    check_notices((licenses / "THIRD_PARTY.txt").read_bytes(), crates, digest)
    declared = check_metadata((package / ".PKGINFO").read_text(), crates)

    print("\nPépite Arch distribution review")
    print("Packaged files", *files, sep="\n")
    print("\nPackage licenses", *declared)
    print("THIRD_PARTY.txt SHA-256", digest)
    print(f"\n{len(crates)} locked normal dependencies for {TARGET}")
    for name, version, expression in sorted(crates):
        fallback = ", ".join(FALLBACKS.get((name, version[1:]), ()))
        print(f"{name} {version} ({expression})" + (f"  [supplemented from {fallback}]" if fallback else ""))

    check_versions((package / ".BUILDINFO").read_text(), evidence("pacman", "-Q", "mpv", "ffmpeg"))
    evidence("pacman", "-Qo", "/usr/lib/libmpv.so.2", "/usr/bin/mpv", "/usr/bin/ffmpeg", "/usr/bin/ffprobe")
    evidence("pacman", "-Qi", "mpv", "ffmpeg")
    evidence("/usr/bin/mpv", "--no-config", "-v", "--version")
    evidence("/usr/bin/ffmpeg", "-buildconf")
    evidence("readelf", "-d", "/usr/lib/libmpv.so.2")
    for name in ("pepite", "pepite-desktop"):
        check_linkage(name, evidence("readelf", "-d", str(package / "usr/bin" / name)))


if __name__ == "__main__":
    audit(Path(sys.argv[1]))
