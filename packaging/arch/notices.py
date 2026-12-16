import json
import subprocess
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LICENSES = Path(__file__).with_name("licenses")
UPSTREAM = {
    ("harfrust", "0.5.2"): "harfrust.txt",
    ("taffy", "0.16.1"): "taffy.txt",
    ("zed-xim-ctext", "0.3.0"): "xim.txt",
    ("zed-xim-parser", "0.3.0"): "xim.txt",
}


def cargo(*args):
    return subprocess.check_output(["cargo", *args, "--locked", "--color", "never"], cwd=ROOT / "native", text=True)


def notices(package):
    source = Path(package["manifest_path"]).parent
    files = [p for p in source.iterdir() if p.is_file() and p.name.upper().startswith(
        ("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE"))]
    if package["license_file"]:
        files.append(source / package["license_file"])
    key = package["name"], package["version"]
    if not files:
        if key in UPSTREAM:
            files.append(LICENSES / UPSTREAM[key])
        elif key == ("seahash", "4.1.0"):
            # SeaHash declares MIT and names its authors but publishes no standalone license.
            authors = ", ".join(package["authors"])
            license_text = (ROOT / "LICENSE").read_text()
            grant = license_text[license_text.index("Permission is hereby granted"):]
            yield f"SeaHash (MIT)\nAuthors listed by SeaHash: {authors}\n\n{grant}"
            return
        elif "Apache-2.0" in package["license"].replace("/", " OR ").split(" OR "):
            files.append(ROOT / "src/pepite/web/third_party/hls.js/Apache-2.0.txt")
        else:
            raise SystemExit(f"Missing license for {key}")
    for path in sorted(set(files)):
        yield path.read_text().strip()


def main():
    tree = cargo("tree", "--edges", "normal", "--prefix", "none", "--format", "{p}")
    wanted = {tuple(line.split()[:2]) for line in tree.splitlines()}
    data = json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", "x86_64-unknown-linux-gnu"))
    texts = defaultdict(list)
    for package in data["packages"]:
        name = package["name"], "v" + package["version"]
        if name not in wanted:
            continue
        wanted.remove(name)
        if package["id"] == data["resolve"]["root"]:
            continue
        for text in notices(package):
            texts[text].append(f"{' '.join(name)} ({package['license']})")
    if wanted:
        raise SystemExit(f"Missing crate metadata for {sorted(wanted)}")
    for text, crates in sorted(texts.items(), key=lambda entry: entry[1]):
        print(*sorted(crates), sep="\n")
        print(f"\n{text}\n")


if __name__ == "__main__":
    main()
