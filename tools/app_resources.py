"""The files the app ships in its `_internal` folder, now that no Python backend is frozen.

The Rust core and the app find them with native/core/src/resources.rs: `_internal` beside the
binary, or `usr/lib/astarot/_internal` in the Linux packages. The folder keeps the name of the
PyInstaller resources, so the Windows installer's update step, which replaces `_internal` as a
whole, also removes the Python runtime of an older version.

    python tools/app_resources.py stage --output build/_internal
    python tools/app_resources.py check build/_internal
    python tools/app_resources.py stage --allow-missing    # development: allow a partial stage

`stage` copies from the build folder (build/speechcpp from speechcpp_bundle.py, and on Linux
build/speechcpp-cpu beside it: the Vulkan build and the CPU build ship together; the RVC worker
from build_rvc_worker.py, the VOICEVOX worker from build_voicevox_worker.py, the Rust license texts from rust_licenses.py, the Linux helpers from
build_voice_gate.py, the readings' dictionary from sudachi_dictionary.py, ONNX
Runtime and the OpenVR client library from runtime_libraries.py) and the
repository (LICENSE, NOTICE.md, the NScurl notices). It downloads
nothing. `check` lists what a package needs and is missing.
"""
import argparse
from pathlib import Path
import shutil
import sys

try:
    from .speechcpp_bundle import WINDOWS_DLLS
    from .runtime_libraries import shipped as runtime_libraries
except ImportError:
    from speechcpp_bundle import WINDOWS_DLLS
    from runtime_libraries import shipped as runtime_libraries

ROOT = Path(__file__).resolve().parents[1]

# Linux helper programs (build_voice_gate.py) the backend and the app start; staged when present.
LINUX_HELPERS = ('astarot-voice-gate', 'astarot-source-bridge', 'astarot-screen-capture')

# The speech.cpp bundles (speechcpp_bundle.py), one folder per build. Windows ships the Vulkan
# build only; Linux ships the Vulkan build and the CPU build, and the user chooses in the
# settings which one runs (native/speech-server/src/builds.rs).
SPEECH_BUNDLES = {'windows': ('speechcpp',), 'linux': ('speechcpp', 'speechcpp-cpu')}
# Linux-only fast CPU TTS runtime for Irodori-TTS v5 (irodori_cpu_bundle.py, ADR-031).
IRODORI_CPU_BUNDLE = 'irodori-cpu'

# The readings' dictionary and the texts its license asks to ship with it (sudachi_dictionary.py).
SUDACHI_FILES = ('system.dic', 'LEGAL', 'LICENSE-2.0.txt', 'dictionary.json')
# The CED-Tiny sound-event classifier and its Apache-2.0 notices (ced_tiny_model.py, #386).
CED_TINY_FILES = ('model.onnx', 'LICENSE-2.0.txt', 'NOTICE.md', 'model.json')

FONT_DIRS = ('fonts', 'licenses/noto-sans-jp')


def _exe(name, platform):
    return f'{name}.exe' if platform == 'windows' else name


def required(platform):
    """The paths inside `_internal` a package of `platform` cannot do without."""
    names = [name for bundle in SPEECH_BUNDLES[platform]
             for name in (f'build/{bundle}/{_exe("speech", platform)}', f'build/{bundle}/bundle.json')]
    names += [f'build/{_exe("astarot-rvc-worker", platform)}', f'build/{_exe("astarot-voicevox-worker", platform)}',
              'licenses/VRCT/LICENSE', 'licenses/VRCT/NOTICE.md', 'licenses/rust/crates.json']
    # ONNX Runtime for chat reading and local translation, and the OpenVR client library for the
    # VR overlay and the headset view (tools/runtime_libraries.py, issue #509).
    names += runtime_libraries(platform)
    # The readings' SudachiDict with the license texts it ships with (sudachi_dictionary.py;
    # decision 3, issue #924). Without it messages have no readings, as in 0.5.0.
    names += [f'build/sudachi/{name}' for name in SUDACHI_FILES]
    # CED-Tiny sound-event classifier with its Apache-2.0 license text and notice (ced_tiny_model.py, #386).
    names += [f'build/ced-tiny/{name}' for name in CED_TINY_FILES]
    if platform == 'windows':
        names += [f'build/speechcpp/{name}' for name in WINDOWS_DLLS]
        names.append('licenses/nscurl/LICENSE.md')
    else:
        names += [f'build/{IRODORI_CPU_BUNDLE}/irodori-cpu', f'build/{IRODORI_CPU_BUNDLE}/bundle.json']
        names += [f'build/{name}' for name in LINUX_HELPERS]
    return names


