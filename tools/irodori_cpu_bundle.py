"""Stage a pinned Linux irodori-cpu binary and notices; never acquire models.

Build-time only (Linux packages; Windows is unsupported upstream). A local archive
is the default explicit source; --download is opt-in. The application never invokes
this downloader during normal startup.
"""
import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import tarfile
import tempfile
import time
from urllib.request import urlopen

try:
    from .download_retry import retrying
except ImportError:
    from download_retry import retrying

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_MANIFEST = ROOT / 'tools/irodori-cpu-bundle-artifacts.json'
NOTICES = ROOT / 'licenses/irodori-cpu'
VERSION = '0.2.1'
COMMIT = '471bd7beacfff0463167534748e69a544b528e4b'
VARIANTS = ('linux-x64', 'linux-arm64')
NOTICE_NAMES = frozenset(('NOTICE.md', 'irodori-cpu-LICENSE', 'GCC-COPYING3', 'GCC-COPYING.RUNTIME'))
NOTICE_PATHS = frozenset('notices/' + name for name in NOTICE_NAMES)
EXECUTABLE = 'irodori-cpu'


def executable_name(_variant=None):
    return EXECUTABLE


def inventory(_variant=None):
    return NOTICE_PATHS | {EXECUTABLE}


def _require(condition, code='manifest'):
    if not condition:
        raise ValueError('irodori_cpu_bundle_' + code)


def _identity(value):
    _require(type(value['size']) is int and 0 < value['size'] <= 64 * 1024 * 1024)
    _require(isinstance(value['sha256'], str) and re.fullmatch('[0-9a-f]{64}', value['sha256']))


def _asset(value):
    try:
        _require(value['id'] in VARIANTS)
        name = f"irodori-cpu-{VERSION}-{value['id']}.tar.gz"
        _require(value['name'] == name)
        _require(value['url'] == f'https://github.com/nyosegawa/irodori-cpu/releases/download/v{VERSION}/{name}')
        _identity(value)
    except (KeyError, TypeError, AttributeError):
        raise ValueError('irodori_cpu_bundle_manifest') from None
    return value


def load_manifest(path=DEFAULT_MANIFEST):
    try:
        value = json.loads(Path(path).read_text(encoding='utf-8'))
        _require(type(value['schema']) is int and value['schema'] == 1)
        _require(value['component'] == 'irodori-cpu' and value['version'] == VERSION)
        _require(value['source_commit'] == COMMIT)
        _require(set(value['assets']) == set(VARIANTS))
        for key, asset in value['assets'].items():
            _asset(asset)
            _require(key == asset['id'])
        _require(len(value['notices']) == len(NOTICE_NAMES))
        _require({row['path'] for row in value['notices']} == NOTICE_NAMES)
        for row in value['notices']:
            _identity(row)
        return value
    except (OSError, KeyError, TypeError, AttributeError, json.JSONDecodeError):
        raise ValueError('irodori_cpu_bundle_manifest') from None


def _record(path, expected=None):
    path = Path(path)
    try:
        _require(stat.S_ISREG(path.lstat().st_mode), 'file')
        digest, size = hashlib.sha256(), 0
        with path.open('rb') as src:
            while block := src.read(1024 * 1024):
                size += len(block)
                if expected:
                    _require(size <= expected['size'], 'size')
                digest.update(block)
        result = dict(size=size, sha256=digest.hexdigest())
        if expected:
            _require(size == expected['size'], 'size')
            _require(result['sha256'] == expected['sha256'], 'hash')
        return result
    except OSError:
        raise ValueError('irodori_cpu_bundle_file') from None


def fetch_archive(asset, destination, *, opener=urlopen):
    _asset(asset)
    destination = Path(destination)
    _require(not os.path.lexists(destination), 'destination_exists')
    destination.parent.mkdir(parents=True, exist_ok=True)
    return retrying(lambda: _download_archive(asset, destination, opener), asset['url'].rsplit('/', 1)[-1])


def _download_archive(asset, destination, opener):
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(dir=destination.parent, suffix='.part', delete=False) as out:
            temporary = Path(out.name)
            total, deadline = 0, time.monotonic() + 180
            with opener(asset['url'], timeout=30) as response:
                while block := response.read(1024 * 1024):
                    total += len(block)
                    _require(total <= asset['size'], 'size')
                    _require(time.monotonic() <= deadline, 'download_timeout')
                    out.write(block)
        _record(temporary, asset)
        os.link(temporary, destination)
        return destination
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


@contextmanager
def _verified_archive(path, asset):
    # Hash the exact private snapshot subsequently read by tarfile.
    with tempfile.TemporaryFile() as snapshot:
        digest, size = hashlib.sha256(), 0
        _require(stat.S_ISREG(path.lstat().st_mode), 'file')
        with path.open('rb') as src:
            while block := src.read(1024 * 1024):
                size += len(block)
                _require(size <= asset['size'], 'size')
                digest.update(block)
                snapshot.write(block)
        _require(size == asset['size'], 'size')
        _require(digest.hexdigest() == asset['sha256'], 'hash')
        snapshot.seek(0)
        with tarfile.open(fileobj=snapshot, mode='r:gz') as archive:
            yield archive


