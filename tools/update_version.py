"""Carry the app's version from package.json to the files that repeat it.

package.json's `version` is the one to change. This writes it to src-tauri/tauri.conf.json (the
version the app reports), src-tauri/Cargo.toml and its entry in Cargo.lock, package-lock.json,
pyproject.toml and uv.lock, and regenerates docs/spec/reference/config-keys.md, which lists it.
Every file is read and checked before any is written, so a file it cannot read or update stops
the run with none of them changed. A file that already holds the version is left as it is.
`npm run dev`, `npm run build` and `npm run release` run it first (docs/readme_build.md).
"""
import os
import json
import re
import subprocess
import sys
import tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
# The first `version = "…"` line: [package]'s in Cargo.toml, [project]'s in pyproject.toml.
FIRST_VERSION_LINE = re.compile(r'(?m)^(version = ")[^"]+(")')


def read(path):
    with open(path, "r", encoding="utf-8") as f:
        return f.read()


def write_if_changed(path, text, updated):
    """Write updated to path when it differs from text, the file as read; say whether it did."""
    if updated == text:
        return False
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(updated)
    return True


def set_first_version(text, version):
    return FIRST_VERSION_LINE.sub(rf'\g<1>{version}\g<2>', text, count=1)


def set_locked_version(text, name, version):
    """Cargo.lock with the version of its entry for the workspace's package `name`."""
    entry = re.compile(rf'(?m)^(\[\[package\]\]\nname = "{re.escape(name)}"\nversion = ")[^"]+(")$')
    updated, found = entry.subn(rf'\g<1>{version}\g<2>', text)
    if found != 1:
        raise SystemExit(f'Cargo.lock has {found} entries for the package {name}; expected one')
    return updated


def json_file(path, change, indent):
    """(path, text, updated) for a JSON file, laid out as its tool writes it."""
    text = read(path)
    data = json.loads(text)
    change(data)
    return path, text, json.dumps(data, indent=indent, ensure_ascii=False) + "\n"


def tauri_conf_file(root, version):
    def change(conf):
        conf["version"] = version
    return json_file(os.path.join(root, "src-tauri", "tauri.conf.json"), change, 4)


def cargo_files(root, version):
    """src-tauri/Cargo.toml's version, and Cargo.lock's entry for it: CI builds with --locked."""
    manifest_path, lock_path = os.path.join(root, "src-tauri", "Cargo.toml"), os.path.join(root, "Cargo.lock")
    manifest, lock = read(manifest_path), read(lock_path)
    updated_manifest = set_first_version(manifest, version)
    package = tomllib.loads(updated_manifest)["package"]
    if package["version"] != version:
        raise SystemExit(f"{manifest_path}: the first version line is not [package]'s")
    return [(manifest_path, manifest, updated_manifest),
            (lock_path, lock, set_locked_version(lock, package["name"], version))]


def package_lock_file(root, version):
    """package-lock.json repeats the root package's version at its top and under packages[""]."""
    def change(lock):
        lock["version"] = version
        lock["packages"][""]["version"] = version
    # npm's own layout: two spaces, and a newline at the end.
    return json_file(os.path.join(root, "package-lock.json"), change, 2)


def pyproject_file(root, version):
    path = os.path.join(root, "pyproject.toml")
    text = read(path)
    return path, text, set_first_version(text, version)


def version_files(root, version):
    """(path, text as read, text to write) for every file that repeats the version."""
    return [tauri_conf_file(root, version), *cargo_files(root, version), package_lock_file(root, version),
            pyproject_file(root, version)]


def write_files(files):
    """Write the files whose text changed; return their paths."""
    return [path for path, text, updated in files if write_if_changed(path, text, updated)]


def update_versions(root=ROOT):
    with open(os.path.join(root, "package.json"), "r", encoding="utf-8") as f:
        version = json.load(f)["version"]

    written = write_files(version_files(root, version))

    # uv.lock records pyproject.toml's version, so relock when it changed.
    if os.path.join(root, "pyproject.toml") in written:
        subprocess.run(["uv", "lock"], cwd=root, check=True)

    # docs/spec/reference/config-keys.md lists VERSION, and CI checks the catalog is current.
    subprocess.run([sys.executable, os.path.join(root, "tools", "spec_catalog.py"), "--write"], cwd=root, check=True)

    print(f"updated to version {version}")


if __name__ == "__main__":
    update_versions()
