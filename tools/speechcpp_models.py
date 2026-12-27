"""Copy speech.cpp's own model catalog into the app; never fetch a model.

    python tools/speechcpp_models.py --speech <speech executable>   # rewrite the snapshot
    python tools/speechcpp_models.py --json <saved output>          # the same from `speech models --json`
    python tools/speechcpp_models.py --check                        # fail if the snapshot is not this file's render

The download catalog offers speech.cpp's models at the revisions, sizes and SHA-256 that
speech.cpp's own catalog pins (`speech models --json`). This tool writes them, as speech.cpp
answers them, to native/ops/data/speechcpp_models.json. The app does not use turn taking,
so the snapshot excludes the turn-taking models introduced in 0.20.1. The two ZONOS3-Small files
(37 GB for recognition and 41 GB for synthesis) await a decision on offering them.
Run the tool with the speech.cpp release the app bundles
(tools/speechcpp_bundle.py VERSION); it refuses any other. The executable is started with an
empty, temporary model folder, so it reads no model and fetches nothing.

Only what does not depend on the PC is kept: each file's URL is the pinned Hugging Face URL the
download catalog derives itself, and the local path and "fetched" are dropped.

A name whose repository and files (types, file names, sizes and SHA-256) are the same as in the
snapshot already written keeps the revision that snapshot pins. speech.cpp moves a name's
revision when only its model card changes (0.11.4 did so for six recognizers), while the app
publishes a download in `<root>/<id>/<revision>/` and the license review rests on the pinned
revision's card: a new revision of the same files would make a model already on the PC look
missing. A name whose files changed takes speech.cpp's revision.
"""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / 'native/ops/data/speechcpp_models.json'
MANIFEST = ROOT / 'tools/speechcpp-bundle-artifacts.json'


def _require(condition, what):
    if not condition:
        raise ValueError(f'speechcpp_models_{what}')


def _hex(value, length):
    return isinstance(value, str) and re.fullmatch(f'[0-9a-f]{{{length}}}', value) is not None


def _words(value):
    return isinstance(value, list) and all(isinstance(item, str) and re.fullmatch('[a-z]{2,3}', item) for item in value)


def normalize(data, version):
    """The PC-independent part of `speech models --json`, refused unless it is well formed."""
    _require(isinstance(data, dict) and data.get('version') == version, 'version')
    models = []
    for model in data.get('models') or ():
        if model.get('task') == 'turn_taking':
            continue
        name, files = model.get('name'), model.get('files')
        if name in ('zonos3-small-asr', 'zonos3-small-tts'):
            continue
        _require(isinstance(name, str) and re.fullmatch(r'[a-z0-9][a-z0-9_.-]*', name), 'name')
        _require(isinstance(model.get('repository'), str)
                 and re.fullmatch(r'[a-zA-Z0-9_-]+/[a-zA-Z0-9_.-]+', model['repository']), 'repository')
        _require(_hex(model.get('revision'), 40), 'revision')
        _require(isinstance(model.get('task'), str) and _words(model.get('languages'))
                 and _words(model.get('start')), 'languages')
        _require(isinstance(files, list) and files, 'files')
        rows = []
        for item in files:
            _require(isinstance(item.get('type'), str) and re.fullmatch('[a-z0-9_]+', item['type'])
                     and isinstance(item.get('file'), str)
                     and re.fullmatch(r'[a-zA-Z0-9][a-zA-Z0-9_.-]*', item['file']) and '..' not in item['file']
                     and type(item.get('size')) is int and item['size'] > 0 and _hex(item.get('sha256'), 64), 'file')
            rows.append({'type': item['type'], 'file': item['file'], 'size': item['size'], 'sha256': item['sha256']})
        _require(model.get('type') in [row['type'] for row in rows], 'type')
        models.append({'name': name, 'repository': model['repository'], 'revision': model['revision'],
                       'task': model['task'], 'languages': model['languages'], 'start': model['start'],
                       'type': model['type'], 'files': rows})
    _require(models and len({m['name'] for m in models}) == len(models), 'models')
    return {'version': version, 'models': models}


def _files(model):
    """A name's files as a comparison sees them: in any order."""
    return sorted((row['type'], row['file'], row['size'], row['sha256']) for row in model['files'])


def keep_revisions(snapshot, previous):
    """`snapshot` with the revision `previous` pins for each name whose repository and files are
    unchanged, in whatever order they come (see the module's description)."""
    pinned = {model['name']: model for model in (previous or {}).get('models') or ()}
    for model in snapshot['models']:
        old = pinned.get(model['name'])
        if old and old['repository'] == model['repository'] and _files(old) == _files(model):
            model['revision'] = old['revision']
    return snapshot


def render(snapshot):
    return json.dumps(snapshot, ensure_ascii=True, indent=1) + '\n'


def bundled_version():
    return json.loads(MANIFEST.read_text(encoding='utf-8'))['version']


def from_speech(executable):
    with tempfile.TemporaryDirectory() as empty:
        environment = dict(os.environ, SPEECH_MODEL_DIR=empty)
        output = subprocess.run([str(executable), 'models', '--json'], env=environment, check=True,
                                capture_output=True, timeout=30).stdout
    return json.loads(output)


def current():
    return json.loads(OUTPUT.read_text(encoding='utf-8'))


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument('--speech', type=Path, help='the speech executable of the bundled release')
    source.add_argument('--json', type=Path, help='a saved `speech models --json` output')
    source.add_argument('--check', action='store_true', help='fail if the snapshot file is not rendered by this tool')
    args = parser.parse_args(argv)
    version = bundled_version()
    if args.check:
        snapshot = current()
        if OUTPUT.read_text(encoding='utf-8') != render(normalize(snapshot, version)):
            print(f'{OUTPUT} is not what tools/speechcpp_models.py writes for speech.cpp {version}', file=sys.stderr)
            return 1
        return 0
    data = from_speech(args.speech) if args.speech else json.loads(args.json.read_text(encoding='utf-8'))
    # The snapshot already written holds the reviewed revisions; one that is not well formed is
    # refused rather than taken as having none.
    previous = None
    if OUTPUT.exists():
        previous = current()
        previous = normalize(previous, previous.get('version') if isinstance(previous, dict) else None)
    OUTPUT.write_text(render(keep_revisions(normalize(data, version), previous)), encoding='utf-8', newline='\n')
    return 0


if __name__ == '__main__':
    sys.exit(main())
