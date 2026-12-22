# /// script
# requires-python = ">=3.10"
# dependencies = ["jsonschema>=4.22,<5"]
# ///
"""Check one draft sidecar and print the suggested plays. No video needed."""

import json
import sys
from pathlib import Path

from jsonschema import Draft202012Validator

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "src"))
from pepite.clip_format import read

if len(sys.argv) != 2:
    sys.exit("Usage: uv run --script read.py CLIP.pepite.json")

schema = json.loads(Path(__file__).with_name("schema.json").read_text())
clip = json.loads(Path(sys.argv[1]).read_text())
for error in Draft202012Validator(schema).iter_errors(clip):
    sys.exit(f"{error.json_path}: {error.message}")

try:
    print("\n".join(read(clip)))
except ValueError as error:
    sys.exit(str(error))
