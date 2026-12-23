# Contributing to Pépite

## Try a sample recording

Install `uv`, Rust via `rustup`, `ffmpeg` with the `libx264` encoder, and `ffprobe` (see the
[build dependencies](README.md#build-from-source)). Build `pepite-desktop`, then run:

```sh
(cd native && cargo build --release --locked)
PATH="$PWD/native/target/release:$PATH" uv run --locked pepite desktop --sample
```

The sample uses temporary folders and a separate port so you can leave your usual recorder running.

1. Press **Ctrl+2** to open the synthetic WoW recording in **Clip**.
2. Click **Clip** beside the double kill. Press **P** to preview it.
3. Press **Ctrl+Enter** to export. Check the MP4 and matching JSON files in
   `~/Videos/pepite/sample` (or `$PEPITE_INBOX/sample`).

Closing the window removes the temporary recording and log.

## Report a bug

[Open a bug report](https://github.com/Binoui/pepite/issues/new?template=bug_report.md).
Include the steps, the expected result, and what you saw. For timing problems,
include the part number, event time, and cut boundaries.

Use the sample when possible. Before posting, remove player names, local paths,
and private chat from any excerpts or screenshots. Keep raw combat logs,
recordings, and authentication tokens out of public issues.

## Test a change

Run `uv run --locked pytest -q -rs` from the repository root. Check the skip
reasons. The recorder tests use a stand-in. For desktop changes, follow the
[native build and window test instructions](README.md#working-on-it).

For a bug fix, add a test that fails on the original behavior. In your pull
request, link the issue, describe what changes for players, and list the
checks you ran. Mention anything you could not test.

## Build the Arch package

On a current Arch Linux x86_64 system, install the build tools and libraries.

```sh
sudo pacman -Syu --needed base-devel git python uv rustup clang pkgconf mpv \
  libxcb libxkbcommon libxkbcommon-x11 wayland vulkan-icd-loader fontconfig glib2 \
  ffmpeg xdg-utils
```

As a regular user, run these commands from the repository root.
Rustup reads the pinned toolchain from `native/rust-toolchain.toml`.
The build needs network access to fetch the locked dependencies.

```sh
(cd native && rustup toolchain install --no-self-update)
bash packaging/arch/build dist/arch
(cd dist/arch && sha256sum --strict --check SHA256SUMS)
```

Use a new or empty output directory for each build. The builder packages
the committed files at HEAD. To check a release, append its existing tag
to the build command, for example `bash packaging/arch/build dist/tag v0.2.0`.
The tag must point to HEAD and match the version in pyproject.toml.

To rebuild from a bundle, extract it into a fresh directory, verify the checksums,
and run `makepkg` beside the supplied PKGBUILD and source archive. See the
[installation guide](packaging/arch/INSTALL.md) for a sample export, rollback
and removal. Keep the whole bundle so the source and build recipe stay together.

## Verify the installed package

The [Arch workflow](.github/workflows/arch.yml) tests pull requests, main
and version tags. It runs the Rust and Python suites against the release build.
A second job installs the package in a fresh Arch environment. It uploads
the `pepite-arch-x86_64` bundle only after the installed commands pass.
Publishing a GitHub Release is a separate step.

To repeat the installation check, copy just `packaging/arch/smoke.py` and
the bundle to a clean Arch environment. Install the package as described
in INSTALL.md. Install `xorg-server-xvfb`, `xdotool`, `imagemagick`,
`ttf-dejavu` and `vulkan-swrast`. Run `/usr/bin/python -I smoke.py` as a
regular user. The test creates a temporary home, previews a sample under
Xvfb and decodes three exports, including an import before and after log sync.
