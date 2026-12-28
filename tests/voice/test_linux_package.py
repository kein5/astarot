"""Linux distribution policy: preserve valid links, fail on unsafe payloads."""
import io
import os
import tarfile

import pytest

from tools.linux_package import check_tree, inspect_tar, pack, normalize_modes


def test_internal_file_link_survives_archive(tmp_path):
    root = tmp_path / 'ASTAROT'
    (root / 'lib').mkdir(parents=True)
    (root / 'lib/library.so.1').write_bytes(b'library')
    (root / 'lib/library.so').symlink_to('library.so.1')
    archive = tmp_path / 'candidate.tar.gz'
    pack(root, archive, require_runtime=False)
    assert (tmp_path / 'candidate.tar.gz.sha256').is_file()
    assert inspect_tar(archive) == 4
    with tarfile.open(archive) as src:
        assert src.getmember('ASTAROT/lib/library.so').issym()


@pytest.mark.parametrize('target', ['missing', 'cycle', '../outside', '/etc/hosts', 'directory'])
def test_tree_rejects_bad_links(tmp_path, target):
    root = tmp_path / 'candidate'
    root.mkdir()
    (root / 'directory').mkdir()
    (tmp_path / 'outside').write_text('outside')
    (root / 'cycle').symlink_to(target)
    with pytest.raises(ValueError):
        check_tree(root)


@pytest.mark.parametrize('name', ['ocr_onnx/chatbox_yolo.onnx', 'Mia2026.pth', 'rapidocr/model.onnx'])
def test_forbidden_assets_blocked(tmp_path, name):
    file = tmp_path / name
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_bytes(b'model')
    with pytest.raises(ValueError):
        check_tree(tmp_path)


def test_runtime_has_no_python_backend():
    from tools.linux_package import CPUI_FONT_RUNTIME, RUNTIME, runtime_files
    assert not any('sidecar' in name or 'base_library' in name or 'seed_vc' in name for name in RUNTIME)
    assert '_internal/build/speechcpp/speech' in RUNTIME
    for font_rel in CPUI_FONT_RUNTIME:
        assert font_rel not in RUNTIME
        assert font_rel not in runtime_files(include_cpui_fonts=False)
        assert font_rel in runtime_files(include_cpui_fonts=True)


def test_check_tree_enforces_cpui_font_flag(tmp_path):
    from tools.linux_package import CPUI_FONT_RUNTIME, RUNTIME

    root = tmp_path / 'ASTAROT'
    elf = b'\x7fELF\x02\x01' + b'\x00' * 12 + b'\x3e\x00'
    for rel in RUNTIME:
        target = root / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        if rel in ('astarot', 'astarot-cli') or rel.startswith('_internal/build/astarot-') or rel.endswith(('/speech', '/irodori-cpu')):
            target.write_bytes(elf)
            if os.name == 'posix':
                target.chmod(0o755)
        else:
            target.write_bytes(b'data')

    # Flag off: passes without CPUI font files.
    check_tree(root, require_runtime=True, include_cpui_fonts=False)
    # Flag on: rejects missing CPUI font / OFL notice files.
    with pytest.raises(ValueError, match='NotoSansJP'):
        check_tree(root, require_runtime=True, include_cpui_fonts=True)

    # Adding the 3 declared font/license files satisfies flag-on verification,
    # while flag-off verification rejects leftover CPUI font files in a reused candidate.
    for rel in CPUI_FONT_RUNTIME:
        target = root / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(b'font-or-license')
    check_tree(root, require_runtime=True, include_cpui_fonts=True)
    with pytest.raises(ValueError, match='Unexpected CPUI font'):
        check_tree(root, require_runtime=True, include_cpui_fonts=False)

    # Extra undeclared files inside `_internal/fonts/` or `_internal/licenses/noto-sans-jp/`
    # must be rejected even when `--include-cpui-fonts` is enabled.
    stray = root / '_internal/fonts/stray.ttf'
    stray.write_bytes(b'stray')
    with pytest.raises(ValueError, match='stray.ttf'):
        check_tree(root, require_runtime=True, include_cpui_fonts=True)
    with pytest.raises(ValueError, match='stray.ttf'):
        check_tree(root, require_runtime=True, include_cpui_fonts=False)
    stray.unlink()


