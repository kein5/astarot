"""Inspect and archive a Linux onedir installation, preserving internal file links."""
import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import posixpath
import re
import stat
import subprocess
import tarfile
import tempfile

try:
    from .check_voice_distribution import _check_name, _inspect_member, _InspectionBudget, check
except ImportError:
    from check_voice_distribution import _check_name, _inspect_member, _InspectionBudget, check

# The app runs the Rust backend core in its own process; _internal holds what it and the app
# start or read (tools/app_resources.py lists the same files for staging).
RUNTIME = ('astarot', 'astarot-cli',
           '_internal/build/astarot-voice-gate', '_internal/build/astarot-source-bridge',
           '_internal/build/astarot-screen-capture', '_internal/build/astarot-rvc-worker',
           '_internal/build/astarot-voicevox-worker',
           '_internal/build/speechcpp/speech', '_internal/build/speechcpp/bundle.json',
           '_internal/build/speechcpp-cpu/speech', '_internal/build/speechcpp-cpu/bundle.json',
           '_internal/build/irodori-cpu/irodori-cpu', '_internal/build/irodori-cpu/bundle.json',
           '_internal/licenses/VRCT/LICENSE', '_internal/licenses/VRCT/NOTICE.md',
           '_internal/licenses/rust/crates.json', '_internal/licenses/rust/README.md')

# Opt-in CPUI bundled font and SIL OFL 1.1 notices (enabled via `--include-cpui-fonts` or
# `ASTAROT_INCLUDE_CPUI_FONTS=1`).
INCLUDE_CPUI_FONTS_ENV = 'ASTAROT_INCLUDE_CPUI_FONTS'
CPUI_FONT_RUNTIME = ('_internal/fonts/NotoSansJP[wght].ttf',
                     '_internal/licenses/noto-sans-jp/NOTICE.md',
                     '_internal/licenses/noto-sans-jp/OFL.txt',
                     '_internal/fonts/PretendardVariable.ttf',
                     '_internal/licenses/pretendard/NOTICE.md',
                     '_internal/licenses/pretendard/OFL.txt')
CPUI_FONT_DIRS = ('_internal/fonts', '_internal/licenses/noto-sans-jp', '_internal/licenses/pretendard')
_CPUI_FONT_ALLOWED = frozenset(CPUI_FONT_RUNTIME)


def unexpected_cpui_font_files(root, *, include_cpui_fonts=False):
    """Undeclared files in the CPUI font and license directories."""
    allowed = _CPUI_FONT_ALLOWED if include_cpui_fonts else frozenset()
    root = Path(root)
    found = []
    for subdir in CPUI_FONT_DIRS:
        folder = root / subdir
        if not folder.exists() and not folder.is_symlink():
            continue
        if folder.is_symlink() or not folder.is_dir():
            found.append(subdir)
            continue
        for path in sorted(folder.rglob('*')):
            if path.is_dir() and not path.is_symlink():
                continue
            rel = path.relative_to(root).as_posix()
            if rel not in allowed:
                found.append(rel)
    return found


def _unexpected_cpui_font_members(root_name, members, *, include_cpui_fonts):
    allowed = {f'{root_name}/{rel}' for rel in CPUI_FONT_RUNTIME} if include_cpui_fonts else set()
    prefixes = tuple(f'{root_name}/{subdir}/' for subdir in CPUI_FONT_DIRS)
    exact_dirs = {f'{root_name}/{subdir}' for subdir in CPUI_FONT_DIRS}
    found = []
    for name, member in sorted(members.items()):
        if name in exact_dirs and not member.isdir():
            found.append(name.removeprefix(f'{root_name}/'))
            continue
        if any(name.startswith(prefix) for prefix in prefixes):
            if member.isdir():
                continue
            if name not in allowed:
                found.append(name.removeprefix(f'{root_name}/'))
    return found


