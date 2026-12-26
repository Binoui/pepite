# Contributing to Pépite

## Try a sample recording

Install Rust via `rustup`, `ffmpeg` with the `libx264` encoder, `ffprobe`, and `libmpv` (see the
[build dependencies](README.md#build-from-source)). Build `pepite` and `pepite-desktop`, then run:

```sh
(cd native && cargo build --release --locked)
./native/target/release/pepite desktop --sample
```

The sample uses temporary folders so you can leave your usual recorder running.

1. Press **Ctrl+2** to open the synthetic WoW recording in **Clip**.
2. Click **Clip** beside the double kill. Press **P** to preview it.
3. Press **Ctrl+Enter** to export. Check the MP4 and matching JSON files in
   `~/Videos/pepite/sample` (or `$PEPITE_INBOX/sample`).

Closing the window removes the temporary recording and log.

## Reuse compiled dependencies across worktrees

On Linux, a new worktree can start with the dependencies from an idle, trusted
build on the same machine. Run this from the new worktree before its first build.
Use the same pinned toolchain and system libraries in both checkouts.

```sh
native/seed-target /path/to/other/pepite/native/target release
(cd native && cargo build --release --locked)
```

Choose `debug` for a dev build. The helper uses GNU `cp --reflink=always` and
`flock`, so both checkouts must be on the same filesystem with copy-on-write
support. Each worktree keeps its own writable target directory and builds
Pépite from its own sources. Use the default Cargo directories. If the source
is busy, the destination already exists or reflinks are unavailable, skip
the helper and build normally. Use a clean build for release verification.

## Report a bug

[Open a bug report](https://github.com/Binoui/pepite/issues/new?template=bug_report.md).
Include the steps, the expected result, and what you saw. For timing problems,
include the part number, event time, and cut boundaries.

Use the sample when possible. Before posting, remove player names, local paths,
and private chat from any excerpts or screenshots. Keep raw combat logs,
recordings, and authentication tokens out of public issues.

## Test a change

For quick checks of the core library, CLI and Rust integration tests, skip
the desktop binary and its graphics dependencies. For example, from the
repository root, run either the full core suite or one test target.

```sh
(cd native && cargo test --locked --no-default-features)
(cd native && cargo test --locked --no-default-features --test export_timing)
```

These checks still need the media tools above. They omit the desktop unit
tests and window suite. The default build includes both executables.

Run the Rust test suite (including Lua 5.1 addon round-trip if `lua5.1` is installed) and the
Xvfb GPUI window suite from the repository root:

```sh
(cd native && cargo fmt --check && cargo test --release --locked && cargo build --release --locked)
PEPITE_DESKTOP="$PWD/native/target/release/pepite-desktop" python3 tests/test_native.py
```

For a faster local window run on a machine with CPU and memory to spare,
use four isolated pytest workers. This optional command uses `uv` to get
`pytest-xdist`. Each worker starts its own Xvfb display and editor.

```sh
PEPITE_DESKTOP="$PWD/native/target/release/pepite-desktop" \
  uv run --no-project --with pytest-xdist pytest -n 4 --dist worksteal -q -rs tests/test_native.py
```

On a busy machine the file picker can time out. Use the serial command above
to investigate a failure. For a single case, append a filter such as
`-k test_native_montage` to that command. Keep the installed package checks
on the serial runner with `--installed` so skipped tests still fail the job.

The native file picker tests use a private display and session bus. They open MP4
and MKV files, relink a moved copy, and [match a WoW log](docs/wow-sync.md) before
restarting the editor and checking the exported frames. Both tests report a skip
if `dbus-run-session` or `xdg-desktop-portal-gtk` is unavailable.

For a bug fix, add a test that fails on the original behavior. In your pull
request, link the issue, describe what changes for players, and list the
checks you ran. Mention anything you could not test.

## Build the Arch package

On a current Arch Linux x86_64 system, install the build tools and libraries.

```sh
sudo pacman -Syu --needed base-devel git python rustup clang pkgconf mpv \
  libxcb libxkbcommon libxkbcommon-x11 wayland vulkan-icd-loader fontconfig glib2 ffmpeg
```

As a regular user, run these commands from the repository root.
Rustup reads the pinned toolchain from `native/rust-toolchain.toml`.
The build needs network access to fetch the locked dependencies.

```sh
(cd native && rustup toolchain install --no-self-update)
bash packaging/arch/build dist/arch
(cd dist/arch && sha256sum --strict --check SHA256SUMS)
```

Use a new or empty output directory for each build. This creates a **source-only**
bundle from the committed files at HEAD. To check a release, append its existing tag
to the build command, for example `bash packaging/arch/build dist/tag v0.2.0`.
The tag must point to HEAD and match the version in `native/Cargo.toml`.

The builder checks the archive contents, the notice digests and the locked
Linux dependency tree. Follow the [notice review](packaging/arch/licenses/README.md)
when changing dependencies or preparing a release. Run the regression tests
with `python -m unittest discover -s packaging/arch`.

Build the package in a separate directory to keep the original bundle clean.
CI uses an absolute Cargo target directory. This check uses a relative path
to verify that both recipe phases find the executables under `native/target`.

```sh
local_build=$(mktemp -d)
cp dist/arch/PKGBUILD dist/arch/pepite-*.tar.gz "$local_build/"
(cd "$local_build" && CARGO_TARGET_DIR=target PKGDEST="$PWD" makepkg --nosign)
mkdir "$local_build/unpacked"
bsdtar -xf "$local_build"/pepite-*.pkg.tar.zst -C "$local_build/unpacked"
python packaging/arch/audit.py "$local_build/unpacked"
```

The audit prints the package contents, license metadata, source references,
linked libraries and media build settings. Keep the compiled files local.
See the [installation guide](packaging/arch/INSTALL.md) for installation,
a sample export, rollback and removal.

## Verify the installed package

The [Arch workflow](.github/workflows/arch.yml) tests pull requests, main,
and version tags. The first job prepares the source bundle. The second job
verifies that download and builds the recipe without a checkout. It runs
`cargo fmt --check`, `cargo test --release --locked`, `tests/test_native.py`
and the package audit in Arch. A clean Arch container on the same runner
installs the temporary package and checks all three license files. It previews
and exports the sample, then runs the picker, combat log, split recording
and Studio tests against `/usr/bin/pepite-desktop`. A skipped installed test
fails the job. Both uploads contain only source and documentation. Use only
the final `pepite-arch-source` artifact from a successful tag run for a public
release. Publication is a separate step.

To repeat the checks, use a disposable Arch environment with `python`,
`xorg-server-xvfb`, `xdotool`, `imagemagick`, `ttf-dejavu`, `vulkan-swrast`,
`dbus` and `xdg-desktop-portal-gtk`. Verify and install the bundle as described
in its INSTALL.md. As a regular user in the bundle directory, run the tests
from the included source archive. They use temporary homes and private displays.

```sh
checks=$(mktemp -d)
bsdtar -xf ./pepite-*.tar.gz -C "$checks" --strip-components 1 \
  'pepite-*/packaging/arch/smoke.py' 'pepite-*/tests/test_native.py' \
  'pepite-*/tests/fixtures/wow-v22-midnight.txt'
export LIBGL_ALWAYS_SOFTWARE=1
/usr/bin/python -I "$checks/packaging/arch/smoke.py"
/usr/bin/python -I "$checks/tests/test_native.py" --installed
```

The last command runs the complete native suite. The [install job](.github/workflows/arch.yml)
selects four cases. The tests drive the file chooser with generated MP4 and MKV
files, decode exports before and after WoW pairing, and restart the editor
before reopening imports and rendering a saved montage.

### Check the upgrade from Python

Run this release check in a disposable Arch environment with the test tools
above. Keep the candidate and a trusted Python-backed bundle in separate
folders. Verify both with `sha256sum --strict --check SHA256SUMS`. In the
candidate source bundle run `PKGDEST="$PWD" makepkg --nosign` as a regular
user. The bundle checksums cover the inputs to this local build. The
reference package is `0.2.0-1` from [df7c8a8](https://github.com/Binoui/pepite/commit/df7c8a89b86d1643526e95ea324d2ad5672eeb99).
It needs its matching system Python version. The Rust revision is `0.2.0-2`.

Set `previous` and `candidate` to the absolute bundle directories and run these
commands from the candidate's extracted source. Run
[the helper](packaging/arch/upgrade.py) as a regular user. It creates a new
directory, uses the installed Python package to write the test data and saves
checksums for the recording, import, metadata, sync, clip, companion and project.
The editor tests work on a copy. Keep capture and any old editor service off.

```sh
set -eu
data=$(mktemp -d)/library
sudo pacman -U "$previous"/pepite-*.pkg.tar.zst
/usr/bin/python -I packaging/arch/upgrade.py seed "$data"

sudo pacman -U "$candidate"/pepite-*.pkg.tar.zst
/usr/bin/python -I packaging/arch/upgrade.py reopen "$data"

sudo pacman -U "$previous"/pepite-*.pkg.tar.zst
/usr/bin/python -I packaging/arch/upgrade.py rollback "$data"

sudo pacman -R pepite
(cd "$data" && sha256sum --strict --check SHA256SUMS)
```

Expect an upgrade and a downgrade in pacman's output.
All eight checksums must match after each operation. The Rust editor must
export both synchronized kills and render the seven-second project. The
older package must list both recordings, the paired log, clip and project
again after rollback.
