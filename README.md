# ben

A portable CPU benchmark for Linux, macOS, and Windows on x86-64 and ARM64.

ben runs eight fixed tests on one thread and then across all available logical
CPUs. The total is the sum of the single-thread and multi-thread scores. Scores
are displayed like byte sizes (MB, GB); higher is faster. The work is fixed so
scores can be compared across chips. As a reference, a single-thread score of
about 1.00 GB matches the Dart AOT baseline on an Intel Core i7-13650HX.

## Install

Linux or macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/insign/ben/main/install.sh | sh
```

Windows PowerShell 5.1 or PowerShell 7:

```powershell
irm https://raw.githubusercontent.com/insign/ben/main/install.ps1 | iex
```

- `BEN_VERSION`: install `latest` (default) or a specific release such as `v1.0.0`.
- `BEN_INSTALL_DIR`: override `~/.local/bin` on Unix or `%LOCALAPPDATA%\Programs\ben` on Windows.

To pin a release, set `BEN_VERSION` when running the installer:

```sh
curl -fsSL https://raw.githubusercontent.com/insign/ben/main/install.sh | BEN_VERSION=v1.0.0 sh
```

```powershell
$env:BEN_VERSION='v1.0.0'; irm https://raw.githubusercontent.com/insign/ben/main/install.ps1 | iex
```

The installers verify SHA-256 checksums for download integrity. The checksums
are unsigned. Run `ben` after installation. On Unix, add the install directory
to your `PATH` if needed; on Windows the installer updates your user and current
PowerShell `PATH`.

For manual installation, [download the release binary](https://github.com/insign/ben/releases/latest)
for your OS and CPU. On Linux or macOS, make the file executable (`chmod +x <file>`).
For manual macOS downloads, you may also need `xattr -d com.apple.quarantine <file>`.
For manual Windows downloads, if SmartScreen appears, choose **More info** → **Run anyway**.

## Build from source

```sh
cargo build --release --locked
```

Use Rust 1.88 or later. Run `./target/release/ben` on Unix or `.\target\release\ben.exe` on Windows.

Compare chips only with the portable release binaries, on an idle machine.
Builds made with `-C target-cpu=native` print `build=native` and are not comparable.

Exit codes: `0` valid, `1` invalid, `2` error.

## Example scores

Example from a portable build on an Intel Core i7-13650HX (20 threads):

```text
Single-thread score : 1.56 GB (1,560,980,794)
Multi-thread score  : 12.84 GB (12,843,285,923)
Total score         : 14.40 GB (14,404,266,717)
```

The old shell/Dart toolkit is on the [`arquivo` branch](https://github.com/insign/ben/tree/arquivo).