def resolve_include_cpui_fonts(flag, env=None):
    """Explicit CLI flag wins over `ASTAROT_INCLUDE_CPUI_FONTS`; default is False."""
    if flag is not None:
        return bool(flag)
    source = os.environ if env is None else env
    return source.get(INCLUDE_CPUI_FONTS_ENV, '').strip().lower() in ('1', 'true', 'yes', 'on')


def runtime_files(*, include_cpui_fonts=False):
    return RUNTIME + CPUI_FONT_RUNTIME if include_cpui_fonts else RUNTIME


def check_tree(root, *, require_runtime=False, allow_directory_links=False, include_cpui_fonts=False):
    root = Path(root)
    if root.is_symlink() or not root.is_dir():
        raise ValueError(f'Expected a real installation directory: {root}')
    root = root.resolve()
    for path in root.rglob('*'):
        _check_name(path.relative_to(root).as_posix(), root)
        mode = path.lstat().st_mode
        if stat.S_ISLNK(mode):
            try:
                target = path.resolve(strict=True)
                valid = (not Path(os.readlink(path)).is_absolute() and target.is_relative_to(root)
                         and (target.is_file() or (allow_directory_links and target.is_dir())))
            except (OSError, RuntimeError):
                valid = False
            if not valid:
                raise ValueError(f'Unsafe distribution symlink: {path}')
        elif stat.S_ISREG(mode):
            check([path], root=root)
        elif not stat.S_ISDIR(mode):
            raise ValueError(f'Special file in distribution: {path}')
    if require_runtime:
        for name in runtime_files(include_cpui_fonts=include_cpui_fonts):
            path = root / name
            if not path.is_file():
                raise ValueError(f'Missing runtime component: {name}')
            if name in ('astarot', 'astarot-cli') or name.startswith('_internal/build/astarot-') or name.endswith(('/speech', '/irodori-cpu')):
                with path.open('rb') as src:
                    header = src.read(20)
                if header[:6] != b'\x7fELF\x02\x01' or header[18:20] != b'\x3e\x00' or not os.access(path, os.X_OK):
                    raise ValueError(f'Expected executable x86_64 ELF runtime: {name}')
        extras = unexpected_cpui_font_files(root, include_cpui_fonts=include_cpui_fonts)
        if extras:
            reason = 'undeclared' if include_cpui_fonts else '--include-cpui-fonts is off'
            raise ValueError(f'Unexpected CPUI font file ({reason}): {", ".join(extras)}')


def inspect_tar(path, *, include_cpui_fonts=None):
    """Inventory before extraction. No devices, hardlinks, ambiguous paths or outside links."""
    budget = _InspectionBudget()
    try:
        with tarfile.open(path, 'r:gz') as archive:
            members = {}
            roots = set()
            for member in archive:
                name = member.name
                budget.consume(member.size, path)
                parts = PurePosixPath(name).parts
                if not parts or name.startswith('/') or '\\' in name or '..' in parts or name != '/'.join(parts) or name in members:
                    raise ValueError(f'Unsafe/duplicate archive path: {name}')
                _check_name(name, path)
                roots.add(parts[0])
                members[name] = member
                if not (member.isfile() or member.isdir() or member.issym()) or member.mode & 0o6000:
                    raise ValueError(f'Unsafe archive type/mode: {name}')
                if member.isfile():
                    with archive.extractfile(member) as src:
                        _inspect_member(src, member.size, name, str(path), 0, budget)
            if len(roots) != 1:
                raise ValueError('Expected one archive root')
            root = next(iter(roots))
            for name, member in members.items():
                for parent in PurePosixPath(name).parents:
                    if str(parent) in members and not members[str(parent)].isdir():
                        raise ValueError(f'Non-directory archive parent: {name}')
                seen = set()
                while member.issym():
                    if member.name in seen or member.linkname.startswith('/') or '\\' in member.linkname:
                        raise ValueError(f'Unsafe archive link: {name}')
                    seen.add(member.name)
                    target = posixpath.normpath(posixpath.join(posixpath.dirname(member.name), member.linkname))
                    if not target.startswith(root + '/') or target not in members:
                        raise ValueError(f'Outside/broken archive link: {name}')
                    member = members[target]
                if seen and not member.isfile():
                    raise ValueError(f'Link must resolve to a regular file: {name}')
            if include_cpui_fonts is True:
                for rel in CPUI_FONT_RUNTIME:
                    entry = members.get(f'{root}/{rel}')
                    if entry is None or not entry.isfile():
                        raise ValueError(f'Missing CPUI font archive entry: {rel}')
            if include_cpui_fonts is not None:
                extras = _unexpected_cpui_font_members(root, members, include_cpui_fonts=include_cpui_fonts)
                if extras:
                    reason = 'undeclared' if include_cpui_fonts else '--include-cpui-fonts is off'
                    raise ValueError(f'Unexpected CPUI font archive entry ({reason}): {", ".join(extras)}')
            return len(members)
    except (tarfile.TarError, OSError) as exc:
        raise ValueError(f'Cannot inspect archive: {path}') from exc


