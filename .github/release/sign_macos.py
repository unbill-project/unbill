"""Sign and notarize a stable build on an ephemeral GitHub macOS runner."""

import base64
from contextlib import contextmanager
import json
import os
from pathlib import Path
import plistlib
import re
import secrets
import shutil
import subprocess
import tarfile
import tempfile

from release import DMG, TOOLS, manifest, version

TEAM = "BB577FKUK4"
BUNDLE_ID = "computer.unbill.apple"
REQUIREMENT = f'anchor apple generic and certificate leaf[subject.OU] = "{TEAM}"'


def run(*args):
    # Never include command arguments in exceptions. Security takes passwords as arguments.
    result = subprocess.run(args, stdout=subprocess.PIPE, text=True)
    if result.returncode:
        raise RuntimeError(f"{args[0]} failed with exit code {result.returncode}")
    return result.stdout.strip()


def required(name):
    value = os.environ.pop(name, "")
    if not value:
        raise ValueError(f"Set {name} in the macos-signing environment")
    return value


@contextmanager
def credentials(work):
    p12 = work / "certificate.p12"
    api_key = work / "AuthKey.p8"
    keychain = work / "signing.keychain-db"
    password = secrets.token_hex(32)
    certificate = required("MACOS_CERTIFICATE_P12_BASE64")
    passphrase = required("MACOS_CERTIFICATE_PASSWORD")
    api_key_data = required("APPLE_API_KEY_P8_BASE64")
    key_id = required("APPLE_API_KEY_ID")
    issuer = required("APPLE_API_ISSUER_ID")
    p12.write_bytes(base64.b64decode(certificate, validate=True))
    api_key.write_bytes(base64.b64decode(api_key_data, validate=True))
    run("security", "create-keychain", "-p", password, keychain)
    try:
        run("security", "set-keychain-settings", "-lut", "7200", keychain)
        run("security", "unlock-keychain", "-p", password, keychain)
        run("security", "import", p12, "-k", keychain, "-P", passphrase, "-T", "/usr/bin/codesign")
        p12.unlink()
        run("security", "set-key-partition-list", "-S", "apple-tool:,apple:,codesign:",
            "-s", "-k", password, keychain)
        identities = run("security", "find-identity", "-v", "-p", "codesigning", keychain)
        ids = re.findall(rf'([0-9A-F]{{40}}) "Developer ID Application: .* \({TEAM}\)"', identities)
        if len(ids) != 1:
            raise ValueError(f"Expected one valid Developer ID Application identity for {TEAM}")
        yield ["--keychain", keychain, "--sign", ids[0]], [
            "--key", api_key, "--key-id", key_id, "--issuer", issuer,
        ]
    finally:
        run("security", "delete-keychain", keychain)


def notarize(path, auth):
    print(f"Submitting {path.name} for notarization", flush=True)
    result = json.loads(run("xcrun", "notarytool", "submit", path, *auth, "--wait",
                            "--timeout", "30m", "--output-format", "json", "--no-progress"))
    status = result.get("status", "unknown")
    print(f'Submission {result.get("id")} returned {status}', flush=True)
    if status != "Accepted":
        raise ValueError(f"Apple notarization failed ({status})")


def sign(path, identity, *options):
    run("codesign", "--force", *identity, "--timestamp", *options, path)
    run("codesign", "--verify", "--strict", "--verbose=2", "-R=" + REQUIREMENT, path)


def staple(path):
    run("xcrun", "stapler", "staple", path)
    run("xcrun", "stapler", "validate", path)
    run("codesign", "--verify", "--strict", "--deep", "-R=" + REQUIREMENT, path)


def package(tag, source, dest, work, identity, auth):
    # The Catalyst framework is linked statically. Sign the outer app once.
    stage = work / "stage"
    stage.mkdir()
    app = stage / "Unbill.app"
    run("ditto", "-x", "-k", source / "Unbill.app.zip", stage)
    with (app / "Contents/Info.plist").open("rb") as f:
        info = plistlib.load(f)
    if info["CFBundleIdentifier"] != BUNDLE_ID:
        raise ValueError("Unexpected application bundle identifier")
    version(tag, info["CFBundleShortVersionString"])
    sign(app, identity, "--options", "runtime")

    # Notarize the exact same executables that will be served raw and in tarballs.
    tools = stage / "tools"
    tools.mkdir()
    for name in TOOLS:
        binary = tools / name
        shutil.copyfile(source / f"{name}-macos-aarch64", binary)
        binary.chmod(0o755)
        sign(binary, identity, "--options", "runtime", "--identifier", "computer." + name.replace("-", "."))
    submission = work / "unbill.zip"
    run("ditto", "-c", "-k", stage, submission)
    notarize(submission, auth)
    staple(app)
    run("spctl", "--assess", "--type", "execute", "--verbose=4", app)

    dest.mkdir()
    for name in TOOLS:
        raw = dest / f"{name}-macos-aarch64"
        (tools / name).rename(raw)
        with tarfile.open(dest / (raw.name + ".tar.gz"), "w:gz") as archive:
            archive.add(raw, arcname=name)
    tools.rmdir()
    (stage / "Applications").symlink_to("/Applications")
    image = dest / DMG
    run("hdiutil", "create", "-volname", "Unbill", "-srcfolder", stage, "-format", "UDZO", image)
    sign(image, identity, "--identifier", BUNDLE_ID + ".dmg")
    notarize(image, auth)
    staple(image)
    run("hdiutil", "verify", image)
    run("spctl", "--assess", "--type", "open", "--context", "context:primary-signature", image)
    return manifest(tag, info["CFBundleVersion"], dest)


if __name__ == "__main__":
    tag = os.environ["GITHUB_REF_NAME"]
    version(tag)
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"]) as directory:
        work = Path(directory)
        with credentials(work) as (identity, auth):
            result = package(tag, Path("unsigned"), Path("signed"), work, identity, auth)
    with open(os.environ["GITHUB_OUTPUT"], "a") as output:
        print("manifest=" + json.dumps(result, separators=(",", ":")), file=output)
