"""Stage a verified Core tag build while its other platforms are still running.

Only the official Core release workflow on a tag push is eligible. The publish
job independently compares every build input with the public Release.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import time
import zipfile

from precompile import compile_dependencies

ROOT = Path(__file__).resolve().parents[1]
REPO = "ThinkWatchProject/ThinkWatch-Core"
ASSETS = {
    "aarch64-apple-darwin": "twcore-aarch64-apple-darwin",
    "x86_64-unknown-linux-gnu": "twcore-x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu": "twcore-aarch64-unknown-linux-gnu",
    "x86_64-pc-windows-msvc": "twcore-x86_64-pc-windows-msvc.exe",
    "aarch64-pc-windows-msvc": "twcore-aarch64-pc-windows-msvc.exe",
}


def pin(lock):
    # Some supported runners still use Python 3.10, without tomllib.
    packages = [s for s in lock.split("[[package]]") if '\nname = "tw-api"\n' in s]
    source = re.escape(f"git+https://github.com/{REPO}.git?tag=")
    match = len(packages) == 1 and re.search(
        rf'^source = "{source}(v\d+\.\d+\.\d+)#([0-9a-f]{{40}})"$', packages[0], re.M)
    if not match:
        raise ValueError("tw-api must pin a single Core release tag and commit")
    return match.groups()


class Unavailable(Exception):
    """Core may still be building, or an Actions download may be unavailable."""


def api(path, *, output=None, missing=False):
    # gh follows GitHub's artifact redirects without forwarding credentials.
    cmd = ["gh", "api", f"repos/{REPO}/{path}"]
    if output:
        cmd.append("--allow-escape-sequences")
    result = subprocess.run(cmd, stdout=output or subprocess.PIPE, stderr=subprocess.PIPE, timeout=120)
    if result.returncode and output and b"unknown flag" in result.stderr:
        # Older gh releases predate the escape-sequence filter.
        result = subprocess.run(cmd[:-1], stdout=output, stderr=subprocess.PIPE, timeout=120)
    if result.returncode:
        if missing and b"HTTP 404" in result.stderr:
            return None
        raise Unavailable(f"GitHub API request failed for {path}")
    return None if output else json.loads(result.stdout)


def check_tag(tag, sha):
    ref = api(f"git/ref/tags/{tag}")["object"]
    if ref["type"] == "tag":
        ref = api("git/tags/" + ref["sha"])["object"]
    if ref["type"] != "commit" or ref["sha"] != sha:
        raise ValueError(f"Core {tag} no longer points at the locked commit")


def published(tag):
    page = api(f"releases/tags/{tag}", missing=True)
    if page is None:
        return {}
    if page["tag_name"] != tag or page["draft"] or page["prerelease"]:
        raise ValueError(f"Expected stable Core {tag}")
    return {a["name"]: a["digest"] for a in page["assets"] if a["state"] == "uploaded"}


def candidate(tag, sha, asset):
    runs = api(f"actions/workflows/release.yml/runs?event=push&branch={tag}&head_sha={sha}")
    for run in runs["workflow_runs"]:
        if (run["event"] != "push" or run["path"] != ".github/workflows/release.yml"
                or run["head_branch"] != tag or run["head_sha"] != sha
                or run["head_repository"]["full_name"] != REPO):
            continue
        if run["conclusion"] not in (None, "success"):
            raise ValueError(f"Core {tag} release run {run['id']} ended with {run['conclusion']}")
        artifacts = api(f"actions/runs/{run['id']}/artifacts?per_page=100")["artifacts"]
        for artifact in artifacts:
            origin = artifact["workflow_run"]
            if (artifact["name"] == asset.removesuffix(".exe") and not artifact["expired"]
                    and origin["id"] == run["id"] and origin["head_sha"] == sha):
                return artifact
        break
    return None


def unpack(archive, digest, asset, dest):
    if digest != "sha256:" + hashlib.sha256(archive.read_bytes()).hexdigest():
        raise ValueError("Core artifact ZIP digest mismatch")
    with zipfile.ZipFile(archive) as z:
        for name, limit in [(asset, 256 << 20), (asset + ".sha256", 1024)]:
            if z.namelist().count(name) != 1 or not 0 < z.getinfo(name).file_size <= limit:
                raise ValueError(f"Expected one bounded {name} in Core artifact")
        binary = z.read(asset)
        checksum = hashlib.sha256(binary).hexdigest()
        if z.read(asset + ".sha256").decode("ascii").split() != [checksum, asset]:
            raise ValueError(f"Bad Core checksum for {asset}")
    # Never extract paths supplied by an archive. Linux artifacts also contain a tarball.
    (dest / "twcore").write_bytes(binary)
    (dest / "sum").write_text(f"{checksum}  {asset}\n", encoding="ascii")


def stage(tag, sha, asset, dest):
    ready = published(tag)
    if asset in ready and asset + ".sha256" in ready:
        return True  # fetch-core.sh takes the normal Release path
    item = candidate(tag, sha, asset)
    if item is None:
        return False
    archive = dest / "artifact.zip"
    with archive.open("wb") as output:
        api(f"actions/artifacts/{item['id']}/zip", output=output)
    unpack(archive, item["digest"], asset, dest)
    print(f"Using verified {asset} from Core release run {item['workflow_run']['id']}")
    return True


def record(target, output):
    asset = ASSETS[target]
    core = ROOT / "src-tauri/resources" / ("twcore.exe" if asset.endswith(".exe") else "twcore")
    output.mkdir(exist_ok=True)
    (output / (asset + ".input")).write_text(hashlib.sha256(core.read_bytes()).hexdigest(), encoding="ascii")


def verify(tag, directory):
    ready = published(tag)
    for asset in ASSETS.values():
        digest = (directory / (asset + ".input")).read_text(encoding="ascii")
        if asset not in ready or asset + ".sha256" not in ready:
            return False
        if not re.fullmatch("[0-9a-f]{64}", digest) or ready[asset] != "sha256:" + digest:
            raise ValueError(f"Bundled {asset} differs from published Core {tag}. Rebuild Lite.")
    print(f"All five Core inputs match the published {tag} binaries")
    return True


def wait_for(action, seconds=2400, on_wait=None):
    deadline = time.monotonic() + seconds
    while True:
        try:
            if action():
                return
        except (Unavailable, subprocess.TimeoutExpired) as exc:
            print(f"Core download unavailable ({type(exc).__name__}), checking again", flush=True)
        if time.monotonic() >= deadline:
            raise TimeoutError("Core release did not become available before the deadline")
        if on_wait is not None:
            # Spend the first wait compiling dependencies, then recheck the
            # tag and the actual artifact. Never let warmup count as success.
            try:
                on_wait(deadline)
            except (OSError, ValueError, subprocess.SubprocessError) as exc:
                print(f"Precompile unavailable ({type(exc).__name__}), continuing cold", flush=True)
            on_wait = None
            if time.monotonic() >= deadline:
                raise TimeoutError("Core release did not become available before the deadline")
            continue
        time.sleep(min(40, max(0, deadline - time.monotonic())))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    fetch = commands.add_parser("stage")
    fetch.add_argument("asset", choices=ASSETS.values())
    fetch.add_argument("temp", type=Path)
    commands.add_parser("record").add_argument("target", choices=ASSETS)
    commands.add_parser("verify")
    args = parser.parse_args()
    if args.command == "record":
        return record(args.target, ROOT / "dist")
    tag, sha = pin((ROOT / "src-tauri/Cargo.lock").read_text(encoding="utf-8"))

    def ready():
        check_tag(tag, sha)
        if args.command == "stage":
            return stage(tag, sha, args.asset, args.temp)
        return verify(tag, ROOT / "dist")

    mode = os.environ.get("TW_CORE_PREBUILD")
    if args.command == "stage" and mode:
        target = next(t for t, asset in ASSETS.items() if asset == args.asset)
        wait_for(ready, on_wait=lambda deadline: compile_dependencies(mode, target, deadline))
    else:
        wait_for(ready)


if __name__ == "__main__":
    main()
