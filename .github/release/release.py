"""Validate the signed release and update the existing Homebrew tap in place."""

import hashlib
import json
import os
from pathlib import Path
import re
import sys
import tomllib

TOOLS = ("unbill-cli", "unbill-tui", "unbill-daemon")
DMG = "unbill-macos-aarch64.dmg"
MAC_FILES = (DMG,) + tuple(
    f"{tool}-macos-aarch64{suffix}" for tool in TOOLS for suffix in ("", ".tar.gz")
)
DOWNLOAD = "https://github.com/unbill-project/unbill/releases/download"


def version(tag, expected=None):
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
        raise ValueError(f"Expected a stable version tag, got {tag!r}")
    if expected is not None and tag[1:] != expected:
        raise ValueError(f"Tag {tag} does not match version {expected}")
    return tag[1:]


def manifest(tag, build, directory):
    if not re.fullmatch(r"[0-9]+(?:\.[0-9]+){0,2}", build):
        raise ValueError("Invalid CFBundleVersion")
    hashes = {}
    for name in MAC_FILES:
        path = directory / name
        if path.is_symlink() or not path.is_file() or not path.stat().st_size:
            raise ValueError(f"Missing or invalid signed artifact {name}")
        with path.open("rb") as f:
            hashes[name] = hashlib.file_digest(f, "sha256").hexdigest()
    return {"version": version(tag), "build": build, "sha256": hashes}


def verify(tag, signed, directory):
    if signed != manifest(tag, signed["build"], directory):
        raise ValueError("Release files differ from the signed macOS manifest")
    if set(p.name for p in directory.glob("unbill*-macos-aarch64*")) != set(MAC_FILES):
        raise ValueError("Unexpected macOS release files")


def digests(tag, signed, latest):
    version(tag, signed["version"])
    if latest["tag_name"] != tag or latest["draft"] or latest["prerelease"]:
        raise ValueError(f"{tag} is not the latest stable release")
    if set(signed["sha256"]) != set(MAC_FILES):
        raise ValueError("Incomplete signing manifest")
    assets = {a["name"]: a for a in latest["assets"]}
    hashes = {}
    for name in (*MAC_FILES, *(f"{tool}-linux-x86_64.tar.gz" for tool in TOOLS)):
        asset = assets.get(name, {})
        digest = asset.get("digest") or ""
        if asset.get("state") != "uploaded" or not re.fullmatch(r"sha256:[0-9a-f]{64}", digest):
            raise ValueError(f"Missing release asset or digest for {name}")
        hashes[name] = digest.removeprefix("sha256:")
        if name in MAC_FILES and hashes[name] != signed["sha256"][name]:
            raise ValueError(f"Published digest mismatch for {name}")
    return hashes


def replace_once(text, pattern, replacement):
    text, count = re.subn(pattern, replacement, text, flags=re.MULTILINE)
    if count != 1:
        raise ValueError(f"Expected exactly one match in the tap for {pattern}")
    return text


def update_formula(text, tool, tag, hashes):
    # Only replace the release blocks. Preserve service, tests and dependencies.
    for platform in ("macos-aarch64", "linux-x86_64"):
        name = f"{tool}-{platform}.tar.gz"
        old = (rf'^      url "{re.escape(DOWNLOAD)}/v[0-9.]+/{tool}-{platform}(?:-signed)?\.tar\.gz"\n'
               r'      sha256 "[0-9a-f]{64}"(?:\n      revision [0-9]+)?$')
        new = f'      url "{DOWNLOAD}/{tag}/{name}"\n      sha256 "{hashes[name]}"'
        text = replace_once(text, old, new)
    return text


def update_cask(text, signed):
    bundle = f'{signed["version"]},{signed["build"]}'
    text = replace_once(text, r'^  version "[0-9.,]+"$', f'  version "{bundle}"')
    text = replace_once(text, r'^  sha256 "[0-9a-f]{64}"$', f'  sha256 "{signed["sha256"][DMG]}"')
    # 0.0.10 used a separate signed reissue. Future tags sign the canonical DMG.
    text = text.replace("unbill-macos-aarch64-signed.dmg", DMG)
    if DOWNLOAD + "/v#{version.csv.first}/" + DMG not in text:
        raise ValueError("Unexpected cask URL")
    return text


def update_tap(root, tag, signed, latest, packages, update_app):
    hashes = digests(tag, signed, latest)
    if not isinstance(packages, list) or not set(packages).issubset(TOOLS):
        raise ValueError("Unsupported Homebrew packages")
    updates = {}
    if update_app:
        cask = root / "Casks/unbill.rb"
        updates[cask] = update_cask(cask.read_text(), signed)
    for tool in packages:
        path = root / "Formula" / f"{tool}.rb"
        updates[path] = update_formula(path.read_text(), tool, tag, hashes)
    for path, text in updates.items():
        if path.is_symlink() or not path.resolve().is_relative_to(root.resolve()):
            raise ValueError(f"Invalid tap file {path}")
        path.write_text(text)


if __name__ == "__main__":
    tag = os.environ["GITHUB_REF_NAME"]
    if sys.argv[1:] == ["check-tag"]:
        workspace = tomllib.loads(Path("Cargo.toml").read_text())["workspace"]
        version(tag, workspace["package"]["version"])
    elif sys.argv[1:] == ["verify"]:
        verify(tag, json.loads(os.environ["MACOS_MANIFEST"]), Path("dist"))
    elif sys.argv[1:] == ["homebrew"]:
        update_tap(Path("tap"), tag, json.loads(os.environ["MACOS_MANIFEST"]),
                   json.load(sys.stdin), json.loads(os.environ["PACKAGES"]),
                   os.environ["UPDATE_CASK"] == "true")
    else:
        raise SystemExit("Expected check-tag, verify or homebrew")
