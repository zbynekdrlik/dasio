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
- songs-snv has it (17.12.2026). mbc uses `vmon.ps1` by hand so far.
