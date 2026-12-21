"""Package an already tested local release build and its dependency notices."""
import json
import hashlib
import subprocess
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "dist"
OUT.mkdir(exist_ok=True)
meta = json.loads(subprocess.check_output([
    "cargo", "metadata", "--offline", "--locked", "--format-version", "1",
    "--filter-platform", "x86_64-pc-windows-msvc"
], cwd=ROOT))
names, notices = [], {}
for package in meta["packages"]:
    if package["source"] is None:
        continue
    label = f'{package["name"]} {package["version"]}'
    names.append(f'{label}   {package["license"]}   {package["repository"] or ""}')
    root = Path(package["manifest_path"]).parent
    sources = [p for p in root.iterdir() if p.is_file() and
               p.name.lower().startswith(("copyright", "license", "licence", "unlicense", "notice", "copying"))]
    if package["name"] == "epaint_default_fonts":
        sources.extend(root.rglob("*.txt"))
    for source in sources:
        s = source.read_text(encoding="utf-8", errors="replace").strip()
        notices.setdefault(s, []).append(f"{label}   {source.name}")
lines = ["Lumen for Windows", "Dependency list and licence texts from the Cargo packages", "", *sorted(names),
         "", "Phosphor Icons    MIT    Copyright (c) Phosphor Icons", "https://github.com/phosphor-icons/core",
         "The Apache License, Version 2.0 also applies to AccessKit, egui, eframe, gl_generator, khronos_api and profiling.",
         "The Boost Software License 1.0 also applies to clipboard-win."]
for body, sources in notices.items():
    lines.extend(["", "=" * 65, "", *sources, "", body])
(OUT / "THIRD-PARTY-NOTICES.txt").write_text("\n".join(lines),encoding="utf-8")
exe = ROOT / "target/release/lumen.exe"
digest = hashlib.sha256(exe.read_bytes()).hexdigest()
(OUT / "SHA256.txt").write_text(digest + "  Lumen.exe\n",encoding="ascii")
archive = OUT / "Lumen-Windows-x64.zip"
with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=8) as z:
    for source in [exe, ROOT / "tools/Setup-Lumen.ps1", ROOT / "README.md", OUT / "THIRD-PARTY-NOTICES.txt", OUT / "SHA256.txt"]:
        z.write(source, "Lumen.exe" if source == exe else source.name)
    samples=ROOT / "evidence/Studio"
    if samples.is_dir():
        approved={"Artwork pack.zip","Cape at dusk.svg","Colour guide.pdf","Cover brief.docx","Drive coupling.stl",
                  "Print sizes.xlsx","Studio notes.txt","Drawings/Beacon.obj","Exports/Coast study.jpg","Exports/Dusk proof.png"}
        for name in sorted(approved):
            p = samples / name
            if p.is_file():
                z.write(p, "Studio/" + name)
with zipfile.ZipFile(archive) as z:
    assert z.testzip() is None
    assert hashlib.sha256(z.read("Lumen.exe")).hexdigest() == digest
    print("Verified", archive, archive.stat().st_size, "bytes", len(z.namelist()), "files")
