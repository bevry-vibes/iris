#!/usr/bin/env python3
"""Generate flatpak/cargo-sources.json from gtk/Cargo.lock using only the Python stdlib."""
import json
import tomllib
from pathlib import Path

root = Path(__file__).resolve().parent.parent
lock = tomllib.loads((root / "gtk/Cargo.lock").read_text())
sources = []
for package in lock["package"]:
    if "source" not in package:
        continue
    if package["source"] != "registry+https://github.com/rust-lang/crates.io-index":
        raise SystemExit(f"Unsupported Cargo source: {package['source']}")
    name, version, checksum = package["name"], package["version"], package["checksum"]
    dest = f"cargo/vendor/{name}-{version}"
    sources.append(
        {
            "type": "archive",
            "archive-type": "tar-gzip",
            "url": f"https://static.crates.io/crates/{name}/{name}-{version}.crate",
            "sha256": checksum,
            "dest": dest,
        }
    )
    sources.append(
        {
            "type": "inline",
            "contents": json.dumps({"package": checksum, "files": {}}),
            "dest": dest,
            "dest-filename": ".cargo-checksum.json",
        }
    )
sources.append(
    {
        "type": "inline",
        "contents": '[source.vendored-sources]\ndirectory = "cargo/vendor"\n\n[source.crates-io]\nreplace-with = "vendored-sources"\n',
        "dest": "cargo",
        "dest-filename": "config",
    }
)
out = root / "flatpak/cargo-sources.json"
out.write_text(json.dumps(sources, indent=2) + "\n")
print(f"wrote {out} ({len(sources) // 2} crates)")
