"""Smoke-test an isolated wheel install and archive the same native executable."""

import os
import shutil
import subprocess
import sys
from importlib.metadata import distribution
from pathlib import Path
from tempfile import TemporaryDirectory


package = distribution("puc-cli")
tag = f"v{package.version}"
if os.environ.get("GITHUB_REF_TYPE") == "tag" and os.environ["GITHUB_REF_NAME"] != tag:
    sys.exit(f"Expected tag {tag} for this wheel")

windows = sys.platform == "win32"
name = "puc.exe" if windows else "puc"
with TemporaryDirectory() as tmp:
    # Exercise the installed binary without the source tree or wheel-only libraries.
    binary = shutil.copy2(shutil.which(name), Path(tmp) / name)
    fixture = Path("tests/fixtures/pos.seml").resolve()
    subprocess.run([binary, "--version"], cwd=tmp, check=True)
    subprocess.run([binary, "docs", "examples"], cwd=tmp, check=True, stdout=subprocess.DEVNULL)
    subprocess.run([binary, "seml", "--threads", "1", "pos", fixture], cwd=tmp, check=True)

    for source, dest in [
        ("LICENSE", "LICENSE"),
        ("crates/pvz-emulator-sys/vendor/LICENSE", "LICENSE-pvz-emulator"),
        ("THIRD-PARTY-NOTICES.txt", "THIRD-PARTY-NOTICES.txt"),
    ]:
        (Path(tmp) / dest).write_text(package.read_text(f"licenses/{source}"), encoding="utf-8")

    archive = Path("dist") / f"puc-{tag}-{sys.argv[1]}"
    shutil.make_archive(str(archive), "zip" if windows else "gztar", tmp)