def stage_bundle(archive, output, asset, *, notice_root=NOTICES):
    _asset(asset)
    manifest = load_manifest()
    output, archive, notice_root = Path(output), Path(archive), Path(notice_root)
    _require(not os.path.lexists(output), 'destination_exists')
    for row in manifest['notices']:
        _record(notice_root / row['path'], row)
    member_name = f"irodori-cpu-{VERSION}-{asset['id']}/{EXECUTABLE}"
    created = False
    try:
        with _verified_archive(archive, asset) as source:
            entries = [m for m in source.getmembers() if m.name == member_name]
            _require(len(entries) == 1, 'executable')
            entry = entries[0]
            _require(entry.isfile() and not entry.issym() and not entry.islnk()
                     and 0 < entry.size <= 64 * 1024 * 1024, 'executable')
            output.mkdir(parents=True, exist_ok=False)
            created = True
            with source.extractfile(entry) as src, (output / EXECUTABLE).open('xb') as out:
                shutil.copyfileobj(src, out, length=1024 * 1024)
            (output / EXECUTABLE).chmod(0o755)
        (output / 'notices').mkdir()
        for row in manifest['notices']:
            target = output / 'notices' / row['path']
            with (notice_root / row['path']).open('rb') as src, target.open('xb') as out:
                shutil.copyfileobj(src, out)
            _record(target, row)
        result = dict(
            schema=1, component='irodori-cpu', version=VERSION, source_commit=COMMIT,
            variant=asset['id'], archive={k: asset[k] for k in ('name', 'size', 'sha256', 'url')},
            files=[dict(path=path, **_record(output / path)) for path in sorted(inventory(asset['id']))],
        )
        with (output / 'bundle.json').open('x', encoding='utf-8') as out:
            json.dump(result, out, indent=2)
            out.write('\n')
        verify_bundle(output)
        return result
    except BaseException:
        if created:
            shutil.rmtree(output)
        raise


def verify_bundle(root):
    root = Path(root)
    _require(root.is_dir() and not root.is_symlink(), 'inventory')
    entries = list(root.rglob('*'))
    _require(all(not p.is_symlink() for p in entries), 'inventory')
    _require(stat.S_ISREG((root / 'bundle.json').lstat().st_mode), 'inventory')
    _require((root / 'bundle.json').stat().st_size <= 64 * 1024, 'inventory')
    try:
        value = json.loads((root / 'bundle.json').read_text(encoding='utf-8'))
        _require(type(value['schema']) is int and value['schema'] == 1, 'inventory')
        _require(value['component'] == 'irodori-cpu' and value['version'] == VERSION
                 and value['source_commit'] == COMMIT, 'inventory')
        _asset(dict(value['archive'], id=value['variant']))
        expected = inventory(value['variant'])
        _require({p.relative_to(root).as_posix() for p in entries if not p.is_dir()}
                 == expected | {'bundle.json'}, 'inventory')
        _require(len(value['files']) == len(expected), 'inventory')
        _require({row['path'] for row in value['files']} == expected, 'inventory')
        for row in value['files']:
            _identity(row)
            _record(root / row['path'], row)
        for row in load_manifest()['notices']:
            _record(root / 'notices' / row['path'], row)
        _require(bool((root / EXECUTABLE).stat().st_mode & 0o111), 'executable')
        return value
    except (KeyError, TypeError, AttributeError, json.JSONDecodeError):
        raise ValueError('irodori_cpu_bundle_inventory') from None


def replaceable(root):
    """Whether `root` is a staged irodori-cpu bundle of any release or variant, and nothing else."""
    root = Path(root)
    if root.is_symlink() or not root.is_dir():
        return False
    try:
        value = json.loads((root / 'bundle.json').read_text(encoding='utf-8'))
    except (OSError, ValueError):
        return False
    if not isinstance(value, dict) or value.get('component') != 'irodori-cpu':
        return False
    allowed = {'bundle.json', EXECUTABLE, 'notices'}
    return all(not path.is_symlink() and (path.relative_to(root).parts[0] == 'notices'
               or (path.parent == root and path.name in allowed and path.is_file())) for path in root.rglob('*'))


def up_to_date(root, variant):
    try:
        return verify_bundle(root)['variant'] == variant
    except (ValueError, OSError):
        return False


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--variant', choices=VARIANTS, required=True)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument('--archive', type=Path)
    source.add_argument('--download', action='store_true')
    parser.add_argument('--output', required=True, type=Path)
    parser.add_argument('--replace', action='store_true',
                        help='keep a verified bundle of this release and variant at --output; replace a staged '
                             'bundle of another release or variant (nothing else is removed)')
    args = parser.parse_args(argv)
    try:
        if args.replace and os.path.lexists(args.output):
            if up_to_date(args.output, args.variant):
                print(f'irodori-cpu {VERSION} ({args.variant}) is up to date: {args.output}')
                return
            _require(replaceable(args.output), 'destination_exists')
            shutil.rmtree(args.output)
        _require(not os.path.lexists(args.output), 'destination_exists')
        asset = load_manifest()['assets'][args.variant]
        if args.archive:
            result = stage_bundle(args.archive, args.output, asset)
        else:
            with tempfile.TemporaryDirectory(prefix='astarot-irodori-cpu-download-') as temporary:
                archive = fetch_archive(asset, Path(temporary) / asset['name'])
                result = stage_bundle(archive, args.output, asset)
        print(json.dumps(result, indent=2))
    except (ValueError, OSError, tarfile.TarError):
        parser.exit(1, 'irodori_cpu_bundle_failed: verify the archive, notices and output directory\n')


if __name__ == '__main__':
    main()
