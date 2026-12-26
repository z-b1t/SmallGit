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
    shutil.copyfile("README.md", resources / "README.md")
    index = []
    for package in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
        if not package["source"]:
            continue
        key = package["name"] + "-" + package["version"]
        index.append("    ".join((key, package["license"] or "", package["repository"] or "")))
        root = Path(package["manifest_path"]).parent
        for file in root.iterdir():
            if file.is_file() and re.match(r"licen[sc]e|copying|notice|copyright", file.name, re.I):
                shutil.copyfile(file, notices / f"{key}-{file.name}.txt")
    (notices / "dependencies.txt").write_text("\n".join(index) + "\n", encoding="utf-8")


if __name__ == "__main__":
    assemble(Path(sys.argv[1]), sys.argv[2], json.load(sys.stdin))
