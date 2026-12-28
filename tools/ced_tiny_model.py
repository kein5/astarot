"""Fetch and check the pinned CED-Tiny ONNX model bundled for sound captions (#386).

The Rust core classifies received audio offline with CED-Tiny (Apache-2.0, Xiaomi Corporation
and The HuggingFace Inc. team) on the bundled ONNX Runtime and reads
`_internal/build/ced-tiny/model.onnx` (native/core/src/controller/realtime_asr.rs).
This tool downloads `model.onnx` from the pinned Hugging Face revision of `mispeech/ced-tiny`,
checks its exact size and SHA-256, and writes the model with its Apache-2.0 license text,
notice and manifest to `build/ced-tiny`, where `tools/app_resources.py` stages it. It runs when
a package is built (`tools/build.bat`, `tools/build_linux.py`); the app never downloads it. A
folder that already holds the pinned model, checked, is kept.

    python tools/ced_tiny_model.py fetch
    python tools/ced_tiny_model.py check build/ced-tiny
"""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import sys
import tempfile
from urllib.request import urlopen

try:
    from .download_retry import retrying
except ImportError:
    from download_retry import retrying

ROOT = Path(__file__).resolve().parents[1]
REPOSITORY = 'mispeech/ced-tiny'
REVISION = 'ace276d29dd0bb3f3517b0fa8cf300738c409019'
MODEL_FILE = 'model.onnx'
MODEL_SIZE = 6681767
MODEL_SHA256 = '3890f227660be71886ff48633d11a731993e0206db8a486781412c28a0873435'
LICENSE = 'Apache-2.0'
NOTICES = ('LICENSE-2.0.txt', 'NOTICE.md')
NOTICE_SOURCE = ROOT / 'licenses/ced-tiny'
MANIFEST = 'model.json'


def url():
    """The pinned Hugging Face download URL for CED-Tiny's ONNX weights."""
    return f'https://huggingface.co/{REPOSITORY}/resolve/{REVISION}/{MODEL_FILE}'


def archive_name():
    """File name under which a build may cache the pinned ONNX model."""
    return f'ced-tiny-{REVISION[:12]}-{MODEL_FILE}'


def _digest(stream):
    digest, size = hashlib.sha256(), 0
    for block in iter(lambda: stream.read(1 << 20), b''):
        digest.update(block)
        size += len(block)
    return size, digest.hexdigest()


def download_model(destination, *, opener=urlopen):
    """Downloads the pinned CED-Tiny `model.onnx` to `destination` and checks its size and SHA-256."""
    destination = Path(destination)
    destination.parent.mkdir(parents=True, exist_ok=True)
    part = destination.with_suffix(destination.suffix + '.part')

    def attempt():
        with opener(url(), timeout=60) as response, open(part, 'wb') as file:
            shutil.copyfileobj(response, file, 1 << 20)

    try:
        retrying(attempt, archive_name())
        with open(part, 'rb') as file:
            size, sha256 = _digest(file)
        if (size, sha256) != (MODEL_SIZE, MODEL_SHA256):
            raise SystemExit(
                f'{url()}: got {size} bytes, SHA-256 {sha256}; expected '
                f'{MODEL_SIZE} bytes, {MODEL_SHA256}'
            )
        part.replace(destination)
    finally:
        part.unlink(missing_ok=True)


def stage(source, output, *, notices=NOTICE_SOURCE):
    """Checks `source` and writes `model.onnx`, its license texts and `model.json` to `output`."""
    source, output, notices = Path(source), Path(output), Path(notices)
    if not source.is_file():
        raise SystemExit(f'{source}: missing CED-Tiny model file')
    with open(source, 'rb') as file:
        size, sha256 = _digest(file)
    if (size, sha256) != (MODEL_SIZE, MODEL_SHA256):
        raise SystemExit(
            f'{source}: got {size} bytes, SHA-256 {sha256}; expected '
            f'{MODEL_SIZE} bytes, {MODEL_SHA256}'
        )
    for name in NOTICES:
        if not (notices / name).is_file():
            raise SystemExit(f'{notices / name}: missing CED-Tiny license notice')
    if output.exists():
        shutil.rmtree(output)
    output.mkdir(parents=True)
    shutil.copy2(source, output / MODEL_FILE)
    for name in NOTICES:
        shutil.copy2(notices / name, output / name)
    record = dict(
        name='CED-Tiny',
        repository=REPOSITORY,
        revision=REVISION,
        license=LICENSE,
        url=url(),
        size=size,
        sha256=sha256,
    )
    (output / MANIFEST).write_text(json.dumps(record, indent=1) + '\n', encoding='utf-8')
    return record


def ensure(output, *, archive=None, download=True, opener=urlopen, notices=NOTICE_SOURCE):
    """Makes `output` hold the pinned CED-Tiny model, checked, and returns its record.

    A folder that already holds the verified pinned model is kept. Otherwise the model is staged
    from `archive`, which is downloaded first when missing and `download` allows it.
    """
    output = Path(output)
    if not check(output):
        return json.loads((output / MANIFEST).read_text(encoding='utf-8'))
    with tempfile.TemporaryDirectory() as tmp:
        source = Path(archive) if archive is not None else Path(tmp) / archive_name()
        if not source.is_file():
            if not download:
                raise SystemExit(f'{source}: missing (the pinned CED-Tiny model)')
            download_model(source, opener=opener)
        return stage(source, output, notices=notices)


def check(folder):
    """What a staged folder lacks or got wrong; empty when it is complete."""
    folder = Path(folder)
    manifest = folder / MANIFEST
    if not manifest.is_file():
        return [MANIFEST]
    try:
        record = json.loads(manifest.read_text(encoding='utf-8'))
    except (json.JSONDecodeError, UnicodeDecodeError):
        return [f'{MANIFEST} (invalid JSON)']
    if not isinstance(record, dict):
        return [f'{MANIFEST} (expected an object)']
    problems = [name for name in (MODEL_FILE, *NOTICES) if not (folder / name).is_file()]
    if not problems:
        with open(folder / MODEL_FILE, 'rb') as file:
            if _digest(file) != (record.get('size'), record.get('sha256')):
                problems.append(f'{MODEL_FILE} (size or SHA-256)')
    if (
        record.get('repository') != REPOSITORY
        or record.get('revision') != REVISION
        or record.get('size') != MODEL_SIZE
        or record.get('sha256') != MODEL_SHA256
    ):
        problems.append(f'{MANIFEST} (not the pinned revision)')
    return problems


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest='command', required=True)
    fetching = commands.add_parser('fetch', help='download and stage the pinned CED-Tiny model')
    fetching.add_argument('--output', type=Path, default=ROOT / 'build/ced-tiny')
    fetching.add_argument('--archive', type=Path,
                          help='a model file downloaded before (checked the same way), or where to keep the download')
    checking = commands.add_parser('check', help='check a staged folder')
    checking.add_argument('folder', type=Path, nargs='?', default=ROOT / 'build/ced-tiny')
    args = parser.parse_args(argv)
    if args.command == 'check':
        problems = check(args.folder)
        if problems:
            print(f'{args.folder}: {", ".join(problems)}', file=sys.stderr)
            return 1
        print(f'{args.folder} complete')
        return 0
    record = ensure(args.output, archive=args.archive)
    print(f"CED-Tiny {record['revision'][:12]} ({record['size']} bytes) in {args.output}")
    return 0


if __name__ == '__main__':
    sys.exit(main())
