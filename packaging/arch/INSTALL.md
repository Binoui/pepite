# Pépite on Arch Linux x86_64

Pépite releases are **source-only**. The Arch bundle includes a `PKGBUILD` to
build the native Rust CLI (`pepite`), GPUI desktop app (`pepite-desktop`) and a
**Pépite** application menu entry on your machine.
Use an up-to-date Arch system. The desktop editor needs X11 or Wayland and
a working Vulkan driver for your GPU. Background recording is optional and requires separate setup.

## Build and install

Extract the `pepite-arch-source` bundle from a trusted build into a fresh
folder. Run these commands there. GitHub's automatic “Source code” downloads
only contain the repository. For those, follow **Build from source** in README.md.

```sh
sha256sum --strict --check SHA256SUMS
cat COMMIT DEPENDENCIES.txt
less PKGBUILD
```

Continue only if every file passes, the commit matches the build you chose
and you trust the recipe. Checksums detect corruption but cannot authenticate
the publisher. Keep a copy of the original bundle for rollback.

Update Arch, then run `makepkg` as a regular user. It asks for permission
to install missing dependencies and the finished package. Rustup and Cargo
need network access to download the pinned compiler and locked crates.

```sh
sudo pacman -Syu --needed base-devel rustup
makepkg --syncdeps --install
type -a pepite pepite-desktop
```

Both commands should resolve to `/usr/bin` first. If you previously
installed with uv or Cargo, check for older commands in `~/.local/bin`
or `~/.cargo/bin`. For this shell, run `export PATH="/usr/bin:$PATH"`
and check again. Close any running older version before launching Pépite.

## Export a first clip

1. Launch **Pépite** or run `pepite open`. In the empty Library, choose **Try a sample**.
   A separate window opens with a ten-second cut of two WoW kills. Capture stays off.
2. Press **P** to preview and **Ctrl+Enter** to export.
3. Look in `~/Videos/pepite/sample` for the MP4 and JSON files.
   If you set `PEPITE_INBOX`, look in its `sample` subfolder instead.

Close the sample window to return to your Library. If your Library already has recordings
or clips, run `pepite desktop --sample` and press **Ctrl+2**. Press Right twice, then **I**,
**L**, **O** to select seconds 2 through 12.

Choose **Open recording** or **Import** in Library, or drop an H.264 MP4 or MKV
with one AAC track or no audio into the window. If the file picker fails to open,
install a file chooser portal such as `xdg-desktop-portal-gtk` and restart your desktop session.
You can trim immediately or match a WoW log first.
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
- **Before rolling back**, move unrelated files and folders out of the recording folder.
  Earlier recorders can delete timestamped MP4s and directories on startup or during rotation.
  Rebuild from the previous verified source bundle, or use
  `sudo pacman -U ./pepite-*.pkg.tar.zst` in a folder containing just the
  trusted package you built earlier. Confirm the downgrade.
- To remove Pépite, remove any autostart entries or key bindings you added
  and run `sudo pacman -R pepite`.

Pacman leaves your recordings, imports, clips and Studio projects in place.
Keep existing `PEPITE_DIR`, `PEPITE_INBOX`, `PEPITE_WOW`, hotkeys and recorder autostart
entries. The editor ignores the retired `PEPITE_PORT` setting. The optional CS2 listener
uses its own `PEPITE_CS2_PORT` setting.
Reopen the editor after switching versions. If you use background recording,
restart it with `pepite autostart`. Only one recorder can use a recording folder at a time.

After upgrading, older recordings without a `.pepite-session` marker remain playable
and consume space outside the recorder's cap. Manage those files manually.
If an old `.live` file blocks startup, confirm that all recorders have stopped
before moving that file out of the recording folder.

Arch updates to shared libraries can require a new build of Pépite.
Use a matching build or rebuild from source if an older package no longer runs.

## Source and notices

`COMMIT` identifies the source archive. `PKGBUILD` checks that archive before
building. See CONTRIBUTING.md inside the source for build requirements.
`DEPENDENCIES.txt` lists runtime, optional and build dependencies.
`LICENSE`, `THIRD_PARTY.txt` and `COPYRIGHT-library.html` cover Pépite's MIT
license, crate notices and Rust standard library credits. The local package
installs copies under `/usr/share/licenses/pepite/`. Keep compiled packages
local while [binary distribution is under review](https://github.com/Binoui/pepite/issues/11).
