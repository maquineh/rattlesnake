#!/usr/bin/env python3
"""Executa a gramática de referência do Rattle via AnTT.

Grammar.file salta os corpos de função. Para este projeto, também extraímos
cada corpo com o lexer de Rust e testamos Grammar.body separadamente.
Não há expansão de macros, inferência de tipos nem verificação de contratos.
"""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

from pygments.lexers.rust import RustLexer
from pygments.token import Comment, String

ROOT = Path(__file__).resolve().parents[1]
ANTT_ROOT = Path(os.environ.get("ANTT_ROOT", ROOT.parent / "rattle" / "antt")).resolve()
UP = ANTT_ROOT.parent / "rattle"
ANTT = shutil.which(os.environ.get("ANTT", str(ANTT_ROOT / "target" / "release" / "antt")))
if not ANTT:
    raise SystemExit("Compile o AnTT ou indique o executável com ANTT.")

ANTT = str(Path(ANTT).resolve())

PRELUDE = """from Rattle.base.specs.Text use Text
use Rattle.syntax.specs.Grammar
from Rattle.syntax.specs.Input use from_source
from std.Bool use Bool, false, true
from std.List use List, [], ◌++◌, ◌∷◌
from std.Option use Option, some, none
from Prim.Native.Nat use ℕ

abbrev ok : {A : Type 0} → Option A → Bool
ok none = false
ok (some _) = true

abbrev joined : List Text → Text
joined [] = []
joined (first ∷ rest) = first ++ joined rest

abbrev pub value : List Bool
value = [
"""


def project():
    mounts = {}
    ref = UP / "reference"
    for directory in [ref / "mounts/syntax", ref / "mounts/lemmas", ref]:
        config = json.loads((directory / "antt-project.json").read_text(encoding="utf-8"))
        mounts.update({k: str((directory / v).resolve()) for k, v in config["mounts"].items()})
    return {"name": "Check", "mounts": mounts, "native-extensions": ["nat", "char", "string"]}


def bodies(source):
    chars = list(source)
    for offset, token, word in RustLexer().get_tokens_unprocessed(source):
        if token in String or token in Comment:
            chars[offset:offset + len(word)] = " " * len(word)
    # As pós-condições deste projeto ocupam uma linha cada.
    clean = re.sub(r"^[ \t]*ensures [^\n]+", lambda m: " " * len(m[0]), "".join(chars), flags=re.M)
    for match in re.finditer(r"\bfn\s+(\w+)", clean):
        start = clean.index("{", match.end())
        depth = 0
        for pos in range(start, len(clean)):
            depth += (clean[pos] == "{") - (clean[pos] == "}")
            if not depth:
                yield match[1], source[start:pos + 1]
                break
        else:
            raise ValueError(f"Corpo incompleto em {match[1]}")


def expression(kind, raw):
    data = raw.encode("utf-8")
    blocks = ["[ " + ", ".join(map(str, data[i:i + 64])) + " ]" for i in range(0, len(data), 64)]
    term = "(joined [ " + ", ".join(blocks) + " ])"
    if kind == "body":
        term = "(from_source " + term + ")"
    return f"  ok (Grammar.{kind} {term})"


def run(folder, name, items):
    terms = ",\n".join(expression(kind, raw) for _, kind, raw, _ in items)
    path = folder / "src" / "Lib.antt"
    path.write_text(PRELUDE + terms + "\n]\n", encoding="utf-8")
    result = subprocess.run(
        [ANTT, "nf", "--no-cache", "--whole", "--step-limit", "400000000000",
         "--memory-limit", "256GiB", "--process-memory", "3GiB", str(path), "value"],
        cwd=folder, capture_output=True, text=True, timeout=180,
        env={**os.environ, "RUST_MIN_STACK": "67108864"},
    )
    flags = re.findall(r"\b(true|false)\b", result.stdout)
    if result.returncode or len(flags) != len(items):
        raise SystemExit(f"{name}\n{result.stderr}\n{result.stdout[:500]}")
    for flag, (label, _, _, expected) in zip(flags, items):
        if (flag == "true") != expected:
            raise SystemExit(f"Falha em {name} / {label}")
    print(f"OK • {name} (total de verificações = {len(flags)})", flush=True)


with tempfile.TemporaryDirectory() as tmp:
    folder = Path(tmp)
    (folder / "src").mkdir()
    (folder / "antt-project.json").write_text(json.dumps(project()), encoding="utf-8")
    run(folder, "controles", [
        ("arquivo válido", "file", "fn f() { 123; }", True),
        ("assinatura inválida", "file", "fn f( { 123; }", False),
        ("corpo válido", "body", "{ 123; }", True),
        ("corpo inválido", "body", "{ let = ; }", False),
        ("sem abertura", "body", " 123; }", False),
    ])
    sources = sorted([*ROOT.glob("src/*.rt"), *ROOT.glob("*/src/*.rt")])
    count = 0
    for path in sources:
        src = path.read_text(encoding="utf-8")
        items = [("arquivo", "file", src, True)]
        items.extend((name, "body", body, True) for name, body in bodies(src))
        run(folder, path.relative_to(ROOT), items)
        count += len(items) - 1
    print(f"{len(sources)} arquivos .rt e {count} corpos de função.")
