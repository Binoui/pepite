# Arch source releases and license review

Pépite's own source stays [MIT](../../../LICENSE). Publish only the source
bundle. The Arch recipe lets users build locally. Keep binary distribution
on hold under [#11](https://github.com/Binoui/pepite/issues/11) until the
terms for the combined desktop and its linked libraries are settled.
The recipe's license list describes the components used in the build.

## Reviewing the source release

1. Download `pepite-arch-source` from the successful **tagged** workflow.
   Check the ZIP against GitHub's artifact digest and extract it in a new
   directory. Run `sha256sum --strict -c SHA256SUMS`. Match `COMMIT` and
   `gzip -dc pepite-*.tar.gz | git get-tar-commit-id` against the tag commit.
2. In a checkout of that tag run `python packaging/arch/audit.py --source /path/to/bundle`.
   It checks the archive and the eight accompanying files, including the
   [reviewed notice digests](SHA256SUMS) and the crate inventory. The current
   repository contains only text, including the SVG icon. Review any new
   binary assets before changing this restriction.
3. Attach only that verified source ZIP to the release. Link the
   [local build instructions](../INSTALL.md) and list the known limitations.
   Record the tag, commit and ZIP digest. Keep the runner's locally built
   package, executables and build directories out of all uploads.

## What we found in the earlier binary candidate

We checked the package from [Arch run 42](https://github.com/Binoui/pepite/actions/runs/51840466018)
at [6ce0a57](https://github.com/Binoui/pepite/commit/6ce0a570982bfac73e6be9b19d449448cad8162e).
This was an **untagged build before the notice corrections**. Do not release it.

| File | SHA-256 |
| --- | --- |
| Downloaded ZIP | `cec0af5e5edd7ab40a189c1b375841366cacb694cf1c36e5c63213d703ffa58b` |
| `pepite-0.2.0-2-x86_64.pkg.tar.zst` | `07fabc5bcfe37339a4f7a57e5c69e65e6e6e442940fbdd71d7f51fbf5806086a` |
| Original `THIRD_PARTY.txt` | `fb3b0beb0b7e0ea0447a5f5acdf728276d1ced1a8096581f526bfa137dfb0b07` |
| Arch `libmpv.so.2` | `6ad8ef94dd6e09622a4e9bfba1f37553fc298a7157e8eca09d6a945b2971c647` |

All seven bundle checksums passed. The source archive commit matched
`COMMIT`. The two installed executables' ELF dependencies agreed with the
report. The package, crate and repository MIT texts matched. We reproduced
the 867,067-byte notice file from that source. All 429 normal dependencies
were present, but crate headings missed terms inside files and the Rust
standard library. The source bundle and local recipe now include those credits.

### Media libraries

We verified both Arch package signatures against the Arch keyring and
compared the exact versions with the package's `.BUILDINFO`.

- [mpv 1:0.42.0-4](https://gitlab.archlinux.org/archlinux/packaging/packages/mpv/-/tree/776d87182e44ea24be0759528fd8b021ba2f7752)
  builds libmpv with GPL features. The signed library's enabled features
  and dynamic section agreed with CI. The desktop needs `libmpv.so.2`.
  [mpv's copyright file](https://github.com/mpv-player/mpv/blob/v0.42.0/Copyright)
  explains the GPLv2-or-later default and the separate LGPL configuration.
  The ISC terms for rsmpv-sys concern the bindings.
- [FFmpeg 2:9.1-4](https://gitlab.archlinux.org/archlinux/packaging/packages/ffmpeg/-/tree/3e54f8055bd27eb1d4b025c715f26588307c25f2)
  declares GPL-3.0-only. It enables GPL, version 3 and libx264. Both Arch
  patches matched their BLAKE2 checksums and applied to n9.1. Pépite invokes
  ffmpeg and ffprobe as commands. The separate libmpv link also brings in
  libavcodec, libavformat, libavfilter and other [FFmpeg libraries](https://ffmpeg.org/legal.html).

### Before considering a binary release

The [local package audit](../audit.py) writes its report to the build log.
It checks the payload and package metadata and records the actual mpv and
FFmpeg versions, compiler options, library features and ELF dependencies.
Check these again for the exact proposed binary. Resolve any **Review required**
entries for new versions. Recheck the recipes, source downloads, patches,
notices and required source access. Record the distribution decision and
reviewed artifact digests in [#11](https://github.com/Binoui/pepite/issues/11)
before enabling any binary uploads. Passing these checks alone does not
resolve the terms for distributing the combined desktop.

## What the notices cover

[The audit](../audit.py) compares source and local package notices with
Cargo's locked `x86_64-unknown-linux-gnu` normal tree by exact name, version
and license expression. It prints the declarations and selections in CI.
For alternatives we use Apache-2.0 where offered, otherwise MIT. Cargo's
legacy slash means OR. We retain both parts of the AND expressions for
encoding_rs (BSD-3-Clause) and unicode-ident (Unicode-3.0). The choice for
self_cell is Apache-2.0. Other texts may be included for attribution.

- **Source files.** [The generator](../notices.py) includes top-level
  licenses, AUTHORS, COPYRIGHT and NOTICE files, and preserves copyright
  and permission blocks in Rust and WGSL sources. These include the Rustdoc
  credits for the vendored cfg_if macro in cpubits and the standard library
  barrier adapted in spin. Other examples include the BSD
  queue in futures-channel, libm's FreeBSD code, the original NeuQuant
  permission in color_quant, the IJG terms in image and the X11 keysym
  notices. GPUI credits [Windows Terminal](terminal.txt) and
  [Slug](slug.txt) in its text renderer. These MIT texts match the revisions
  cited in the source. A comment scan cannot identify every embedded work.
- **Protocols and tables.** Keep the spin and Unicode texts in tracing-core
  and regex-syntax. The Wayland XML credits and license files include MIT-CMU
  and LGPL-2.1-or-later terms. GPUI uses the Plasma blur protocol. Its XML
  and the scanner are available in the linked crate sources. Review the
  [LGPL terms](https://spdx.org/licenses/LGPL-2.1-or-later.html) for the
  generated bindings when changing this build.
- **Standard library.** The pinned compiler supplies `COPYRIGHT-library.html`
  and the in-tree license texts, including the LLVM exception. Its inventory
  may also mention components unused on Linux. It is separate from the
  429 Cargo dependencies.
- **Source downloads.** We retrieved all 443 normal and build dependency
  archives in the report and matched their SHA-256 values to the lockfile.
  These include the [unmodified MPL 2.0 option-ext source](https://static.crates.io/crates/option-ext/option-ext-0.2.0.crate),
  also linked in the installed notices. See [Mozilla's FAQ, Q8](https://www.mozilla.org/en-US/MPL/2.0/FAQ/).
  The 14 build-only crates are listed for rebuilding. The Rust 1.100.1
  [standard library source](https://static.rust-lang.org/dist/2026-11-27/rust-src-1.100.1.tar.xz)
  matched the rustup manifest.

## Missing top-level license files

411 normal crate archives have a top-level license. The other 18 use
version-specific supplements. [Cargo.lock](../../../native/Cargo.lock)
identifies the exact archives.

| Crates | Provenance |
| --- | --- |
| harfrust 0.5.2, taffy 0.16.1 | [Harfrust](harfrust.txt) and [Taffy](taffy.txt) match the upstream MIT texts at each archive's `.cargo_vcs_info.json` revision. |
| zed-xim-ctext and zed-xim-parser 0.3.0 | Both point to the same [xim-rs MIT text](xim.txt) and source revision. |
| seahash 4.1.0 | The [published crate](https://static.crates.io/crates/seahash/seahash-4.1.0.crate) and [upstream revision](https://gitlab.redox-os.org/redox-os/seahash/-/tree/94b632aeac099031c373599313d5b5f0acbbaec0) have identical Rust sources and original manifest. Both declare MIT and contain no separate license or copyright statement. The [supplement](seahash.txt) explicitly credits [Debian's attribution](https://sources.debian.org/data/main/r/rust-seahash/4.1.0-1/debian/copyright) and the [SPDX MIT terms](https://spdx.org/licenses/MIT.txt). |
| Four AccessKit crates, lyon_geom, lyon_path, pathfinder_geometry, pathfinder_simd, profiling, profiling-procmacros, spirv, svg_fmt, zune-inflate | Each offers Apache-2.0. [The local text](Apache-2.0.txt) matches the [ASF text](https://www.apache.org/licenses/LICENSE-2.0.txt) byte for byte. It also supplements etagere's short Apache pointer. |

AccessKit credits [Chromium](accesskit-chromium.txt) and [zbus](accesskit-mit.txt).
The texts agree across [a55d3e1](https://github.com/AccessKit/accesskit/tree/a55d3e1a18bb9ef0e4bccc9083fb13c3e0ad8969)
and [c88605b](https://github.com/AccessKit/accesskit/tree/c88605b96d04431f9c3c792464a0f2f253480e94).
The [Paper.js text](paperjs.txt) comes from the revision cited in lyon_geom.

## Updating notices

Run from the repository root with the pinned Rust toolchain on Arch.

```sh
work=$(mktemp -d)
python packaging/arch/notices.py > "$work/THIRD_PARTY.txt"
cp "$(cd native && rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$work/"
(cd "$work" && sha256sum THIRD_PARTY.txt COPYRIGHT-library.html)
python -m unittest discover -s packaging/arch
```

Compare the texts with the previous package. Check new archives, embedded
materials and source revisions. After review, update [SHA256SUMS](SHA256SUMS)
and [build the committed revision](../../../CONTRIBUTING.md#build-the-arch-package).
