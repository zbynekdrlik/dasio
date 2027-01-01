---
paths:
  - "scripts/closed-lid/**"
---

# A PC with its lid closed or with no monitor

- Owner, 17.12.2026: it has to work like that; never ask him to open a lid.
- With no display Windows draws nothing: Resolume Arena stops at its
  start-up window, Ableton's windows stay blank over remote control.
- Two scripts, both elevated as the logged-in user. First
  `virtual-display.ps1 [-Width 2560 -Height 1440 -Hz 240]`: the display as one
  device (`Root\MttVDD`), left switched off where a screen is, on where none is. Then `closed-lid.ps1 -Install`: a
  logon task switches that device on while no display is attached, or only a
  panel that Windows forces, and off once a real one is. Log:
  `C:\Program Files\dasio\closed-lid\closed-lid.log`.
- **The rate matters** (dasio#399, 1.1.2027): Arena draws in step with the
  screen. Pictures a second at the LED wall: 59.8 on ours at 240 Hz, 57.5 on ours at 165, 24 to 30 at
  60, 59.9 with none while it ran already (at its start it needs one, and without one a screenshot is black). RustDesk's display (usbmmidd) has 60 Hz compiled in,
  that is why it is not used any more. RustDesk may still show it by itself;
  the watch counts it as no display and leaves it to RustDesk. The settings of ours hold one mode, so
  Windows cannot choose another.
- The display's driver (found on the CI's Windows, 1.1.2027): Windows switches
  a device on when it gives it its driver, also one that was off, so an
  install shows the display for a moment; `pnputil /enable-device` answers 50
  for a device that is on already; it reads its settings only when its device
  starts. The device's state survives a restart of Windows. Its pipe
  (`MTTVirtualDisplayPipe`, open to every program while the display is on) is
  not used: a reload through it crashes the driver (its issue 545).
- What the first starts with a closed lid showed (songs-snv, 1.1.2027): `pnputil` does not switch
  off the only display: Windows keeps the order for its next start and calls every later one done (3010, then
  50). `Disable-PnpDevice` does it at once.
  And `pnputil` cannot switch on a device that was off when Windows started (1167, "not connected");
  `Enable-PnpDevice` can. So the watch uses the PnpDevice cmdlets and believes only the device's state.
  The CI cannot test either: its Windows always has a screen and is never restarted. After a change here
  restart a PC whose lid is closed, with the display off before.
  The lid's sensor can be asked: `PowerSettingRegisterNotification` with the GUID of the lid switch answers at once (0 = closed).
- With the lid closed EnumDisplayDevices lists no attached adapter at all
  (songs-snv 17.12.2026, "attached before:" empty; mbc lid closed: only the
  virtual adapter, 0x5). With AMD's newer driver
  the panel stays attached with its lid closed although no monitor answers
  (songs-snv since 19.12.2026, mbc since 23.12.2026). On mbc Windows forces
  it: `QueryDisplayConfig` target status 0x11, FORCED_AVAILABILITY_SYSTEM
  (songs-snv: forced too, 1.1.2027). The desktop draws there (on songs-snv Resolume
  too), but it has no vertical blank, so Ableton's window stays black
  (dasio#360). The watch counts a forced panel as none; when Windows does not
  say, a look decides nothing (the log says so). Do not ask for a monitor
  device instead. Out of the virtual display only after a real one stayed
  30 s. Every plug-in is out-then-in, so a display that is on and shows
  nothing starts anew; a plug-in that shows nothing is tried again after
  10 min (3 at most, until a display shows), and one Windows refuses after
  1 min, then every 10 min.
- `Stop-ScheduledTask` ends only the task's conhost: the watch under it runs
  on with its old code (and logs its switching as failed, "no process is on the other end of the pipe",
  though it worked: the cmdlets' progress has no console). `-Install`/`-Remove` end it by its command line;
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
- songs-snv and mbc have the watch since 17.12.2026. mbc runs the old one
  with usbmmidd until its next closed-lid install (nothing draws in step with
  its screen); there RustDesk's display stays in until the next start.
