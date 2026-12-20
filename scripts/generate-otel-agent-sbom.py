#!/usr/bin/env python3
"""Build a CycloneDX BOM for the bundled OTel Java agent from its license report.

The OpenTelemetry Java agent jar carries META-INF/licenses/licenses.md, which
lists the shaded dependencies and their licenses. This script turns that
authoritative report into a CycloneDX 1.6 component inventory. It does not
invent dependency edges between shaded libraries; the agent itself is the
parent of every component.
"""

from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import re
import uuid
import zipfile
from pathlib import Path
from urllib.parse import quote

AGENT_NAME = "opentelemetry-javaagent"
AGENT_VERSION = "2.34.0"
AGENT_PURL = "pkg:maven/io.opentelemetry.javaagent/opentelemetry-javaagent@2.34.0"
LICENSE_REPORT = "META-INF/licenses/licenses.md"
SECTION_LICENSES = {
    "Apache License, Version 2.0": "Apache-2.0",
    "MIT License": "MIT",
    "The 3-Clause BSD License": "BSD-3-Clause",
    "Dependency License Report": None,
}
ENTRY = re.compile(
    r"^\*\*\d+\*\* \*\*Group:\*\* `(?P<group>[^`]+)` "
    r"\*\*Name:\*\* `(?P<name>[^`]+)` \*\*Version:\*\* `(?P<version>[^`]+)`"
)


def parse_license_report(text: str) -> list[dict[str, object]]:
    section: str | None = None
    components: dict[tuple[str, str, str], set[str]] = {}
    for line in text.splitlines():
        if line.startswith("## "):
            heading = line[3:].strip()
            if heading not in SECTION_LICENSES:
                raise SystemExit(f"unmapped license section: {heading}")
            section = SECTION_LICENSES[heading]
            continue
        match = ENTRY.match(line)
        if not match:
            continue
        if section is None:
            raise SystemExit("dependency entry without a license section")
        key = (match.group("group"), match.group("name"), match.group("version"))
        components.setdefault(key, set()).add(section)
    if not components:
        raise SystemExit("no dependencies found in the OTel agent license report")
    result = []
    for (group, name, version), licenses in sorted(components.items()):
        purl = f"pkg:maven/{quote(group, safe='.')}/{quote(name, safe='-._~')}@{quote(version, safe='-._~+')}"
        result.append(
            {
                "type": "library",
                "bom-ref": purl,
                "group": group,
                "name": name,
                "version": version,
                "licenses": [
                    {"license": {"id": license_id}} for license_id in sorted(licenses)
                ],
                "purl": purl,
            }
        )
    return result


def timestamp() -> str:
    epoch = __import__("os").environ.get("SOURCE_DATE_EPOCH")
    if epoch:
        moment = datetime.datetime.fromtimestamp(int(epoch), tz=datetime.UTC)
    else:
        moment = datetime.datetime.now(tz=datetime.UTC)
    return moment.replace(microsecond=0).isoformat().replace("+00:00", "Z")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--jar", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()

    jar_bytes = args.jar.read_bytes()
    digest = hashlib.sha256(jar_bytes).hexdigest()
    with zipfile.ZipFile(args.jar) as archive:
        report = archive.read(LICENSE_REPORT).decode("utf-8")
    components = parse_license_report(report)
    root_ref = f"purl:{AGENT_PURL}"
    serial = uuid.uuid5(uuid.NAMESPACE_URL, f"{AGENT_PURL}:{digest}")
    bom = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.6",
        "serialNumber": f"urn:uuid:{serial}",
        "version": 1,
        "metadata": {
            "timestamp": timestamp(),
            "tools": {
                "components": [
                    {
                        "type": "application",
                        "name": "engine-otel-agent-sbom",
                        "version": "0.1.0",
                    }
                ]
            },
            "component": {
                "type": "application",
                "bom-ref": root_ref,
                "name": AGENT_NAME,
                "version": AGENT_VERSION,
                "description": "OpenTelemetry Java agent bundled by Engine",
                "licenses": [{"license": {"id": "Apache-2.0"}}],
                "purl": AGENT_PURL,
                "hashes": [{"alg": "SHA-256", "content": digest}],
            },
        },
        "components": components,
        "dependencies": [
            {
                "ref": root_ref,
                "dependsOn": [component["bom-ref"] for component in components],
            }
        ],
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(bom, indent=2) + "\n")
    print(f"wrote {args.output} with {len(components)} components")


if __name__ == "__main__":
    main()
