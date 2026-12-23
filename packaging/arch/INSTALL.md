# Pépite on Arch Linux x86_64

One package installs the local Python service, web editor and native Clipper.
Use an up-to-date Arch system. The desktop editor needs X11 or Wayland and
a working Vulkan driver for your GPU. The web editor needs a browser with H.264
support. Background recording is optional and requires separate setup.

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
type -a pepite pepite-desktop clipdesk
```

All three commands should resolve to `/usr/bin` first. If you previously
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

Run `pepite desktop` in your systemd user session. Choose **Import** in
Library or drop an H.264 MP4 or MKV with one AAC track or no audio into
the window. You can trim immediately or match a WoW log first.
Pépite stores a copy in the inbox. Allow twice the file size for an MKV.
Press **Ctrl+1** to review saved clips, then **A** to add each one to a
montage. Choose **Open in Studio** to arrange and export it. Run
`pepite open` to view the same library in the web editor.
Without a systemd user session, keep `pepite serve` running in another
terminal and open http://127.0.0.1:8765/ in your browser.

## Upgrade, roll back or remove

Finish any recording and save your project. Close all Pépite windows and tabs.
Stop any manually started service with Ctrl+C. For systemd, stop the active
user units with `systemctl --user stop pepite-recorder.service pepite.service`.
A unit that was never started may be missing.

- To upgrade, repeat the install steps from a newer bundle.
- To roll back, verify the previous bundle and run
  `sudo pacman -U ./pepite-*.pkg.tar.zst` in that folder. Confirm the downgrade.
- To remove Pépite, remove any autostart entries or key bindings you added
  and run `sudo pacman -R pepite`.

Pacman leaves your recordings, imports, clips and Studio projects in place.
Reopen the editor after switching versions. If you use background recording,
restart it with `pepite autostart`. Arch updates to Python or shared libraries
can require a new build of Pépite. Use a matching build or rebuild from source
if an older package no longer runs.

## Package contents

`COMMIT` identifies the source archive. `PKGBUILD` checks that archive before
building. See CONTRIBUTING.md inside the source for build requirements.
`DEPENDENCIES.txt` lists runtime, optional and build dependencies.
Find the MIT license, hls.js notices and Rust dependency notices in
`/usr/share/licenses/pepite/` after installation.
