"""Assemble a macOS bundle from the target-specific Cargo metadata on stdin."""

import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import sys


def assemble(app, target, metadata):
    project = next(p for p in metadata["packages"] if p["id"] == metadata["resolve"]["root"])
    version = project["version"].split("-")[0].split("+")[0]
    template = Path(__file__).with_name("Info.plist.in").read_text(encoding="utf-8")
    plist = template.replace("@VERSION@", version).replace(
        "@BUILD@", os.environ.get("GITHUB_RUN_NUMBER", "1")
    ).replace("@MINIMUM@", os.environ["MACOSX_DEPLOYMENT_TARGET"])
    contents = app / "Contents"
    binary = contents / "MacOS" / "GitTools"
    resources = contents / "Resources"
    notices = resources / "licenses"
    binary.parent.mkdir(parents=True)
    notices.mkdir(parents=True)
    binary_source = Path(metadata["target_directory"]) / target / "release" / project["name"]
    shutil.copyfile(binary_source, binary)
    binary.chmod(0o755)
    (contents / "Info.plist").write_bytes(plistlib.dumps(plistlib.loads(plist.encode())))
    # Preserve relative links in the bundled README and user guide.
    for path in ("README.md", "LICENSE", "assets/gittools.png", "docs/usage.md"):
        destination = resources / path
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, destination)
    shutil.copytree("docs/screenshots", resources / "docs/screenshots")
    # Some published crates omit the workspace-level license files.
    for license_file in Path(__file__).with_name("licenses").iterdir():
        if license_file.is_file():
            shutil.copyfile(license_file, notices / license_file.name)
    index = []
    for package in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
        if not package["source"]:
            continue
        key = package["name"] + "-" + package["version"]
        record = [key, package["license"] or "", package["repository"] or ""]
        if package["name"].startswith("accesskit"):
            record.append("accesskit-APACHE.txt")
        elif package["name"] in ("block2", "dispatch", "dispatch2") or package["name"].startswith("objc"):
            record.append("objc2-MIT.txt")
        index.append("    ".join(record))
        root = Path(package["manifest_path"]).parent
        for file in root.iterdir():
            if file.is_file() and re.match(r"licen[sc]e|copying|notice|copyright", file.name, re.I):
                shutil.copyfile(file, notices / f"{key}-{file.name}.txt")
    (notices / "dependencies.txt").write_text("\n".join(index) + "\n", encoding="utf-8")


if __name__ == "__main__":
    assemble(Path(sys.argv[1]), sys.argv[2], json.load(sys.stdin))
