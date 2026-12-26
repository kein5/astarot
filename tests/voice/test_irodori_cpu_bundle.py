"""Pinned Linux irodori-cpu binary bundle staging and verification (ADR-031)."""
import hashlib
import io
import json
import os
from pathlib import Path
import sys
import tarfile

import pytest

from tools import irodori_cpu_bundle


def _make_archive(path: Path, variant: str, payload: bytes = b'\x7fELFirodori-cpu', extra=()):
    prefix = f'irodori-cpu-{irodori_cpu_bundle.VERSION}-{variant}'
    with tarfile.open(path, 'w:gz') as archive:
        info = tarfile.TarInfo(f'{prefix}/irodori-cpu')
        info.size = len(payload)
        info.mode = 0o755
        archive.addfile(info, io.BytesIO(payload))
        for name, data in extra:
            item = tarfile.TarInfo(name)
            item.size = len(data)
            archive.addfile(item, io.BytesIO(data))
    raw = path.read_bytes()
    return {
        'id': variant,
        'name': f'irodori-cpu-{irodori_cpu_bundle.VERSION}-{variant}.tar.gz',
        'url': (
            f'https://github.com/nyosegawa/irodori-cpu/releases/download/'
            f'v{irodori_cpu_bundle.VERSION}/irodori-cpu-{irodori_cpu_bundle.VERSION}-{variant}.tar.gz'
        ),
        'size': len(raw),
        'sha256': hashlib.sha256(raw).hexdigest(),
    }


def test_manifest_and_notices_match_pinned_hashes():
    manifest = irodori_cpu_bundle.load_manifest()
    assert manifest['component'] == 'irodori-cpu'
    assert manifest['version'] == irodori_cpu_bundle.VERSION
    assert set(manifest['assets']) == {'linux-x64', 'linux-arm64'}
    for row in manifest['notices']:
        notice = irodori_cpu_bundle.NOTICES / row['path']
        data = notice.read_bytes()
        assert len(data) == row['size']
        assert hashlib.sha256(data).hexdigest() == row['sha256']


@pytest.mark.skipif(sys.platform == 'win32', reason='Valid Linux bundle staging requires POSIX executable mode')
def test_stage_and_verify_bundle_from_local_archive(tmp_path):
    archive = tmp_path / 'irodori-cpu-0.2.1-linux-x64.tar.gz'
    asset = _make_archive(archive, 'linux-x64')
    output = tmp_path / 'staged'
    result = irodori_cpu_bundle.stage_bundle(archive, output, asset)
    assert result['component'] == 'irodori-cpu'
    assert result['variant'] == 'linux-x64'
    assert (output / 'irodori-cpu').read_bytes() == b'\x7fELFirodori-cpu'
    assert os.access(output / 'irodori-cpu', os.X_OK)
    assert irodori_cpu_bundle.verify_bundle(output)['variant'] == 'linux-x64'
    assert irodori_cpu_bundle.replaceable(output)


@pytest.mark.skipif(sys.platform == 'win32', reason='Valid Linux bundle staging requires POSIX executable mode')
def test_tampered_binary_or_stray_file_fails_verification(tmp_path):
    archive = tmp_path / 'irodori-cpu-0.2.1-linux-x64.tar.gz'
    asset = _make_archive(archive, 'linux-x64')
    output = tmp_path / 'staged'
    irodori_cpu_bundle.stage_bundle(archive, output, asset)

    stray = output / 'extra.txt'
    stray.write_text('stray', encoding='utf-8')
    with pytest.raises(ValueError, match='irodori_cpu_bundle_inventory'):
        irodori_cpu_bundle.verify_bundle(output)
    stray.unlink()

    (output / 'irodori-cpu').write_bytes(b'tampered')
    with pytest.raises(ValueError, match='irodori_cpu_bundle_'):
        irodori_cpu_bundle.verify_bundle(output)


def test_wrong_archive_hash_is_rejected_and_leaves_no_output(tmp_path):
    archive = tmp_path / 'irodori-cpu-0.2.1-linux-x64.tar.gz'
    asset = _make_archive(archive, 'linux-x64')
    asset['sha256'] = '0' * 64
    output = tmp_path / 'staged'
    with pytest.raises(ValueError, match='irodori_cpu_bundle_hash'):
        irodori_cpu_bundle.stage_bundle(archive, output, asset)
    assert not output.exists()


def test_replaceable_refuses_unrelated_directory(tmp_path):
    other = tmp_path / 'not-a-bundle'
    other.mkdir()
    (other / 'bundle.json').write_text(json.dumps({'component': 'speech.cpp'}), encoding='utf-8')
    assert not irodori_cpu_bundle.replaceable(other)
