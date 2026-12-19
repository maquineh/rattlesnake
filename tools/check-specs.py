#!/usr/bin/env python3
"""Confere os lemas AnTT isolados, sem exigir o compilador Rattle."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

root = Path(__file__).resolve().parents[1]
antt = Path(os.environ.get("ANTT_ROOT", root.parent / "rattle" / "antt")).resolve()
binary = os.environ.get("ANTT", str(antt / "target" / "release" / "antt"))
if not (antt / "lib" / "native").is_dir():
    raise SystemExit("Indique a pasta antt do repositório com ANTT_ROOT.")
if not shutil.which(binary):
    raise SystemExit("Compile o AnTT ou indique o executável com ANTT.")
project = {
    "name": "SnakePolicy",
    "mounts": {"std": str(antt / "lib"), "native": str(antt / "lib" / "native")},
    "native-extensions": ["nat"],
}
with tempfile.TemporaryDirectory() as folder:
    temp = Path(folder)
    shutil.copytree(root / "policy" / "specs", temp / "src")
    (temp / "antt-project.json").write_text(json.dumps(project), encoding="utf-8")
    subprocess.run([str(Path(shutil.which(binary)).resolve()), "check", "--no-cache", "src"], cwd=temp, check=True)
print("OK • especificação e lemas AnTT. A verificação dos arquivos .rt é separada.")
