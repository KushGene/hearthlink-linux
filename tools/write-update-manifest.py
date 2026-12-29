#!/usr/bin/env python3
"""Generate the HTTPS update feed from the exact artifacts uploaded by release CI.

This is an integrity catalog, not an independently signed update channel. Its trust
anchor is the project's GitHub release over HTTPS, like the GitHub API fallback.
"""
import argparse
import hashlib
import json
import re
from pathlib import Path


def extract_changelog(changelog_path: Path, version: str) -> tuple[str, str | None]:
    text = changelog_path.read_text(encoding="utf-8")
    headings = list(re.finditer(r"^##\s+(\S+)(?:\s.*)?$", text, flags=re.MULTILINE))
    target_idx = None
    for idx, match in enumerate(headings):
        if match.group(1) == version:
            target_idx = idx
            break
    if target_idx is None:
        raise ValueError(f"Version {version} not found in {changelog_path}")
    start = headings[target_idx].end()
    end = headings[target_idx + 1].start() if target_idx + 1 < len(headings) else len(text)
    body = text[start:end].strip()
    if not body:
        raise ValueError(f"Empty changelog section for version {version} in {changelog_path}")
    prev_version = None
    if target_idx + 1 < len(headings):
        candidate = headings[target_idx + 1].group(1)
        if re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", candidate):
            prev_version = candidate
    return body, prev_version


def release_notes(version: str, changelog_path: Path, repo: str = "KushGene/hearthlink-linux") -> str:
    body, prev_version = extract_changelog(changelog_path, version)
    if prev_version:
        return f"{body}\n\n**Full Changelog**: https://github.com/{repo}/compare/v{prev_version}...v{version}"
    return body


def manifest(version: str, directory: Path, changelog: Path | None = None) -> dict:
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("Expected a stable major.minor.patch version")
    names = [
        f"hearthlink-{version}-x86_64.tar.gz",
        "Hearthlink.amd64.deb",
        "Hearthlink.x86_64.rpm",
        f"Hearthlink-{version}-x86_64.AppImage",
        f"Hearthlink-{version}-x86_64.flatpak",
    ]
    assets = []
    for name in names:
        path = directory / name
        if not path.is_file() or path.is_symlink() or not 0 < path.stat().st_size <= 1024**3:
            raise ValueError(f"Missing, empty or oversized release artifact: {name}")
        with path.open("rb") as file:
            checksum = hashlib.file_digest(file, "sha256").hexdigest()
        assets.append({"name": name, "sha256": checksum, "size": path.stat().st_size})
    notes = extract_changelog(changelog, version)[0] if changelog is not None else "See the release page for the full changelog."
    return {"version": version, "notes": notes, "assets": assets}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version")
    parser.add_argument("directory", type=Path)
    parser.add_argument("--changelog", type=Path)
    parser.add_argument("--release-notes-out", type=Path)
    args = parser.parse_args()
    if args.release_notes_out and not args.changelog:
        parser.error("--release-notes-out requires --changelog")
    output = manifest(args.version, args.directory, changelog=args.changelog)
    (args.directory / "hearthlink-update.json").write_text(json.dumps(output, indent=2) + "\n", encoding="utf-8")
    if args.release_notes_out:
        args.release_notes_out.write_text(release_notes(args.version, args.changelog) + "\n", encoding="utf-8")
