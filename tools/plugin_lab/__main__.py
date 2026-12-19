"""Run from the repository root with Python 3.14 on Linux x86_64.

python -m tools.plugin_lab register [path/to/plugin.json]
python -m tools.plugin_lab demo [--mode identity] [--display right]

Registration copies just plugin.json and its sibling program into build/plugin-lab.
Use the bundled plugin.json as a sample of this private format. Only the demo
starts a process, always the repository fixture. Approval expires on stop.
"""

import argparse
import asyncio
import platform
import sys
from pathlib import Path

from .branch import FIXTURE, Branch, Target
from .registry import manifest, register


def choose():
    try:
        from tkinter import Tk, filedialog, TclError
    except ImportError as error:
        raise ValueError("Install Tk or pass the path to plugin.json") from error
    try:
        root = Tk()
    except TclError as error:
        raise ValueError(
            "No display available. Pass the path to plugin.json"
        ) from error
    root.withdraw()
    try:
        return filedialog.askopenfilename(
            title="Select plugin.json for display only",
            filetypes=[("Plugin manifest", "plugin.json")],
        )
    finally:
        root.destroy()


def describe(entry):
    info = manifest(entry.verify()["plugin.json"])
    print(info["id"], info["version"], info["license"], info["program"])
    print(info["os"], info["arch"], " | text.final → text.final | local display only")
    if (info["os"], info["arch"]) != (sys.platform, platform.machine()):
        print("The declared platform does not match this system.")
    print("SHA-256", entry.sha256)


async def demo(entry, display, mode):
    branch = Branch(Target(entry, "demo", display, mode))
    shown = branch.preview()
    describe(entry)
    print(
        f"Bundled test child only. Synthetic text → demo ({mode}) → {display} preview."
    )
    if input("Type allow to approve this route once: ") != "allow":
        return
    branch.approve(shown)
    if input("Type start to launch the test child: ") != "start":
        return
    await branch.start()
    try:
        for text in ("  example   ", "テスト  ", "   "):
            result = await branch.transform(text)
            print(f"{display}: {text!r} → {result!r}")
    finally:
        await branch.stop()


def main():
    parser = argparse.ArgumentParser(
        description="Synthetic final-text lab (Linux x86_64)"
    )
    parser.add_argument("--store", type=Path, default=Path("build/plugin-lab"))
    commands = parser.add_subparsers(dest="command", required=True)
    add = commands.add_parser("register", help="copy for display only, never execute")
    add.add_argument("manifest", nargs="?", help="omit to open the file picker")
    run = commands.add_parser("demo", help="test only the bundled child")
    run.add_argument("--display", choices=["left", "right"], default="left")
    run.add_argument("--mode", choices=["trim", "identity"], default="trim")
    args = parser.parse_args()
    if (sys.platform, platform.machine()) != ("linux", "x86_64"):
        parser.error("this experiment requires Linux x86_64")
    try:
        if args.command == "register":
            selected = args.manifest or choose()
            if selected:
                describe(register(Path(selected), args.store))
                print("Registered for display only. Third-party execution is disabled.")
        else:
            asyncio.run(demo(register(FIXTURE, args.store), args.display, args.mode))
    except (ValueError, RecursionError, EOFError, OSError) as error:
        parser.exit(1, f"Stopped ({type(error).__name__}): {error}\n")


if __name__ == "__main__":
    main()