@pytest.mark.parametrize('binary', [
    '_internal/build/astarot-voice-gate',
    '_internal/build/astarot-source-bridge',
    '_internal/build/astarot-screen-capture',
    '_internal/build/astarot-rvc-worker',
    '_internal/build/astarot-voicevox-worker',
])
def test_check_tree_validates_astarot_helper_elf_and_mode(tmp_path, binary):
    from tools.linux_package import RUNTIME

    root = tmp_path / 'ASTAROT'
    elf = b'\x7fELF\x02\x01' + b'\x00' * 12 + b'\x3e\x00'
    for rel in RUNTIME:
        target = root / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        if rel in ('astarot', 'astarot-cli') or rel.startswith('_internal/build/astarot-') or rel.endswith(('/speech', '/irodori-cpu')):
            target.write_bytes(elf)
            if os.name == 'posix':
                target.chmod(0o755)
        else:
            target.write_bytes(b'data')

    check_tree(root, require_runtime=True)

    # Non-ELF payload must be rejected.
    target = root / binary
    target.write_bytes(b'not-an-elf')
    if os.name == 'posix':
        target.chmod(0o755)
    with pytest.raises(ValueError, match=binary):
        check_tree(root, require_runtime=True)

    # Valid ELF without executable bit must also be rejected on POSIX.
    target.write_bytes(elf)
    if os.name == 'posix':
        target.chmod(0o644)
        with pytest.raises(ValueError, match=binary):
            check_tree(root, require_runtime=True)


def test_inspect_tar_and_cli_enforce_cpui_font_flag(tmp_path):
    from tools.linux_package import CPUI_FONT_RUNTIME, main as linux_package_main

    no_font_dir = tmp_path / 'no_font'
    no_font_dir.mkdir()
    default_tar = tar_with(no_font_dir, [('ASTAROT/astarot', tarfile.REGTYPE, '')])
    assert inspect_tar(default_tar, include_cpui_fonts=False) == 1
    with pytest.raises(ValueError, match='Missing CPUI font'):
        inspect_tar(default_tar, include_cpui_fonts=True)
    linux_package_main([str(default_tar), '--no-include-cpui-fonts'])
    with pytest.raises(ValueError, match='Missing CPUI font'):
        linux_package_main([str(default_tar), '--include-cpui-fonts'])

    with_font_dir = tmp_path / 'with_font'
    with_font_dir.mkdir()
    flagged_entries = [('ASTAROT/astarot', tarfile.REGTYPE, '')] + [
        (f'ASTAROT/{rel}', tarfile.REGTYPE, '') for rel in CPUI_FONT_RUNTIME
    ]
    flagged_tar = tar_with(with_font_dir, flagged_entries)
    assert inspect_tar(flagged_tar, include_cpui_fonts=True) == 4
    with pytest.raises(ValueError, match='Unexpected CPUI font'):
        inspect_tar(flagged_tar, include_cpui_fonts=False)
    linux_package_main([str(flagged_tar), '--include-cpui-fonts'])
    with pytest.raises(ValueError, match='Unexpected CPUI font'):
        linux_package_main([str(flagged_tar), '--no-include-cpui-fonts'])

    stray_dir = tmp_path / 'with_stray'
    stray_dir.mkdir()
    stray_tar = tar_with(
        stray_dir,
        flagged_entries + [('ASTAROT/_internal/licenses/noto-sans-jp/extra.txt', tarfile.REGTYPE, '')],
    )
    with pytest.raises(ValueError, match='extra.txt'):
        inspect_tar(stray_tar, include_cpui_fonts=True)
    with pytest.raises(ValueError, match='extra.txt'):
        inspect_tar(stray_tar, include_cpui_fonts=False)


def test_pack_requires_complete_runtime(tmp_path):
    root = tmp_path / 'ASTAROT'
    root.mkdir()
    (root / 'astarot').write_text('#!/bin/sh\n')
    with pytest.raises(ValueError, match='runtime'):
        pack(root, tmp_path / 'out.tar.gz')
    assert not (tmp_path / 'out.tar.gz').exists()


