"""Build an unpublished Linux x86_64 tar.gz candidate: the app and its `_internal` folder.

The CPUI app (native/app) runs the Rust core in process and ships as `astarot`.
`_internal` holds what tools/app_resources.py lists for Linux: both pinned speech.cpp builds
(the Vulkan build in build/speechcpp, the CPU build in build/speechcpp-cpu; the user chooses in
the settings which one runs), the RVC worker, the audio and capture helpers, the readings'
dictionary (SudachiDict full), the PipeWire configuration and the license texts. Only --download-ced-tiny permits fetching the pinned sound classifier.
System dependencies are documented in docs/internals/linux-build-pipeline.md.
"""
import argparse
import json
import tomllib
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys

try:
    from .app_resources import (INCLUDE_CPUI_FONTS_ENV, resolve_include_cpui_fonts,
                                stage as stage_resources)
    from .ced_tiny_model import archive_name as ced_tiny_archive_name, ensure as ensure_ced_tiny
    from .irodori_cpu_bundle import (fetch_archive as fetch_irodori_cpu_archive,
                                     load_manifest as load_irodori_cpu_manifest,
                                     stage_bundle as stage_irodori_cpu_bundle,
                                     verify_bundle as verify_irodori_cpu_bundle)
    from .linux_package import check_tree, inventory, normalize_modes, pack
    from .speechcpp_bundle import stage_bundle, fetch_archive, load_manifest, verify_bundle
    from .runtime_libraries import stage as stage_runtime_libraries
    from .sudachi_dictionary import SHIPPED_EDITION, archive_name, ensure as ensure_dictionary
except ImportError:
    from app_resources import (INCLUDE_CPUI_FONTS_ENV, resolve_include_cpui_fonts,
                               stage as stage_resources)
    from ced_tiny_model import archive_name as ced_tiny_archive_name, ensure as ensure_ced_tiny
    from irodori_cpu_bundle import (fetch_archive as fetch_irodori_cpu_archive,
                                    load_manifest as load_irodori_cpu_manifest,
                                    stage_bundle as stage_irodori_cpu_bundle,
                                    verify_bundle as verify_irodori_cpu_bundle)
    from linux_package import check_tree, inventory, normalize_modes, pack
    from speechcpp_bundle import stage_bundle, fetch_archive, load_manifest, verify_bundle
    from runtime_libraries import stage as stage_runtime_libraries
    from sudachi_dictionary import SHIPPED_EDITION, archive_name, ensure as ensure_dictionary

ROOT = Path(__file__).resolve().parents[1]


def prepare_work(path):
    path = Path(path)
    if path.is_symlink():
        raise ValueError('dedicated build directory must not be a symlink')
    work = path.resolve()
    marker = work / '.vrct-linux-build'
    if work == ROOT or work in ROOT.parents:
        raise ValueError('choose a dedicated build directory')
    if work.exists() and any(work.iterdir()) and (not marker.is_file() or marker.read_text(encoding='utf-8') != 'VRCT-VOX Linux staging v1\n'):
        raise ValueError('refusing an existing nonempty directory: choose a dedicated build directory')
    work.mkdir(parents=True, exist_ok=True)
    marker.write_text('VRCT-VOX Linux staging v1\n', encoding='utf-8')
    return work


def run(argv, *, cwd=ROOT, env=None):
    print('+ ' + ' '.join(map(str, argv)), flush=True)
    subprocess.run(list(map(str, argv)), cwd=cwd, env=env, check=True)


# Shipped in _internal/docs. The setup steps for users are in the user guide (site/).
SHIPPED_DOCS = ('licensing.md', 'linux-build-pipeline.md')

# Both speech.cpp builds ship in one package, each in its own folder of _internal/build
# (app_resources.SPEECH_BUNDLES): (pinned variant, folder).
SPEECH_BUILDS = (('linux-x64-vulkan', 'speechcpp'), ('linux-x64-cpu', 'speechcpp-cpu'))
# Linux-only fast CPU TTS runtime (ADR-031): (pinned variant, folder).
IRODORI_CPU_BUILD = ('linux-x64', 'irodori-cpu')
# The package's own name part: one package per architecture, with both builds.
PACKAGE_VARIANT = 'linux-x64'


