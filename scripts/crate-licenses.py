#!/usr/bin/env python3
import json
import pathlib
import subprocess
import sys

root = pathlib.Path(__file__).resolve().parent.parent
host = next(
    line.split(": ", 1)[1]
    for line in subprocess.check_output(["rustc", "-vV"], text=True).splitlines()
    if line.startswith("host: ")
)
metadata = json.loads(
    subprocess.check_output(
        [
            "cargo",
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--filter-platform",
            host,
            "--manifest-path",
            str(root / "Cargo.toml"),
        ]
    )
)
packages = {package["id"]: package for package in metadata["packages"]}
nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
own = set(metadata["workspace_members"])

pending = [key for key in own if packages[key]["name"] == "raica-app"]
linked = set()
while pending:
    key = pending.pop()
    if key in linked:
        continue
    linked.add(key)
    pending.extend(
        dependency["pkg"]
        for dependency in nodes[key]["deps"]
        if any(kind["kind"] is None for kind in dependency["dep_kinds"])
    )


def license_files(package):
    folder = pathlib.Path(package["manifest_path"]).parent
    found = {
        path
        for pattern in ("LICEN[SC]E*", "COPYING*", "NOTICE*", "UNLICENSE*")
        for path in folder.glob(pattern)
        if path.is_file()
    }
    if package["license_file"]:
        found.add((folder / package["license_file"]).resolve())
    return sorted(found)


crates = []
texts = {}
for package in sorted((packages[key] for key in linked - own), key=lambda p: (p["name"], p["version"])):
    label = f"{package['name']} {package['version']}"
    expression = package["license"] or "see the license file"
    crates.append(f"{label}: {expression} ({package['repository'] or 'crates.io'})")
    for path in license_files(package):
        text = path.read_text(errors="replace").strip()
        texts.setdefault(text, []).append(f"{label} ({path.name})")

out = sys.stdout
out.write("Rust crates built into Raica\n\n")
out.write("\n".join(crates) + "\n")
for text, users in texts.items():
    out.write("\n" + "=" * 72 + "\n" + "\n".join(users) + "\n" + "=" * 72 + "\n\n" + text + "\n")
