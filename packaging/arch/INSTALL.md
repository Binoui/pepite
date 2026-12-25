# Pépite on Arch Linux x86_64

One package installs the native Rust CLI (`pepite`) and GPUI desktop app (`pepite-desktop`).
Use an up-to-date Arch system. The desktop editor needs X11 or Wayland and
a working Vulkan driver for your GPU. Background recording is optional and requires separate setup.

## Install

Use a bundle from a trusted build. These local packages are unsigned.
The checksums detect damaged files. They cannot verify who built the package.
Extract the bundle into its own folder and run these commands inside it.

```sh
sha256sum --strict --check SHA256SUMS
cat COMMIT DEPENDENCIES.txt
```

Continue only if every file passes and the commit matches the build you chose.
Keep the bundle for rollback. Update Arch and install the single package in this folder.

```sh
sudo pacman -Syu
sudo pacman -U ./pepite-*.pkg.tar.zst
type -a pepite pepite-desktop
```

Both commands should resolve to `/usr/bin` first. If you previously
installed with uv or Cargo, check for older commands in `~/.local/bin`
or `~/.cargo/bin`. For this shell, run `export PATH="/usr/bin:$PATH"`
and check again. Close any running older version before launching Pépite.

## Export a first clip

1. Run `pepite desktop --sample`. In Library, press **Ctrl+2** to open the
   temporary recording with two WoW kills in Clip. Background recording stays off.
2. Press Right twice, then **I**, **L**, **O**. Press **P** to preview
   seconds 2 through 12. Press **Ctrl+Enter** to export.
3. Look in `~/Videos/pepite/sample` for the MP4 and JSON files.
   If you set `PEPITE_INBOX`, look in its `sample` subfolder instead.

Run `pepite open` (or `pepite-desktop` directly). Choose **Import** in
Library or drop an H.264 MP4 or MKV with one AAC track or no audio into
the window. You can trim immediately or match a WoW log first.
Pépite stores a copy in the inbox. Allow twice the file size for an MKV.
Press **Ctrl+1** to review saved clips, then **A** to add each one to a
project. Choose **Open in Studio** to arrange, brief, send to T3, or export it.
No background server or systemd session is needed for editing.

## Known limitations

- Imported WoW recordings use one time offset. Check a second event near
  the end of long recordings. A pause or clock drift can move later events
  out of sync.
- Fast copy can include footage from the previous keyframe. Use Exact for
  a frame-accurate start.
- The package uses the system mpv and FFmpeg builds. The automated window
  checks use X11 and software rendering. Test playback and capture on your
  own GPU before relying on background recording.

## Upgrade, roll back or remove

Finish any recording and save your project. Close all Pépite windows.
If you use background recording, stop the active recorder unit with
`systemctl --user stop pepite-recorder.service`. (If upgrading from an older
Python-backed release, also stop any leftover `pepite.service`.)

The Rust package uses Arch revision `0.2.0-2` so pacman can upgrade from
the Python-backed `0.2.0-1`. Several test builds used that earlier revision.
Check the bundle's `COMMIT` before choosing a rollback package.

- To upgrade, repeat the install steps from a newer bundle.
- To roll back, verify the previous bundle and run
  `sudo pacman -U ./pepite-*.pkg.tar.zst` in that folder. Confirm the downgrade.
- To remove Pépite, remove any autostart entries or key bindings you added
  and run `sudo pacman -R pepite`.

Pacman leaves your recordings, imports, clips and Studio projects in place.
Reopen the editor after switching versions. If you use background recording,
restart it with `pepite autostart`. Arch updates to shared libraries
can require a new build of Pépite. Use a matching build or rebuild from source
if an older package no longer runs.

## Package contents

`COMMIT` identifies the source archive. `PKGBUILD` checks that archive before
building. See CONTRIBUTING.md inside the source for build requirements.
`DEPENDENCIES.txt` lists runtime, optional and build dependencies.
Find the MIT license and Rust dependency notices in
`/usr/share/licenses/pepite/` after installation.
