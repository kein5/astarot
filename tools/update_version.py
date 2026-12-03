"""Carry the app's version from package.json to the files that repeat it.

package.json's `version` is the one to change. This writes it to src-tauri/tauri.conf.json (the
version the app reports), src-tauri/Cargo.toml and its entry in Cargo.lock, package-lock.json,
pyproject.toml and uv.lock, and regenerates docs/spec/reference/config-keys.md, which lists it.
A file that already holds the version is left as it is. `npm run dev`, `npm run build` and
`npm run release` run it first (docs/readme_build.md).
"""
import os
import json
import re
import tomllib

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


def rewrite(path, change):
    """Write change(text) to path when it differs from text; say whether it did."""
    text = read(path)
    return write_if_changed(path, text, change(text))


def set_first_version(text, version):
    return FIRST_VERSION_LINE.sub(rf'\g<1>{version}\g<2>', text, count=1)


def set_locked_version(text, name, version):
    """Cargo.lock with the version of its entry for the workspace's package `name`."""
    entry = re.compile(rf'(?m)^(\[\[package\]\]\nname = "{re.escape(name)}"\nversion = ")[^"]+(")$')
    updated, found = entry.subn(rf'\g<1>{version}\g<2>', text)
    if found != 1:
        raise SystemExit(f'Cargo.lock has {found} entries for the package {name}; expected one')
    return updated


def update_cargo(root, version):
    """src-tauri/Cargo.toml's version, and Cargo.lock's entry for it: CI builds with --locked.

    Both are worked out before either is written, so a lock file without the entry stops the
    update with neither file changed.
    """
    manifest_path, lock_path = os.path.join(root, "src-tauri", "Cargo.toml"), os.path.join(root, "Cargo.lock")
    manifest, lock = read(manifest_path), read(lock_path)
    updated_manifest = set_first_version(manifest, version)
    package = tomllib.loads(updated_manifest)["package"]
    if package["version"] != version:
        raise SystemExit(f"{manifest_path}: the first version line is not [package]'s")
    updated_lock = set_locked_version(lock, package["name"], version)
    write_if_changed(manifest_path, manifest, updated_manifest)
    write_if_changed(lock_path, lock, updated_lock)


def update_package_lock(root, version):
    """package-lock.json repeats the root package's version at its top and under packages[""]."""
    def change(text):
        lock = json.loads(text)
        lock["version"] = version
        lock["packages"][""]["version"] = version
        # npm's own layout: two spaces, and a newline at the end.
        return json.dumps(lock, indent=2, ensure_ascii=False) + "\n"
    rewrite(os.path.join(root, "package-lock.json"), change)


def update_versions():
    root = os.path.join(os.path.dirname(os.path.dirname(__file__)))

    # package.jsonからバージョンを読み取る
    with open(os.path.join(root, "package.json"), "r", encoding="utf-8") as f:
        package_json = json.load(f)
        version = package_json["version"]

    # tauri.conf.jsonを更新
    tauri_conf_path = os.path.join(root, "src-tauri", "tauri.conf.json")
    with open(tauri_conf_path, "r", encoding="utf-8") as f:
        tauri_conf = json.load(f)

    tauri_conf["version"] = version

    with open(tauri_conf_path, "w", encoding="utf-8", newline="\n") as f:
        json.dump(tauri_conf, f, indent=4, ensure_ascii=False)
        f.write("\n")

    update_cargo(root, version)
    update_package_lock(root, version)

    # pyproject.toml carries the same version; uv.lock records it, so relock.
    pyproject_path = os.path.join(root, "pyproject.toml")
    if rewrite(pyproject_path, lambda text: set_first_version(text, version)):
        import subprocess
        subprocess.run(["uv", "lock"], cwd=root, check=True)

    # docs/spec/reference/config-keys.md lists VERSION, and CI checks the catalog is current.
    import subprocess
    import sys
    subprocess.run([sys.executable, os.path.join(root, "tools", "spec_catalog.py"), "--write"], cwd=root, check=True)

    print(f"updated to version {version}")

if __name__ == "__main__":
    update_versions()
