#!/usr/bin/env python3
"""Fill a Bazel repository cache with what the first build of Rattle's Bazel module downloads.

Usage: python3 -I scripts/prefetch-bazel.py <rattle-checkout>/rattle <cache-dir>

Every file is checked against a hash that the checkout pins before it enters the cache:
the registry files against MODULE.bazel.lock, the module archives against the integrity of their
source.json, AnTT's crates against antt/Cargo.lock, and the Rust toolchain against MODULE.bazel.
Files already in the cache are not downloaded again. RUST_DIST names a mirror of
https://static.rust-lang.org/dist/ for the toolchain. The cache can then be copied to a machine
with a slow network and passed to Bazel with --repository_cache.
"""

import base64
import hashlib
import json
import os
import pathlib
import re
import sys
import tomllib
import urllib.request

# A mirror of the same files may stand in for it, since each file is checked against its pinned hash.
RUST_DIST = os.environ.get("RUST_DIST", "https://static.rust-lang.org/dist/")
# The Linux x86_64 parts of the toolchain that rules_rust fetches for this host.
RUST_HOST = "x86_64-unknown-linux-gnu"


def cached_path(cache: pathlib.Path, sha256: str) -> pathlib.Path:
    return cache / "content_addressable" / "sha256" / sha256 / "file"


def fetch(cache: pathlib.Path, url: str, sha256: str) -> pathlib.Path:
    target = cached_path(cache, sha256)
    if target.exists():
        return target
    with urllib.request.urlopen(url, timeout=120) as response:
        body = response.read()
    actual = hashlib.sha256(body).hexdigest()
    if actual != sha256:
        raise SystemExit(f"hash mismatch for {url}: expected {sha256}, got {actual}")
    target.parent.mkdir(parents=True, exist_ok=True)
    partial = target.with_suffix(".partial")
    partial.write_bytes(body)
    partial.rename(target)
    print(f"fetched {len(body):>10} {url}")
    return target


def sri_to_hex(integrity: str) -> str:
    algorithm, _, digest = integrity.partition("-")
    if algorithm != "sha256":
        raise SystemExit(f"unsupported integrity {integrity}")
    return base64.b64decode(digest).hex()


def registry_files(cache: pathlib.Path, lock: dict) -> dict[str, pathlib.Path]:
    sources = {}
    for url, sha256 in lock["registryFileHashes"].items():
        if sha256 == "not found":
            continue
        path = fetch(cache, url, sha256)
        if url.endswith("/source.json"):
            sources[url] = path
    return sources


def module_archives(cache: pathlib.Path, sources: dict[str, pathlib.Path]) -> None:
    """Each module's archive, with the patches and overlay files that its source.json lists."""
    for url, path in sources.items():
        source = json.loads(path.read_text())
        if source.get("type", "archive") != "archive":
            continue
        fetch(cache, source["url"], sri_to_hex(source["integrity"]))
        folder = url.removesuffix("/source.json")
        for name, integrity in source.get("patches", {}).items():
            fetch(cache, f"{folder}/patches/{name}", sri_to_hex(integrity))
        for name, integrity in source.get("overlay", {}).items():
            fetch(cache, f"{folder}/overlay/{name}", sri_to_hex(integrity))


def antt_crates(cache: pathlib.Path, rattle: pathlib.Path) -> None:
    rules = (rattle / "bazel" / "antt_src.bzl").read_text()
    table = rules.split("_THIRD_PARTY = {", 1)[1].split("\n}", 1)[0]
    names = set(re.findall(r'^\s*"([^"]+)":', table, re.MULTILINE))
    lock = tomllib.loads((rattle.parent / "antt" / "Cargo.lock").read_text())
    for package in lock["package"]:
        if package["name"] in names and "checksum" in package:
            name, version = package["name"], package["version"]
            url = f"https://static.crates.io/crates/{name}/{name}-{version}.crate"
            fetch(cache, url, package["checksum"])


def rust_toolchain(cache: pathlib.Path, rattle: pathlib.Path) -> None:
    module = (rattle / "MODULE.bazel").read_text()
    for name, sha256 in re.findall(r'"([^"]+\.tar\.gz)": "([0-9a-f]{64})"', module):
        if RUST_HOST in name:
            fetch(cache, RUST_DIST + name, sha256)


def main() -> None:
    if len(sys.argv) != 3:
        raise SystemExit(__doc__)
    rattle, cache = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
    lock = json.loads((rattle / "MODULE.bazel.lock").read_text())
    module_archives(cache, registry_files(cache, lock))
    antt_crates(cache, rattle)
    rust_toolchain(cache, rattle)


if __name__ == "__main__":
    main()
