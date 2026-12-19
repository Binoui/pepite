# Agent instructions

## Never start Xvfb with `-displayfd`

Also avoid `xvfb-run -d`, which passes that flag. It skips the X lock files. On a Wayland desktop it can
take over `:0` and delete its socket on exit. X11 apps such as Steam then cannot start.

To run a command on a private display, use this form:

```bash
env -u WAYLAND_DISPLAY xvfb-run -n 200 -a -s "-screen 0 1440x900x24" <command>
```

Keep `-n` before `-a`. The other order can join a display that another process uses.

In Python tests, use `xvfb()` from `packaging/arch/smoke.py`.
