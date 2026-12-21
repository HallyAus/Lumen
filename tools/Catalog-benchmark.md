# Directory benchmark

Run from the repository root in PowerShell 7 on Windows. Use a local drive, a checkout containing commit `8da9805` and the dependencies already cached by a normal release build.

```powershell
.\tools\Measure-Catalog.ps1 -CheckOnly
.\tools\Measure-Catalog.ps1
```

The first command checks compilation without launching the benchmark. The second prints a Markdown table. Both use Cargo in offline mode with the repository lockfile. The script checks the baseline source against its Git blob, stages a separate manifest under `target` and removes those temporary sources afterwards.

## Reading the results

The benchmark compiles the old and current directory code together with the same release settings and dependencies. It creates 8,193 synthetic files across a parent directory and eight subfolders under `evidence`. The top level has 4,105 entries. It removes its own fixtures after the test.

Each row reports 20 measurements per version. The median averages the two middle values. The 95th percentile is the nineteenth sorted result. The ratio divides the old median by the new median. The prefix test averages 64 lookups per measurement and deliberately targets a name near the end of an ascending list.

The timer includes the directory worker and sorting where applicable. Both versions bypass the typing delay. The Windows filesystem cache stays enabled. The test compares file paths, metadata, ordering and selection outside the timed portions. It also checks that adding and removing a synthetic file invalidates old results.

Fast repeat results apply to recent, unchanged listings and searches that fit in memory. A first search can take longer because it builds a metadata index. UI painting, preview decoding and screen refresh are outside the measurement. These figures compare two Lumen implementations and say nothing about the speed of Windows Explorer.
