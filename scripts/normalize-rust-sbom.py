#!/usr/bin/env python3
"""Normalize cargo-cyclonedx output for a release SBOM.

cargo-cyclonedx records workspace crates with absolute source paths and emits
Cargo binary-target components with download_url queries. A release SBOM should
not expose the build machine's checkout path. This script rewrites local
bom-refs and purls to stable package identities and removes the auxiliary
binary-target components.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path


def stable_purl(purl: str) -> str:
    return purl.split("?", 1)[0].split("#", 1)[0]


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--input", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()

    bom = json.loads(args.input.read_text())
    metadata_component = bom["metadata"]["component"]
    removed = {
        component["bom-ref"]
        for component in metadata_component.get("components", [])
        if component.get("bom-ref")
    }
    replacements = {}

    old_root_ref = metadata_component["bom-ref"]
    metadata_component["bom-ref"] = stable_purl(metadata_component["purl"])
    metadata_component["purl"] = stable_purl(metadata_component["purl"])
    metadata_component.pop("components", None)
    replacements[old_root_ref] = metadata_component["bom-ref"]

    for component in bom.get("components", []):
        if component["bom-ref"].startswith("path+"):
            new_ref = stable_purl(component["purl"])
            replacements[component["bom-ref"]] = new_ref
            component["bom-ref"] = new_ref
            component["purl"] = stable_purl(component["purl"])

    collisions = {}
    for component in bom.get("components", []):
        collisions[component["bom-ref"]] = collisions.get(component["bom-ref"], 0) + 1
    duplicate_refs = [ref for ref, count in collisions.items() if count > 1]
    if duplicate_refs:
        raise SystemExit(f"duplicate component refs after normalization: {duplicate_refs}")

    dependencies = []
    for dependency in bom.get("dependencies", []):
        if dependency["ref"] in removed:
            continue
        dependency["ref"] = replacements.get(dependency["ref"], dependency["ref"])
        dependency["dependsOn"] = [
            replacements.get(ref, ref)
            for ref in dependency.get("dependsOn", [])
            if ref not in removed
        ]
        dependencies.append(dependency)
    bom["dependencies"] = dependencies

    rendered = json.dumps(bom, indent=2) + "\n"
    if "/home/" in rendered or "path+" in rendered or "download_url=file" in rendered:
        raise SystemExit("absolute build paths or local download URLs remain after normalization")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(rendered)
    print(
        f"normalized {len(bom.get('components', []))} components, "
        f"removed {len(removed)} binary-target components"
    )


if __name__ == "__main__":
    main()
