"""Compile Lite's locked dependencies without running the app's Tauri build."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

TAURI = Path(__file__).resolve().parents[1] / "src-tauri"
PACKAGE = "tw-precompile"


def workspace(dest):
    # A different package AND library name are essential. Cargo can otherwise
    # reuse the empty build script for the real app in the shared target dir.
    for filename in ["Cargo.toml", "Cargo.lock"]:
        text = (TAURI / filename).read_text(encoding="utf-8")
        name = 'name = "thinkwatch-lite"'
        if text.count(name) != 1:
            raise ValueError(f"Expected one Lite package in {filename}")
        text = text.replace(name, f'name = "{PACKAGE}"')
        if filename == "Cargo.toml":
            lib = 'name = "thinkwatch_lite_lib"'
            if text.count(lib) != 1:
                raise ValueError("Expected one Lite library")
            text = text.replace(lib, 'name = "tw_precompile_lib"')
        (dest / filename).write_text(text, encoding="utf-8")
    shutil.copytree(TAURI / "crates", dest / "crates", ignore=shutil.ignore_patterns("target"))
    (dest / "src").mkdir()
    (dest / "src/lib.rs").touch()
    # Keep the build-dependency graph. Never create a placeholder Core binary.
    (dest / "build.rs").write_text("fn main() {}\n", encoding="utf-8")


def compile_dependencies(mode, target, deadline=None):
    env = os.environ.copy()
    env.pop("GH_TOKEN", None)
    env.setdefault("CARGO_TARGET_DIR", str(TAURI / "target"))
    if mode == "release":
        # Match the native Tauri CLI build. CI instead uses host debug profiles
        # without an explicit triple or the custom protocol.
        if target == "aarch64-apple-darwin":
            config = json.loads((TAURI / "tauri.conf.json").read_text(encoding="utf-8"))
            env["MACOSX_DEPLOYMENT_TARGET"] = config["bundle"]["macOS"]["minimumSystemVersion"]
        commands = [["build", "--release", "--target", target, "--features", "tauri/custom-protocol"]]
    elif mode == "ci":
        commands = [["check", "--tests"], ["test", "--no-run"]]
    else:
        raise ValueError("Expected ci or release")
    print(f"Compiling {mode} dependencies for {target}", flush=True)
    with tempfile.TemporaryDirectory(prefix="lite-deps-") as temp:
        workspace(Path(temp))
        for command in commands:
            timeout = None if deadline is None else max(0, deadline - time.monotonic())
            subprocess.run(["cargo", *command, "--locked", "--lib", "-p", PACKAGE],
                           cwd=temp, env=env, check=True, timeout=timeout)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target")
    compile_dependencies("release", parser.parse_args().target)
