"""Build the Windows release and refresh the project folder's launcher."""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import traceback
from datetime import datetime


ROOT = Path(__file__).resolve().parent
COLORS = {"blue": "94", "green": "92", "orange": "38;5;208", "red": "91"}


def status(message, color, stream=None):
    stream = sys.stdout if stream is None else stream
    if stream.isatty():
        message = f"\033[{COLORS[color]}m{message}\033[0m"
    print(message, file=stream, flush=True)


def main():
    status("[1/2] Building XA Notes (release)", "blue")
    env = os.environ.copy()
    cargo_home = Path(env.get("CARGO_HOME") or Path.home() / ".cargo")
    env["PATH"] = os.pathsep.join([env.get("PATH", ""), str(cargo_home / "bin")])
    cargo = shutil.which("cargo.exe", path=env["PATH"])
    if not cargo:
        raise FileNotFoundError("Install the stable Rust MSVC toolchain to build XA Notes.")

    target = ROOT / "target"
    subprocess.run(
        [cargo, "build", "--release", "--locked", "--bin", "xa-notes", "--target-dir", str(target)],
        cwd=ROOT, env=env, check=True,
    )
    exe = target / "release" / "xa-notes.exe"
    if not exe.is_file():
        raise FileNotFoundError(exe)
    status(f"Built {exe}", "green")
    status("[2/2] Refreshing the XA Notes shortcut", "blue")
    env["XA_BUILD_EXE"] = str(exe)
    subprocess.run(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", """
        $ErrorActionPreference = 'Stop'
        $shell = New-Object -ComObject WScript.Shell
        $link = $shell.CreateShortcut((Join-Path $PWD 'XA Notes.lnk'))
        $link.TargetPath = $env:XA_BUILD_EXE
        $link.WorkingDirectory = $PWD.Path
        $link.Description = 'Open XA Notes'
        $link.Save()
        """],
        cwd=ROOT, env=env, check=True,
    )
    status(f"Build complete. Launch with {ROOT / 'XA Notes.lnk'}", "green")


if __name__ == "__main__":
    if os.name == "nt" and sys.stdout.isatty():
        os.system("")  # Enable ANSI colors in the Windows console.
    result = 0
    try:
        main()
    except KeyboardInterrupt:
        status("Build cancelled.", "orange")
        result = 130
    except Exception:
        result = 1
        details = traceback.format_exc()
        status(details.rstrip(), "red", sys.stderr)
        log = ROOT / "build-error.log"
        try:
            log.write_text(f"{datetime.now()}\n{details}", encoding="utf-8")
            status(f"Error details saved to {log}", "orange")
        except OSError as error:
            status(f"Could not save error details: {error}", "orange")
    finally:
        if "--no-pause" not in sys.argv and sys.stdin.isatty():
            status("Press Enter to exit...", "orange")
            try:
                input()
            except (EOFError, KeyboardInterrupt):
                pass
    sys.exit(result)
