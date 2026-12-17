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
  attached and takes it out once a real one is. Log:
  `%LOCALAPPDATA%\dasio\closed-lid.log`. Needs RustDesk's driver.
- A virtual display plugged in by hand is gone after a reboot; that is why
  this came back every few weeks.
- With the lid closed EnumDisplayDevices lists no attached adapter at all
  (songs-snv 17.12.2026, "attached before:" empty; mbc lid closed: only the
  virtual adapter, 0x5). Decide on adapters: the virtual one lists no
  display under it, so a per-display check would plug it again and again. Out of the virtual
  display only after a real one stayed 30 s; a plug-in not yet attached
  is never repeated within 60 s (each call adds a display).
- songs-snv has it (17.12.2026). mbc uses `vmon.ps1` by hand so far.