def sha256(path):
    with Path(path).open('rb') as src:
        return hashlib.file_digest(src, 'sha256').hexdigest()


def normalize_modes(root):
    """An archive installed by root must remain readable/executable by normal users."""
    for path in [Path(root), *Path(root).rglob('*')]:
        if not path.is_symlink():
            path.chmod(0o755 if path.is_dir() or path.stat().st_mode & 0o111 else 0o644)


def inventory(root):
    rows = []
    for path in sorted(Path(root).rglob('*')):
        row = {'path': path.relative_to(root).as_posix()}
        if path.is_symlink():
            row['link'] = os.readlink(path)
        elif path.is_file():
            row.update(size=path.stat().st_size, sha256=sha256(path), mode=oct(path.stat().st_mode & 0o777))
            with path.open('rb') as src:
                elf = src.read(4) == b'\x7fELF'
            if elf:
                result = subprocess.run(['readelf', '--version-info', str(path)], check=True, capture_output=True, text=True)
                row['elf_versions'] = sorted(set(re.findall(r'\b(?:GLIBC|GLIBCXX|CXXABI)_[0-9.]+', result.stdout)))
        else:
            continue
        rows.append(row)
    return rows


def pack(root, destination, *, require_runtime=True, include_cpui_fonts=False):
    root, destination = Path(root), Path(destination)
    check_tree(root, require_runtime=require_runtime, include_cpui_fonts=include_cpui_fonts)
    destination.parent.mkdir(parents=True, exist_ok=True)
    if destination.resolve().is_relative_to(root.resolve()):
        raise ValueError('Archive must be outside its source tree')
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(dir=destination.parent, suffix='.part', delete=False) as src:
            temporary = Path(src.name)
        with tarfile.open(temporary, 'w:gz', dereference=False, compresslevel=3) as archive:
            archive.add(root, arcname=root.name)
        inspect_tar(temporary, include_cpui_fonts=include_cpui_fonts if require_runtime else None)
        os.replace(temporary, destination)
        checksum = destination.with_name(destination.name + '.sha256')
        checksum.write_text(f'{sha256(destination)}  {destination.name}\n', encoding='utf-8')
    finally:
        if temporary:
            temporary.unlink(missing_ok=True)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('path', type=Path)
    parser.add_argument('--output', type=Path)
    parser.add_argument('--include-cpui-fonts', action=argparse.BooleanOptionalAction, default=None,
                        help=f'require the bundled CPUI fonts and OFL notices (or set {INCLUDE_CPUI_FONTS_ENV}=1)')
    args = parser.parse_args(argv)
    include_cpui_fonts = resolve_include_cpui_fonts(args.include_cpui_fonts)
    if args.output:
        pack(args.path, args.output, include_cpui_fonts=include_cpui_fonts)
    elif args.path.is_dir():
        check_tree(args.path, require_runtime=True, include_cpui_fonts=include_cpui_fonts)
    else:
        print(json.dumps({'entries': inspect_tar(args.path, include_cpui_fonts=include_cpui_fonts),
                          'sha256': sha256(args.path)}))


if __name__ == '__main__':
    main()