def pairs(platform, build=ROOT / 'build', root=ROOT):
    """(source file, path inside `_internal`) for everything `stage` copies."""
    build, root = Path(build), Path(root)
    result = [(root / 'LICENSE', 'licenses/VRCT/LICENSE'), (root / 'NOTICE.md', 'licenses/VRCT/NOTICE.md')]
    rust = build / 'licenses/rust'
    if rust.is_dir():
        result += [(file, f'licenses/rust/{file.relative_to(rust).as_posix()}')
                   for file in sorted(rust.rglob('*')) if file.is_file()]
    for name in SPEECH_BUNDLES[platform]:
        bundle = build / name
        if bundle.is_dir():
            result += [(file, f'build/{name}/{file.name}') for file in sorted(bundle.iterdir()) if file.is_file()]
            notices = bundle / 'notices'
            if notices.is_dir():
                result += [(file, f'build/{name}/notices/{file.name}') for file in sorted(notices.iterdir()) if file.is_file()]
    if platform == 'linux':
        irodori = build / IRODORI_CPU_BUNDLE
        if irodori.is_dir():
            result += [(file, f'build/{IRODORI_CPU_BUNDLE}/{file.name}') for file in sorted(irodori.iterdir()) if file.is_file()]
            notices = irodori / 'notices'
            if notices.is_dir():
                result += [(file, f'build/{IRODORI_CPU_BUNDLE}/notices/{file.name}') for file in sorted(notices.iterdir()) if file.is_file()]
    # The readings' SudachiDict (sudachi_dictionary.py), required (SUDACHI_FILES).
    sudachi = build / 'sudachi'
    if sudachi.is_dir():
        result += [(file, f'build/sudachi/{file.name}') for file in sorted(sudachi.iterdir()) if file.is_file()]
    # CED-Tiny sound-event classifier (ced_tiny_model.py), required (CED_TINY_FILES).
    ced_tiny = build / 'ced-tiny'
    if ced_tiny.is_dir():
        result += [(ced_tiny / name, f'build/ced-tiny/{name}') for name in CED_TINY_FILES if (ced_tiny / name).is_file()]
    for name in runtime_libraries(platform):
        file = build / name
        if file.is_file():
            result.append((file, name))
    helpers = ['astarot-rvc-worker', 'astarot-voicevox-worker'] + (list(LINUX_HELPERS) if platform == 'linux' else [])
    for name in helpers:
        file = build / _exe(name, platform)
        if file.is_file():
            result.append((file, f'build/{file.name}'))
    if platform == 'windows':
        nscurl = root / 'distribution/nsis/licenses/nscurl'
        result += [(file, f'licenses/nscurl/{file.name}') for file in sorted(nscurl.iterdir()) if file.is_file()]
    else:
        pipewire = root / 'config/pipewire'
        if pipewire.is_dir():
            result += [(file, f'config/pipewire/{file.relative_to(pipewire).as_posix()}')
                       for file in sorted(pipewire.rglob('*')) if file.is_file()]
    return result


def missing(internal, platform):
    internal = Path(internal)
    return [name for name in required(platform)
            if not (internal / name).is_file()]


def unexpected(internal):
    """Undeclared files under `_internal/fonts/` or `_internal/licenses/noto-sans-jp/`."""
    internal = Path(internal)
    found = []
    for subdir in FONT_DIRS:
        folder = internal / subdir
        if not folder.exists() and not folder.is_symlink():
            continue
        if folder.is_symlink() or not folder.is_dir():
            found.append(subdir)
            continue
        for path in sorted(folder.rglob('*')):
            if path.is_dir() and not path.is_symlink():
                continue
            rel = path.relative_to(internal).as_posix()
            found.append(rel)
    return found


def stage(output, platform, build=ROOT / 'build', root=ROOT):
    """Replaces `output` with the staged files and returns what is still missing."""
    output = Path(output)
    if output.exists():
        shutil.rmtree(output)
    output.mkdir(parents=True)
    for source, name in pairs(platform, build, root):
        target = output / name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, target)
    return missing(output, platform)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--platform', choices=('windows', 'linux'),
                        default='windows' if sys.platform == 'win32' else 'linux')
    commands = parser.add_subparsers(dest='command', required=True)
    staging = commands.add_parser('stage', help='copy the shipped files into a fresh folder')
    staging.add_argument('--output', type=Path, default=ROOT / 'build/_internal')
    staging.add_argument('--build-dir', type=Path, default=ROOT / 'build')
    staging.add_argument('--allow-missing', action='store_true',
                         help='development: report what is missing but succeed (a debug build reads build/ in the checkout)')
    checking = commands.add_parser('check', help='list what a staged folder lacks')
    checking.add_argument('internal', type=Path)
    args = parser.parse_args(argv)
    if args.command == 'stage':
        absent = stage(args.output, args.platform, args.build_dir)
        extra = []
    else:
        absent = missing(args.internal, args.platform)
        extra = unexpected(args.internal)
    if extra:
        print(f'Unexpected CPUI font files in {args.platform} _internal: {", ".join(extra)}',
              file=sys.stderr)
    if absent:
        print(f'Missing from {args.platform} _internal: {", ".join(absent)}', file=sys.stderr)
    if extra or absent:
        return 0 if getattr(args, 'allow_missing', False) and not extra else 1
    print(f'{args.platform} _internal complete')
    return 0


if __name__ == '__main__':
    sys.exit(main())
