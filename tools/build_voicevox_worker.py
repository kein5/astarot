"""Build the bundled VOICEVOX worker (native/voicevox, astarot-voicevox-worker) into build/.

The worker loads the C API of VOICEVOX CORE, VOICEVOX's ONNX Runtime and the Open JTalk
dictionary at run time from the runtime folder the user sets up after consent (ADR-019), so this
build downloads none of them and links none. The packages ship this worker only.
"""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
CRATE = ROOT / 'native/voicevox'
NAME = 'astarot-voicevox-worker' + ('.exe' if sys.platform == 'win32' else '')
# The profile of the RVC worker (tools/build_rvc_worker.py): thin LTO.
PROFILE = 'release-lto'


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('--output-dir', type=Path, default=ROOT / 'build')
    parser.add_argument('--target-dir', type=Path, help='cargo target directory (default: the workspace\'s target/)')
    parser.add_argument('--offline', action='store_true')
    args = parser.parse_args(argv)
    target = (args.target_dir or ROOT / 'target').resolve()
    command = ['cargo', 'build', '--profile', PROFILE, '--locked', '--manifest-path', str(CRATE / 'Cargo.toml'),
               '--features', 'worker', '--bin', 'astarot-voicevox-worker',
               '--target-dir', str(target), *(['--offline'] if args.offline else [])]
    print('+ ' + ' '.join(command), flush=True)
    subprocess.run(command, check=True, env=dict(os.environ))
    args.output_dir.mkdir(parents=True, exist_ok=True)
    destination = args.output_dir / NAME
    shutil.copy2(target / PROFILE / NAME, destination)
    print(destination)


if __name__ == '__main__':
    main()