def speech_archives(manifest, directory):
    """{variant: path of its pinned archive in `directory`} for both builds."""
    return {variant: Path(directory) / manifest['assets'][variant]['name'] for variant, _ in SPEECH_BUILDS}


def irodori_cpu_archive(manifest, directory):
    """Path of the pinned irodori-cpu archive in `directory`."""
    variant, _ = IRODORI_CPU_BUILD
    return Path(directory) / manifest['assets'][variant]['name']


def dictionary_archive(directory):
    """Where the build keeps the archive of the shipped SudachiDict: beside the speech.cpp ones."""
    return Path(directory) / archive_name(SHIPPED_EDITION)


def ced_tiny_archive(directory):
    """Where the build keeps the pinned CED-Tiny ONNX file: beside the speech.cpp archives."""
    return Path(directory) / ced_tiny_archive_name()


def stage_internal(work, archives, *, app='cpui', offline=False, download=False, dictionary=None, irodori_cpu=None, ced_tiny=None, download_ced_tiny=False, include_cpui_fonts=False):
    """Builds the helpers and returns the staged `_internal` folder (tools/app_resources.py).

    `archives` maps each variant of SPEECH_BUILDS to its pinned speech.cpp archive; `dictionary`
    is the SudachiDict archive (`dictionary_archive`, in `work` when None); `irodori_cpu` is the
    pinned irodori-cpu archive (`irodori_cpu_archive`, in `work` when None)."""
    build = work / 'build'
    if build.exists():
        shutil.rmtree(build)
    build.mkdir()
    run([sys.executable, ROOT / 'tools/build_voice_gate.py', '--output-dir', build])
    run([sys.executable, ROOT / 'tools/build_rvc_worker.py', '--output-dir', build,
         '--target-dir', work / 'cargo-rvc', *(['--offline'] if offline else [])])
    # The VOICEVOX worker (ADR-019), in the same target folder: the two share most crates.
    run([sys.executable, ROOT / 'tools/build_voicevox_worker.py', '--output-dir', build,
         '--target-dir', work / 'cargo-rvc', *(['--offline'] if offline else [])])
    # The license texts of the Rust crates in astarot and the worker (NOTICE.md).
    run([sys.executable, ROOT / 'tools/rust_licenses.py', '--output', build / 'licenses/rust',
         '--platform', 'linux', '--app', app, *(['--offline'] if offline else [])])
    manifest = load_manifest()
    for variant, folder in SPEECH_BUILDS:
        archive = archives[variant]
        if download and not archive.exists():
            fetch_archive(manifest['assets'][variant], archive)
        stage_bundle(archive, build / folder, manifest['assets'][variant])
        verify_bundle(build / folder)
    irodori_manifest = load_irodori_cpu_manifest()
    irodori_variant, irodori_folder = IRODORI_CPU_BUILD
    irodori_asset = irodori_manifest['assets'][irodori_variant]
    irodori_path = irodori_cpu if irodori_cpu is not None else irodori_cpu_archive(irodori_manifest, work)
    if download and not irodori_path.exists():
        fetch_irodori_cpu_archive(irodori_asset, irodori_path)
    stage_irodori_cpu_bundle(irodori_path, build / irodori_folder, irodori_asset)
    verify_irodori_cpu_bundle(build / irodori_folder)
    # ONNX Runtime and the OpenVR client library, pinned like the engine binaries (issue #509).
    stage_runtime_libraries('linux', build, download=download)
    # The readings' dictionary, the edition the packages ship (decision 3, issue #924).
    ensure_dictionary(SHIPPED_EDITION, build / 'sudachi',
                      archive=dictionary if dictionary is not None else dictionary_archive(work), download=download)
    # The CED-Tiny sound-event classifier (Apache-2.0, #386).
    ensure_ced_tiny(build / 'ced-tiny',
                    archive=ced_tiny if ced_tiny is not None else ced_tiny_archive(work), download=download_ced_tiny)
    internal = work / 'internal'
    missing = stage_resources(internal, 'linux', build=build, include_cpui_fonts=include_cpui_fonts)
    if missing:
        raise ValueError(f'Missing from the Linux _internal folder: {", ".join(missing)}')
    (internal / 'docs').mkdir()
    for name in SHIPPED_DOCS:
        shutil.copyfile(ROOT / 'docs/internals' / name, internal / 'docs' / name)
    check_tree(internal)
    return internal