def tar_with(tmp_path, entries):
    path = tmp_path / 'input.tar.gz'
    with tarfile.open(path, 'w:gz') as archive:
        for name, kind, target in entries:
            member = tarfile.TarInfo(name)
            member.type = kind
            member.linkname = target
            archive.addfile(member, io.BytesIO())
    return path


@pytest.mark.parametrize('entries', [
    [('../escape', tarfile.REGTYPE, '')],
    [('/absolute', tarfile.REGTYPE, '')],
    [('pkg/ok', tarfile.REGTYPE, ''), ('pkg/ok', tarfile.REGTYPE, '')],
    [('pkg/link', tarfile.SYMTYPE, '../../etc/passwd')],
    [('pkg/link', tarfile.SYMTYPE, 'link')],
    [('pkg/link', tarfile.SYMTYPE, 'missing')],
    [('pkg/hard', tarfile.LNKTYPE, 'pkg/file')],
    [('pkg/fifo', tarfile.FIFOTYPE, '')],
    [('pkg/ocr/x.onnx', tarfile.REGTYPE, '')],
    [('pkg/secret.zip', tarfile.REGTYPE, '')],
    [('pkg/a', tarfile.REGTYPE, ''), ('elsewhere/b', tarfile.REGTYPE, '')],
    [('pkg/a', tarfile.SYMTYPE, 'file'), ('pkg/a/b', tarfile.REGTYPE, ''), ('pkg/file', tarfile.REGTYPE, '')],
])
def test_tar_rejects_unsafe_or_uninspectable_entries(tmp_path, entries):
    with pytest.raises(ValueError):
        inspect_tar(tar_with(tmp_path, entries))


def test_default_distribution_guard_still_rejects_links(tmp_path):
    from tools.check_voice_distribution import check
    (tmp_path / 'real').write_text('safe')
    (tmp_path / 'link').symlink_to('real')
    with pytest.raises(ValueError):
        check([tmp_path])


@pytest.mark.skipif(os.name != 'posix', reason='Linux package executable/read permissions require POSIX modes')
def test_packaged_modes_are_readable_by_installing_user(tmp_path):
    (tmp_path / 'dir').mkdir(mode=0o700)
    data = tmp_path / 'dir/data'
    data.write_text('data')
    data.chmod(0o600)
    binary = tmp_path / 'program'
    binary.write_bytes(b'executable')
    binary.chmod(0o700)
    (tmp_path / 'link').symlink_to('program')
    normalize_modes(tmp_path)
    assert tmp_path.stat().st_mode & 0o777 == 0o755
    assert (tmp_path / 'dir').stat().st_mode & 0o777 == 0o755
    assert data.stat().st_mode & 0o777 == 0o644
    assert binary.stat().st_mode & 0o777 == 0o755
    assert (tmp_path / 'link').is_symlink()


def test_build_refuses_existing_unowned_work_area(tmp_path):
    from tools.build_linux import prepare_work
    (tmp_path / 'resources').mkdir()
    (tmp_path / 'resources/user-file').write_text('keep')
    with pytest.raises(ValueError, match='dedicated'):
        prepare_work(tmp_path)
    assert (tmp_path / 'resources/user-file').read_text() == 'keep'


def test_build_reuses_only_marked_work_area(tmp_path):
    from tools.build_linux import prepare_work
    work = tmp_path / 'build'
    assert prepare_work(work) == work
    (work / 'resources').mkdir()
    assert prepare_work(work) == work
    link = tmp_path / 'link'
    link.symlink_to(work, target_is_directory=True)
    with pytest.raises(ValueError):
        prepare_work(link)


def test_tar_checks_renamed_nested_zip(tmp_path):
    import zipfile
    root = tmp_path / 'ASTAROT'
    root.mkdir()
    with zipfile.ZipFile(root / 'data.dat', 'w') as archive:
        archive.writestr('ocr/model.onnx', b'model')
    with pytest.raises(ValueError):
        pack(root, tmp_path / 'out.tar.gz', require_runtime=False)
