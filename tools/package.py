"""Package a tested local build. Public releases include notices in the ZIP."""

import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parent.parent
ARCHIVE = "Lumen-Windows-x64.zip"
NOTICES = "THIRD-PARTY-NOTICES.txt"
PARTS = (
    "Axial fan.stl",
    "Belt pulley.stl",
    "Drive coupling.stl",
    "Gear wheel.stl",
    "Mount block.stl",
    "Shaft collar.stl",
)
SAMPLES = (
    "Artwork pack.zip",
    "Cape at dusk.svg",
    "Colour guide.pdf",
    "Cover brief.docx",
    "Drawings/Beacon.obj",
    "Drive coupling.stl",
    "Exports/Coast study.jpg",
    "Exports/Dusk proof.png",
    "Print sizes.xlsx",
    "References/Palette.json",
    "Studio notes.txt",
)


def notices():
    meta = json.loads(subprocess.check_output([
        "cargo", "metadata", "--offline", "--locked", "--format-version", "1",
        "--filter-platform", "x86_64-pc-windows-msvc",
    ], cwd=ROOT))
    names, texts = [], {}
    for package in meta["packages"]:
        if package["source"] is None:
            continue
        label = f'{package["name"]} {package["version"]}'
        names.append(f'{label}   {package["license"]}   {package["repository"] or ""}')
        root = Path(package["manifest_path"]).parent
        sources = [
            p for p in root.iterdir()
            if p.is_file() and p.name.lower().startswith(
                ("copyright", "license", "licence", "unlicense", "notice", "copying")
            )
        ]
        if package["name"] == "epaint_default_fonts":
            sources.extend(root.rglob("*.txt"))
        for source in sorted(sources):
            body = source.read_text(encoding="utf-8", errors="replace").strip()
            texts.setdefault(body, []).append(f"{label}   {source.name}")
    lines = [
        "Lumen for Windows", "Dependency list and licence texts from the Cargo packages",
        "", *sorted(names), "", "Phosphor Icons    MIT    Copyright (c) Phosphor Icons",
        "https://github.com/phosphor-icons/core",
        "The Apache License, Version 2.0 also applies to AccessKit, egui, eframe, gl_generator, khronos_api and profiling.",
        "The Boost Software License 1.0 also applies to clipboard-win.",
    ]
    for body, sources in texts.items():
        lines.extend(["", "=" * 65, "", *sources, "", body])
    return "\n".join(lines).encode("utf-8")


def markers(values):
    return {
        value.encode(encoding).lower()
        for text in values if text
        for value in (text, text.lower(), text.upper())
        for encoding in ("utf-8", "utf-16-le", "utf-16-be")
    }


def check_public(files, target):
    profile = os.environ.get("USERPROFILE")
    if not profile:
        raise ValueError("A Windows user profile is required for public path checks.")
    private = set()
    for path in (ROOT, target, Path(profile)):
        private.update((str(path), path.as_posix(), str(path).replace("\\", "\\\\")))
    paths = markers(private)
    accounts = markers([os.environ.get("USERNAME"), Path(profile).name])

    def check(name, data, depth=0):
        folded = data.lower()
        if any(token in folded for token in paths):
            raise ValueError(f"Private build path detected in {name}.")
        # A copyright holder in the dependency notices may have the same
        # first name as the Windows account. Never rewrite attribution.
        if name == "Lumen.exe" and any(token in folded for token in accounts):
            raise ValueError("Windows account name detected in Lumen.exe.")
        if name.lower().endswith((".zip", ".docx", ".xlsx")):
            if depth >= 3:
                raise ValueError("Too many nested sample archives.")
            with zipfile.ZipFile(io.BytesIO(data)) as nested:
                if sum(f.file_size for f in nested.infolist()) > 64 * 1024 * 1024:
                    raise ValueError("Sample archive exceeds the validation limit.")
                for entry in nested.infolist():
                    check(f"{name}/{entry.filename}", nested.read(entry), depth + 1)

    for name, data in files.items():
        check(name, data)


def members(exe, public):
    program = exe.read_bytes()
    if public:
        pe = int.from_bytes(program[60:64], "little")
        if not program.startswith(b"MZ") or program[pe:pe + 6] != b"PE\0\0\x64\x86":
            raise ValueError("Expected a Windows x64 release executable.")
    checksum = hashlib.sha256(program).hexdigest()
    files = {
        "Lumen.exe": program,
        "SHA256.txt": f"{checksum}  Lumen.exe\n".encode("ascii"),
        NOTICES: notices(),
    }

    def add(path, name):
        if path.resolve(strict=True) != path:
            raise ValueError(f"Refusing to package a linked source for {name}.")
        files[name] = path.read_bytes()

    add(ROOT / "tools/Setup-Lumen.ps1", "Setup-Lumen.ps1")
    add(ROOT / "README.md", "README.md")
    for name in ("LICENSE", "docs/lumen.png", "docs/parts.webp"):
        if (ROOT / name).is_file():
            add(ROOT / name, name)

    samples = ROOT / "samples/Studio"
    if not public and not samples.is_dir():
        samples = ROOT / "evidence/Studio"
    for name in SAMPLES:
        if (samples / name).is_file():
            add(samples / name, "Studio/" + name)
        elif public:
            raise FileNotFoundError(name)
    for name in PARTS:
        part = ROOT / "samples/Parts" / name
        if public or part.is_file():
            add(part, "Parts/" + name)
    return files


def build(public):
    default = "target/public" if public else "target"
    target = (ROOT / (os.environ.get("CARGO_TARGET_DIR") or default)).resolve()
    files = members(target / "release/lumen.exe", public)
    if public:
        check_public(files, target)

    out = ROOT / ("dist/public" if public else "dist")
    if out.resolve() != out:
        raise ValueError("Refusing to write to a linked distribution folder.")
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        stage = Path(tmp)
        archive = stage / ARCHIVE
        with zipfile.ZipFile(archive, "w") as z:
            for name, data in files.items():
                # Avoid embedding local file times and platform attributes.
                item = zipfile.ZipInfo(name)
                item.create_system = 0
                item.external_attr = 0x20
                z.writestr(item, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=8)
        with zipfile.ZipFile(archive) as z:
            if z.namelist() != list(files) or any(z.read(name) != data for name, data in files.items()):
                raise ValueError("Archive verification failed.")

        if public:
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            (stage / "SHA256SUMS.txt").write_bytes(f"{digest}  {ARCHIVE}\n".encode("ascii"))
        else:
            for name in (NOTICES, "SHA256.txt"):
                (stage / name).write_bytes(files[name])
        for asset in stage.iterdir():
            asset.replace(out / asset.name)
    print("Verified", (out / ARCHIVE).relative_to(ROOT), (out / ARCHIVE).stat().st_size,
          "bytes", len(files), "files")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--public", action="store_true", help="Validate privacy and write dist/public assets.")
    build(parser.parse_args().public)
