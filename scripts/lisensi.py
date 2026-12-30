"""Mengumpulkan teks lisensi setiap pustaka yang ikut ke dalam aplikasi, lalu mencetaknya.

    python3 -I scripts/lisensi.py --target aarch64-apple-darwin [--features pilot]
"""

import argparse
import json
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
NAMES = ("license", "licence", "copying", "notice", "copyright")

args = argparse.ArgumentParser()
args.add_argument("--target", required=True)
args.add_argument("--features", default="")
args = args.parse_args()

choice = ["--features", args.features] if args.features else []
tree = subprocess.run(
    ["cargo", "tree", "--locked", "-p", "cosmus-desktop", "-e", "normal", "--target", args.target, "--prefix", "none"]
    + ["-f", "{p}", *choice],
    cwd=ROOT, check=True, capture_output=True, encoding="utf-8",
).stdout
used = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
packages = json.loads(
    subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", args.target],
        cwd=ROOT, check=True, capture_output=True, encoding="utf-8",
    ).stdout
)["packages"]

# Teks yang sama hanya dicetak sekali, dengan daftar pustaka yang memakainya.
texts, bare = {}, []
for package in sorted(packages, key=lambda package: package["name"]):
    label = f'{package["name"]} {package["version"]}'
    if package["source"] is None or (package["name"], f'v{package["version"]}') not in used:
        continue
    folder = pathlib.Path(package["manifest_path"]).parent
    files = [path for path in sorted(folder.iterdir()) if path.is_file() and path.name.lower().startswith(NAMES)]
    if not files:
        bare.append(f'{label}: {package["license"]}, {package["repository"] or "tanpa alamat"}')
    for path in files:
        text = path.read_text(encoding="utf-8", errors="replace").strip()
        texts.setdefault(text, []).append(label)

out = sys.stdout
out.reconfigure(encoding="utf-8", newline="\n")
out.write("COSMUS memakai pustaka berikut. Setiap teks lisensi berlaku untuk pustaka yang disebut di atasnya.\n")
others = [("assets/icons/LICENSE", "Ikon Lucide")]
if "apple" in args.target:
    others += [("runtime/macos-arm64/LICENSE", "llama.cpp")]
if "windows" in args.target:
    others += [("runtime/windows-x64/LICENSE", "llama.cpp"), ("runtime/windows-x64/LICENSE-LLVM-OpenMP", "LLVM OpenMP")]
for path, label in others:
    path = ROOT / path
    if path.exists():
        texts.setdefault(path.read_text(encoding="utf-8").strip(), []).append(label)
for text, labels in texts.items():
    out.write(f'\n{"=" * 100}\n{", ".join(dict.fromkeys(labels))}\n{"=" * 100}\n\n{text}\n')
if bare:
    out.write("\nPustaka tanpa berkas lisensi di paketnya, dengan lisensi yang dinyatakan pembuatnya:\n\n")
    out.write("\n".join(bare) + "\n")
