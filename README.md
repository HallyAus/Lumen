# Lumen for Windows

**Find the right part before you open your slicer.** Lumen is a Windows 11 file manager built in Rust. Select an STL, 3MF or OBJ and drag to rotate the model right in the preview pane. Press **Space** for a closer look, then use the arrow keys to compare the next file.

**[Download Lumen for Windows x64](https://github.com/HallyAus/Lumen/releases/latest/download/Lumen-Windows-x64.zip)** · [Release notes and checksum](https://github.com/HallyAus/Lumen/releases/latest) · [Report a problem](https://github.com/HallyAus/Lumen/issues)

![Three STL models rotating in the Lumen preview pane, followed by a close view of the drive coupling](docs/parts.webp)

[Download the demo video](https://github.com/HallyAus/Lumen/releases/download/v0.2.0/Lumen-demo.mp4) · Recorded with scripted controls and sample geometry.

## Try it in under a minute

1. Extract the ZIP and run `Lumen.exe`. No installer is required.
2. In Lumen, open the included `Parts` folder and select `Axial fan.stl`. Drag to rotate it, scroll to zoom, then double click to fit.
3. Press **Space** and use **←** or **→** to explore the other sample files. **Esc** returns to the list. **Enter** opens a file in its associated app.

For the thumbnail view in the demo, press **Ctrl+2** and enable **Generate thumbnails for visible grid items** in Settings. The six example parts are for exploring the viewer. The `Studio` folder includes a PDF, an SVG and documents you can preview too.

This is a public preview for Windows 11 on x64. The executable is unsigned. Windows File Explorer stays the default and still manages the desktop, taskbar and **Win+E**.

## What else can I preview?

| Files | What you see |
| --- | --- |
| STL, 3MF and OBJ | Interactive geometry, dimensions, triangle count and standard views |
| PDF, SVG and images | Pages or artwork with zoom and pan |
| Word, Excel and PowerPoint | Document text, worksheet values or slide text |
| Text, code and ZIP archives | File contents or an archive listing |

Use tabs and split panes to move between projects. Search subfolders with filters such as `ext:stl size:>1mb`. Previews run locally. Lumen reads the selected file without preloading adjacent files. Choose **Settings → Only load previews when I press Space** for manual previews.

## Optional installation

Close any running copy of Lumen before upgrading. Open PowerShell in the extracted folder and run `.\Setup-Lumen.ps1` to install for your Windows account. From a source checkout, use `.\tools\Setup-Lumen.ps1` after building.

Setup copies the app to `%LOCALAPPDATA%\Programs\Lumen` and adds desktop and Start menu shortcuts. Add `-ContextMenu` to include **Open in Lumen** for folders and drives and **Preview in Lumen** for files. Add `-WhatIf` to inspect the plan first.

For previews inside Explorer, choose **Settings → Start companion** in Lumen. Select one file in Explorer and press **Ctrl+Alt+Space**. To stop it, right click the tray icon and choose **Exit companion**.

To uninstall, close Lumen and its companion, then run the same setup script with `-Uninstall`. It removes the installed app and matching shortcuts and menu entries. Your files and preferences stay in place. For a portable trial, just remove the executable.

## Finding your way around

The top row combines folder tabs with the window controls. Drag the empty area to move the window or double click it to maximise. The row below it holds the path, search box and file commands. **More** reveals commands that do not fit. Expand the arrows in **Quick access** and **This PC** to browse folders. The list and grid buttons are at the bottom right.

The preview pane adapts to the window width. Drag the divider to resize it. **Settings → Reset pane width** restores automatic sizing.

![Lumen displaying a drive coupling with dimensions and view controls beside the file list](docs/lumen.png)

## Everyday controls

| Task | Shortcut |
| --- | --- |
| Enter a path or search subfolders | Ctrl+L or Ctrl+F |
| Back, forward or up | Alt+Left, Alt+Right or Alt+Up |
| New tab, next tab or close tab | Ctrl+T, Ctrl+Tab or Ctrl+W |
| Split view or switch panes | F9 or Tab |
| Details or grid | Ctrl+1 or Ctrl+2 |
| Toggle preview, pin a folder or show hidden items | Alt+P, Ctrl+D or Ctrl+H |
| Copy, cut or paste | Ctrl+C, Ctrl+X or Ctrl+V |
| New folder, rename or request recycling | Ctrl+Shift+N, F2 or Delete |
| Refresh or see more shortcuts | F5 or F1 |

Type in the file list to jump to a name. Search accepts combined filters such as `ext:pdf size:>1mb`, `*.stl` or `kind:image`. Searches stop at 50,000 matches.

## 3D previews

Select an STL, OBJ or 3MF to display its geometry. Drag to orbit, drag with the right mouse button to pan and use the wheel to zoom at the pointer. Double click to fit the model. Press **Space** for more room and the remaining viewing angles.

The graphics card draws the original triangles. The renderer smooths shading across shallow bends and keeps sharp edges distinct. It uses four samples per physical pixel when the viewport and graphics hardware permit. Larger displays can use native resolution with edge filtering. A software preview is available if the hardware rendering path fails. The viewer leaves the model unchanged. Curved silhouettes depend on the triangles present in the source file.

The interactive limit is 128 MiB per file and 1.5 million triangles. Embedded 3MF data has additional size limits. STL assumes millimetres. OBJ dimensions use source units. Materials, external textures and references outside the file are not loaded.

## Preview limits

- Images and PDFs support wheel zoom, drag to pan and double click to fit. Use the arrows below a PDF to change pages. SVG shows vector shapes. Camera formats depend on installed codecs. Audio and video show available covers or thumbnails.
- Text and code show the first 64 KiB. DOCX and PPTX previews show text, with a limit of 12 slides. XLSX shows stored values from the first worksheet. ZIP previews list entries. Large, encrypted or unsupported files may have no preview.

Grid thumbnails use existing previews by default. Turn on **Generate thumbnails for visible grid items** in Settings to decode all visible thumbnails. For the fewest file reads, choose **Only load previews when I press Space**. That also disables automatic grid decoding.

Previews run locally and skip network drives and cloud files available only online. Lumen keeps a temporary memory cache. For up to 15 seconds, each tab can reuse up to four recent directory results and a small search index. Lumen checks Windows change notifications before reusing these results. A new listing is required when monitoring is unavailable, a change is reported or the result exceeds the cache limit. **F5** clears it. Windows may retain its own thumbnails. Pins and preferences live in `%LOCALAPPDATA%\Lumen\preferences.json`.

## Build and launch

Use Rust 1.100.0 with the Windows MSVC toolchain and Windows SDK. The interface uses egui and the 3D view uses OpenGL. Set `RC` to the full path to `rc.exe` if automatic detection fails.

```powershell
cargo test --release --locked
cargo build --release --locked
.\target\release\lumen.exe --grid --dark "$HOME\Pictures"
```

Use `--list` or `--grid` for the layout and `--light` or `--dark` for the theme. With a file path, `--quick` opens the large preview and `--peek` opens a compact window that closes on Esc. Run `.\Lumen.exe --companion` for the Explorer shortcut.

Use `--manual` to limit preview reads to explicit requests for this launch, or `--thumbnails` to generate grid thumbnails.

For visual tests, `--snapshot view.png` captures the Lumen window and exits. Choose a new filename and a sample folder, since the image includes visible names and previews.

## Measuring speed

From the repository root, run the command below with a fresh report name. It selects seven files six times in a real window, checks the preview pixels and reports the time through screenshot readback. No screenshots are stored by the benchmark.

```powershell
.\target\release\lumen.exe --benchmark target\frames.md samples\Studio
```

See [the benchmark guide](https://github.com/HallyAus/Lumen/blob/main/tools/Catalog-benchmark.md) for the separate folder and search measurements.

To package a Windows release after fetching dependencies, run `.\tools\Build-Public.ps1` with PowerShell 7 and Python 3.10 or later. It runs the tests, checks the distributable for local paths and writes the ZIP and checksum to `dist\public`.
