---
paths:
  - "scripts/closed-lid/**"
---

# A PC with its lid closed or with no monitor

- Owner, 17.12.2026: it has to work like that; never ask him to open a lid.
- With no display Windows draws nothing: Resolume Arena stops at its
  start-up window, Ableton's windows stay blank over remote control.
- `closed-lid.ps1 -Install`, run elevated as the logged-in user: a logon task
  plugs RustDesk's virtual display (usbmmidd) in while no display is
  attached, or only a panel that Windows forces, and takes it out once a real
  one is. Log:
  `C:\Program Files\dasio\closed-lid\closed-lid.log`. Needs RustDesk's driver.
- A virtual display plugged in by hand is gone after a reboot; that is why
  this came back every few weeks.
- With the lid closed EnumDisplayDevices lists no attached adapter at all
  (songs-snv 17.12.2026, "attached before:" empty; mbc lid closed: only the
  virtual adapter, 0x5). With AMD's newer driver
  the panel stays attached with its lid closed although no monitor answers
  (songs-snv since 19.12.2026, mbc since 23.12.2026). On mbc Windows forces
  it: `QueryDisplayConfig` target status 0x11, FORCED_AVAILABILITY_SYSTEM
  (songs-snv: not read yet). The desktop draws there (on songs-snv Resolume
  too), but it has no vertical blank, so Ableton's window stays black
  (dasio#360). The watch counts a forced panel as none; when Windows does not
  say, a look decides nothing (the log says so). Do not ask for a monitor
  device instead: the virtual one lists none either. Out of the virtual
  display only after a real one stayed 30 s. Each plug-in call adds one
  display, and Windows cannot tell a virtual display that is there but
  turned off from one that never came: usbmmidd's four sources are listed
  (state 0x0) either way and no monitor device appears under
  ROOT\DISPLAY\0000 (mbc and songs-snv, 17.12.2026). So every plug-in is
  out-then-in (never a second display, also after a restarted watch), a
  plug-in that shows nothing is tried again after 10 min (3 at most, until
  a display shows), and one Windows refuses after 1 min, then every 10 min.
  The log says whether the take-out went through (`call ok`) or was
  refused; whether usbmmidd refuses it with nothing plugged in is not
  measured yet.
- `Stop-ScheduledTask` ends only the task's conhost: the watch under it runs
  on with its old code. `-Install`/`-Remove` end it by its command line;
  `Wait-Process -Timeout` reports a timeout as a non-terminating error, so
  the process is read again before "stopped" is said. The task's instance
  is stopped only once no watch is left: a watch that survives keeps it,
  so IgnoreNew blocks a second watch.
- `-Install` after disabling the old task runs stop, copy and register in
  one block: any failure puts the old task back on and starts it, and the
  message names the stage, what the old task runs and what the target file
  holds (read from the disk). The copy goes to `closed-lid.ps1.new`, then
  `[IO.File]::Replace` with a `.old` backup puts it in place (the action
  runs that fixed path). Not `Move-Item -Force`: on PowerShell 5.1 it
  deletes the target first when the rename fails, leaving no script. Proven on songs-snv 17.12.2026
  with `.new` held open: "could not copy the script", the old task on
  again, one watch running.
- `-Install` counts as done only when one watch runs the installed copy and
  its `watch started (pid N)` line is in the log (or `.log.1`) since the
  install: a watch that dies in its start-up (an Add-Type compile refused)
  writes none. Log times are UTC, written and parsed in the invariant
  culture (a custom format's `:` is the culture's time separator; fi-FI
  writes `.`), all through `Format-LogTime`.
- PowerShell 5.1: `return` inside `$x = foreach (...)` in a function also
  returns what the loop already emitted (an array, not ''); collect with
  `$x += ...` instead. Program Files comes from HKLM (`ProgramFilesDir`),
  never `$env:ProgramFiles`: the task runs in its user's environment, which
  `HKCU\Environment` overrides. `-Install` copies the script to
  `C:\Program Files\dasio\closed-lid\` (admin-only by default: the elevated task
  must not run a file a user could change; no rights to set). Its log and
  Add-Type's TEMP live there too (the elevated watch never compiles into
  or writes through the user's folders).
- songs-snv and mbc have it (17.12.2026). `vmon.ps1` by hand is not needed on
  a PC with the watch.
