# Lumen for Windows

Lumen 0.2 is a Rust file manager for Windows 11. It uses egui for the interface and OpenGL for the display. Select a file to see its preview, press **Space** to enlarge it and use the **arrow keys** to browse neighbouring files. **Esc** closes the preview. **Enter** opens the file in its associated app.

This is a trial build for everyday file browsing. Windows Explorer still manages the desktop, taskbar and **Win+E**. Lumen leaves file associations, startup settings and AVG protection unchanged.

## Try or install

Run `Lumen.exe` directly for a portable trial. To install for your Windows account, open PowerShell in the extracted folder and run `.\Setup-Lumen.ps1`. From a source checkout, use `.\tools\Setup-Lumen.ps1` after building.

Setup copies the app to `%LOCALAPPDATA%\Programs\Lumen` and adds desktop and Start menu shortcuts. Add `-ContextMenu` to include **Open in Lumen** for folders and drives and **Preview in Lumen** for files. Add `-WhatIf` to inspect the plan first.

For previews inside Explorer, choose **Settings → Start companion** in Lumen. Select one file in Explorer and press **Ctrl+Alt+Space**. To stop it, right click the tray icon and choose **Exit companion**.

To uninstall, close Lumen and its companion, then run the same setup script with `-Uninstall`. It removes the installed app and matching shortcuts and menu entries. Your files and preferences stay in place. For a portable trial, just remove the executable.

## Finding your way around

The top row combines folder tabs with the window controls. Drag the empty area to move the window or double click it to maximise. The row below it holds the path, search box and file commands. **More** reveals commands that do not fit. Expand the arrows in **Quick access** and **This PC** to browse folders. The list and grid buttons are at the bottom right.

The preview pane adapts to the window width. Drag the divider to resize it. **Settings → Reset pane width** restores automatic sizing.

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

Lumen reads the selected file for its preview. It does not preload neighbouring files. Grid thumbnails use existing previews by default. Turn on **Generate thumbnails for visible grid items** in Settings to decode all visible thumbnails. For the fewest file reads, choose **Only load previews when I press Space**. That also disables automatic grid decoding.

Previews run locally and skip network drives and cloud files available only online. Lumen keeps a temporary memory cache. For up to 15 seconds, each tab can reuse up to four recent directory results and a small search index. Lumen checks Windows change notifications before reusing these results. A new listing is required when monitoring is unavailable, a change is reported or the result exceeds the cache limit. **F5** clears it. Windows may retain its own thumbnails. Pins and preferences live in `%LOCALAPPDATA%\Lumen\preferences.json`.

## Build and launch

Use Rust 1.100.0 with the Windows MSVC toolchain and Windows SDK. Set `RC` to the full path to `rc.exe` if automatic detection fails.

```powershell
cargo test --release --locked
cargo build --release --locked
.\target\release\lumen.exe --grid --dark "$HOME\Pictures"
```

Use `--list` or `--grid` for the layout and `--light` or `--dark` for the theme. With a file path, `--quick` opens the large preview and `--peek` opens a compact window that closes on Esc. Run `.\Lumen.exe --companion` for the Explorer shortcut.

Use `--manual` to limit preview reads to explicit requests for this launch, or `--thumbnails` to generate grid thumbnails.

For visual tests, `--snapshot view.png` captures the Lumen window and exits. Choose a new filename and a sample folder, since the image includes visible names and previews.

## Measuring speed

From a source checkout with the Studio samples, run the command below with a fresh report name. It selects seven files six times in a real window, checks the preview pixels and reports the time through screenshot readback. No screenshots are stored by the benchmark.

```powershell
.\target\release\lumen.exe --benchmark evidence\frames.md evidence\Studio
```

See **tools/Catalog-benchmark.md** in the Git checkout for the separate folder and search measurements.
