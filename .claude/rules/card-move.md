---
paths:
  - "drivers/ndis-pacer/scripts/install.ps1"
  - "scripts/nic-driver-guard.ps1"
  - "crates/dasio/src/place.rs"
  - "crates/dasio/src/pc_profile/card_threads.rs"
---

# Moving a PC's networks to another card

A PC keeps one network card (owner, 31.12.2026). When that card is exchanged (songs-snv from a PCIe to a USB one, 1.1.2027, dasio#396):

- **Order: the current filter and the card's values first, the cable last.** A USB card under a filter older than
  `NicThreadPriority` lost packets 46 times in six minutes (`ndis-pacer.md`, "The card's own threads").
- **Making a second Realtek VLAN adapter takes IPv4 off the one in use** (Tcpip 4207 "failed to bind to its provider") and
  silences the LAN for 9 s. Turning its `ms_tcpip` binding off and on does not bring it back, a restart of Windows does. So:
  make the adapter, restart, then move the cable.
- **The card's driver is looked at before the move.** Windows gave songs-snv's new USB card the general driver that had lost packets
  on mbc weeks before; nothing said so for nine hours (`pc-profile.md`, "two Realtek drivers"; must-have since 1.0.40).
- What goes along: the LAN address, routes and DNS; the Dante address (no gateway, category Public); the adapters' NAMES (`iface`
  in `device.toml` is a name); `nic_guid` in the PC profile; then `dsync`, the hub, `dasio-<n>`, `dsend`. The leg's firewall rules
  stay on the old adapter until dstack moves them: tell dstack.
- **A program that sends NDI keeps the address it started on**: Arena sent nothing until it was started anew.
- The two cards never both have the link, so a script has to follow the cable by itself, as SYSTEM, without the network.
  - A PowerShell function named like an alias never runs (`Ren` ran `Rename-Item`): check the names with `Get-Alias`.
  - After a move that broke off, no card has the address: the way back must not ask which card has it, but which has the link.
  - A dry run that stops before the first change proves neither. 11 minutes without network, and somebody on site had to help.
- **The old card goes off for the next start, not live**: a live card under a Realtek VLAN adapter is never disabled (it has crashed a PC). As SYSTEM set
  bit 0 of `ConfigFlags` under `HKLM\SYSTEM\CurrentControlSet\Enum\<PnPDeviceID>` of the card and of its VLAN adapter; Windows starts neither next time.