APPS = ('cpui',)


def build_cpui(work, profile, *, offline=False):
    """Builds the CPUI app (native/app) for a Linux package and returns its executable.

    ASTAROT_LINUX_BUNDLE makes it find `_internal` beside itself and keep the settings in the XDG
    folders, as in a package (native/app/src/folders.rs). It links the host's
    libpipewire for the audio devices (the `pipewire` feature), and nothing of GTK or WebKit."""
    env = dict(os.environ, ASTAROT_LINUX_BUNDLE='1', CARGO_TARGET_DIR=str(work / 'cargo'))
    env.setdefault('CARGO_BUILD_JOBS', '4')
    if offline:
        env['CARGO_NET_OFFLINE'] = 'true'
    run(['cargo', 'build', '--locked', '--profile', 'release' if profile == 'release' else 'dev',
         '-p', 'astarot-app', '--bin', 'astarot-app', '--features', 'pipewire'], env=env)
    return work / 'cargo' / profile / 'astarot-app'


def build_cli(work, profile, *, offline=False):
    """Builds `astarot-cli` (native/graph-cli) for a Linux package (ADR-029).

    ASTAROT_LINUX_BUNDLE makes it resolve the same XDG state directory as the packaged app."""
    env = dict(os.environ, ASTAROT_LINUX_BUNDLE='1', CARGO_TARGET_DIR=str(work / 'cargo'))
    env.setdefault('CARGO_BUILD_JOBS', '4')
    if offline:
        env['CARGO_NET_OFFLINE'] = 'true'
    run(['cargo', 'build', '--locked', '--profile', 'release' if profile == 'release' else 'dev',
         '-p', 'astarot-cli', '--bin', 'astarot-cli'], env=env)
    return work / 'cargo' / profile / 'astarot-cli'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--work-dir', type=Path, default=ROOT / 'build/linux')
    parser.add_argument('--output-dir', type=Path, default=ROOT / 'build/linux/artifacts')
    source = parser.add_mutually_exclusive_group()
    source.add_argument('--speech-archive-dir', type=Path,
                        help='a folder holding both pinned speech.cpp archives and the SudachiDict full archive '
                             f'under their release names, the irodori-cpu archive and {ced_tiny_archive_name()}')
    parser.add_argument('--download-ced-tiny', action='store_true',
                        help=f'allow downloading {ced_tiny_archive_name()} for sound captions, including with --resources-only')
    source.add_argument('--download-speech', action='store_true', help='fetch only the pinned engine binaries, runtime libraries and readings dictionary, never weights')
    parser.add_argument('--profile', choices=('debug', 'release'), default='release')
    parser.add_argument('--app', choices=APPS, default=APPS[0],
                        help='the app the package carries: the CPUI app (native/app)')
    parser.add_argument('--resources-only', action='store_true',
                        help='stage and inspect _internal only; no distributable is produced')
    parser.add_argument('--offline', action='store_true', help='use cached Cargo dependencies')
    parser.add_argument('--appimage', action='store_true', help='also package/inspect an AppImage candidate')
    parser.add_argument('--download-appimage-tools', action='store_true', help='fetch pinned build tools for --appimage')
    parser.add_argument('--include-cpui-fonts', action=argparse.BooleanOptionalAction, default=None,
                        help=f'stage the CPUI bundled Noto Sans JP font and OFL notices (or set {INCLUDE_CPUI_FONTS_ENV}=1)')
    args = parser.parse_args()
    include_cpui_fonts = resolve_include_cpui_fonts(args.include_cpui_fonts)
    if sys.platform != 'linux' or platform.machine() not in ('x86_64', 'AMD64'):
        parser.error('Linux x86_64 required (no cross compilation)')
    if not (args.speech_archive_dir or args.download_speech):
        parser.error('--speech-archive-dir or explicit --download-speech is required')
    work = prepare_work(args.work_dir)
    archive_dir = args.speech_archive_dir.resolve() if args.speech_archive_dir else work
    model = ced_tiny_archive(archive_dir)
    if not model.is_file() and not args.download_ced_tiny:
        parser.error(f'provide {model} or explicitly allow --download-ced-tiny')
    archives = speech_archives(load_manifest(), archive_dir)
    irodori_path = irodori_cpu_archive(load_irodori_cpu_manifest(), archive_dir)
    internal = stage_internal(work, archives, app=args.app, offline=args.offline, download=args.download_speech,
                              dictionary=dictionary_archive(archive_dir),
                              irodori_cpu=irodori_path,
                              ced_tiny=model, download_ced_tiny=args.download_ced_tiny,
                              include_cpui_fonts=include_cpui_fonts)
    if args.resources_only:
        print(f'Staged _internal ready: {internal}')
        return
    binary = build_cpui(work, args.profile, offline=args.offline)
    cli_binary = build_cli(work, args.profile, offline=args.offline)
    # The tar.gz unpacks to this folder (VRCT-VOX up to 0.6.x).
    candidate = work / 'candidate/ASTAROT'
    if candidate.exists():
        shutil.rmtree(candidate)
    candidate.mkdir(parents=True)
    shutil.copytree(internal, candidate / '_internal', symlinks=True)
    shutil.copy2(binary, candidate / 'astarot')
    shutil.copy2(cli_binary, candidate / 'astarot-cli')
    normalize_modes(candidate)
    check_tree(candidate, require_runtime=True, include_cpui_fonts=include_cpui_fonts)
    for _, folder in SPEECH_BUILDS:
        verify_bundle(candidate / '_internal/build' / folder)
    verify_irodori_cpu_bundle(candidate / '_internal/build' / IRODORI_CPU_BUILD[1])
    version = tomllib.loads((ROOT / "native/app/Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    report = {'schema': 1, 'version': version, 'app': args.app, 'profile': args.profile, 'variant': PACKAGE_VARIANT,
              'speech_builds': [variant for variant, _ in SPEECH_BUILDS],
              'include_cpui_fonts': include_cpui_fonts,
              'platform': platform.platform(), 'libc': platform.libc_ver(),
              'commit': subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip(),
              'dirty': bool(subprocess.check_output(['git', 'status', '--porcelain', '--untracked-files=no'], cwd=ROOT)),
              'files': inventory(candidate),
              'limitations': ['Not a license clearance; review all native-library and dependency obligations before publication.',
                              'No Windows validation; Linux ABI requirements depend on the recorded build host.']}
    (candidate / 'build-manifest.json').write_text(json.dumps(report, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')
    (candidate / 'build-manifest.json').chmod(0o644)
    args.output_dir.mkdir(parents=True, exist_ok=True)
    # The release file's name (ADR-014, 2.10; VRCT-VOX-… up to 0.6.x).
    output = args.output_dir / f'ASTAROT-{version}-{PACKAGE_VARIANT}-{args.profile}.tar.gz'
    pack(candidate, output, include_cpui_fonts=include_cpui_fonts)
    shutil.copyfile(candidate / 'build-manifest.json', output.with_suffix('').with_suffix('.manifest.json'))
    print(f'Unpublished candidate: {output.resolve()}')
    if args.appimage:
        run([sys.executable, ROOT / 'tools/build_appimage.py', '--candidate', candidate,
             '--work-dir', work / 'appimage', '--tools-dir', work / 'appimage-tools',
             '--output-dir', args.output_dir,
             '--include-cpui-fonts' if include_cpui_fonts else '--no-include-cpui-fonts',
             *(['--download-tools'] if args.download_appimage_tools else [])])


if __name__ == '__main__':
    main()
