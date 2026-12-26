# Agent instructions

## Reuse a desktop build in a fresh worktree

On Linux with reflink support, run `native/seed-target /path/to/trusted/native/target release`
before the first release build in a new checkout. Use `debug` for dev builds. Pick an idle
build on the same filesystem with the same toolchain and system libraries. The helper
copies dependency artifacts only. Run Cargo as usual in `native/` to build this checkout.
If seeding is unavailable, use Cargo directly. See [CONTRIBUTING.md](CONTRIBUTING.md).

## Never start Xvfb with `-displayfd`

Also avoid `xvfb-run -d`, which passes that flag. It skips the X lock files. On a Wayland desktop it can
take over `:0` and delete its socket on exit. X11 apps such as Steam then cannot start.

To run a command on a private display, use this form:

```bash
env -u WAYLAND_DISPLAY xvfb-run -n 200 -a -s "-screen 0 1440x900x24" <command>
```

Keep `-n` before `-a`. The other order can join a display that another process uses.

In Python tests, use `xvfb()` from `packaging/arch/smoke.py`.

## Rust checks

For core and CLI iteration, run `cargo test --locked --no-default-features`
in `native/`. Add `--test <target>` for one integration suite. This skips
GPUI and the desktop binary. Use the default features for desktop changes
and the full checks in CONTRIBUTING.md before release.

Coordinate agents sharing a Cargo target directory. Run one build at a
time and reuse its binaries for window tests. Let one agent run the
combined suite after the edits land.
