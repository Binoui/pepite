# Reviewing the Arch binary

Pépite's own source is [MIT](../../../LICENSE). Keep
[the distribution review](https://github.com/Binoui/pepite/issues/11) open
until the release owner has reviewed the exact tagged bundle. A passing build
establishes which files and declarations shipped. Legal clearance is a separate decision.

## What the build checks

[The audit](../audit.py) reads the files extracted from the finished package.
It compares the installed notices by name, version and license expression with
`cargo tree --locked --target x86_64-unknown-linux-gnu --edges normal` in
the archived source. This excludes build-only, development and other-target
dependencies. A shared text can apply to several crates and a crate can have
several texts. [The digest](THIRD_PARTY.sha256) covers the whole notice file,
including the text under each heading. CI also compares both installed license
files with the archive after `pacman -U`.

The current lockfile yields 429 distinct dependencies. The nine identifiers
in [PKGBUILD](../PKGBUILD.in) cover the standalone Cargo license declarations.
The full expressions, including alternatives and additional terms, are in
`DISTRIBUTION.txt` and `THIRD_PARTY.txt`. Review compound expressions and
embedded material separately. The generator includes the Unicode tables in
regex-syntax, the spin code in tracing-core, and Wayland protocol notices and
XML credits. Some Plasma protocols carry LGPL-2.1-or-later or MIT-CMU labels.

## Sources for missing files

411 crate archives contain a top-level license. [The generator](../notices.py)
lists the 18 exceptions by exact name and version. The version and checksum in
[Cargo.lock](../../../native/Cargo.lock) identify each published archive.

| Crates | Source and scope |
| --- | --- |
| harfrust 0.5.2, taffy 0.16.1 | [Harfrust](harfrust.txt) and [Taffy](taffy.txt) MIT texts match the upstream LICENSE at each archive's `.cargo_vcs_info.json` revision. |
| zed-xim-ctext and zed-xim-parser 0.3.0 | Both point to the same [xim-rs MIT text](xim.txt) and source revision. |
| seahash 4.1.0 | [SeaHash attribution](seahash.txt) uses the authors and MIT declaration from the [published manifest](https://static.crates.io/crates/seahash/seahash-4.1.0.crate) and the grant and disclaimer from [SPDX](https://spdx.org/licenses/MIT.txt). The archive has no separate copyright notice. The [upstream revision](https://gitlab.redox-os.org/redox-os/seahash/-/tree/94b632aeac099031c373599313d5b5f0acbbaec0) could not be verified. Confirm the attribution before release. |
| Four AccessKit crates, lyon_geom, lyon_path, pathfinder_geometry, pathfinder_simd, profiling, profiling-procmacros, spirv, svg_fmt, zune-inflate | Each declares Apache-2.0 alone or as an option. [The local text](Apache-2.0.txt) matches the [Apache Software Foundation text](https://www.apache.org/licenses/LICENSE-2.0.txt) byte for byte. The generator retains copyright lines from the Rust headers. |

AccessKit source headers refer to [Chromium](accesskit-chromium.txt) and
[zbus MIT](accesskit-mit.txt) terms. The files are identical across upstream
revisions [a55d3e1](https://github.com/AccessKit/accesskit/tree/a55d3e1a18bb9ef0e4bccc9083fb13c3e0ad8969)
and [c88605b](https://github.com/AccessKit/accesskit/tree/c88605b96d04431f9c3c792464a0f2f253480e94).
The [Paper.js license](paperjs.txt) comes from the revision cited in
lyon_geom's `cubic_bezier_intersections.rs`. Each copied upstream file starts
with its pinned source URL.

## Before publishing

1. Verify `SHA256SUMS`, `COMMIT` and the matching version tag. Keep the report
   and source with that exact package. Compare the package licenses and notice
   digest with the reviewed versions. Record the decision and bundle checksum
   in [#11](https://github.com/Binoui/pepite/issues/11).
2. Review SeaHash, upstream NOTICE requirements, protocol terms and license
   choices against the [Arch package metadata](https://man.archlinux.org/man/PKGBUILD.5.en).
   For [option-ext 0.2.0](https://static.crates.io/crates/option-ext/option-ext-0.2.0.crate),
   verify the unmodified source link in the notices and the archive checksum
   against Cargo.lock. See [Mozilla's MPL 2.0 FAQ, Q8](https://www.mozilla.org/en-US/MPL/2.0/FAQ/).
3. Inspect the report's package owners, `pacman -Qi`, mpv features, FFmpeg
   configuration and `readelf -d` output. The desktop links to libmpv.so.2.
   The ISC license of rsmpv-sys covers the bindings. Check the actual library
   build for GPL features and review [mpv's terms](https://github.com/mpv-player/mpv/blob/v0.42.0/Copyright)
   and [FFmpeg's configuration guidance](https://ffmpeg.org/legal.html).
   Pépite invokes system ffmpeg and ffprobe. The library used by mpv can
   have its own dependencies. Confirm the applicable binary terms, notices
   and source availability with the release owner before publishing.

## When dependencies change

Run these commands from the repository root with the pinned Rust toolchain.
Compare the result with the previous package's `THIRD_PARTY.txt`. Check the
new archives, headers and upstream revisions before updating exceptions,
package metadata or the digest.

```sh
work=$(mktemp -d)
python packaging/arch/notices.py > "$work/THIRD_PARTY.txt"
(cd "$work" && sha256sum THIRD_PARTY.txt)
python -m unittest discover -s packaging/arch
```

After review, copy the checksum line into `packaging/arch/licenses/THIRD_PARTY.sha256`
and [build the committed revision](../../../CONTRIBUTING.md#build-the-arch-package).
