---
paths:
  - "scripts/**"
  - "crates/asio-driver/**"
  - "docs/**"
---

# Switching a DAW onto a dasio instance

A switch is done only when all four steps below are checked.

## 1. Ableton's channel configuration

- When a new ASIO device is chosen, Ableton enables only inputs and outputs 1/2. It shows the set's other routings greyed, and they carry silence.
- Ableton keeps each ASIO device's Input/Output Config (each pair's mono and stereo activator, plus its labels) in its own record in `Preferences.cfg`.
- After the switch, give the new device exactly the previous device's activators and labels. Never "all on": the owner's rule, 3.11.2026.
- Read the previous record from `Preferences.cfg` (the private tools hold a reader).
- Apply it in Settings → Audio → Input/Output Config.
- Then verify by reading the saved `Preferences.cfg` back.

## 2. The DAW's audio while it applies

- Applying a config change in Ableton's Settings freezes its audio for up to about 10 s.
- Late blocks counted in that time are Ableton's, not dasio's. Leave that window out of any measurement.

## 3. Links the old router made between DAWs

- A router such as VB-Matrix also linked the two DAWs directly (one DAW's outputs into the other's inputs) and mixed sums.
- Map every live point of the router to a Dante subscription between our own devices, or to an owner decision.
- After the switch, list every receiver that still subscribes to the old card or router: those receivers are silent now.
- The DAW's inputs move too. On the new device, DAW input N is that device's RX N.
  1. Before the move, save the old device's full RX list (RX number → source channel@device, status), e.g. `netaudio subscription list` or dcontroller `/api/devices`, under `~/.config/dasio/snapshots/`.
  2. Carry over every entry to the same RX number on the new device, with the same source. Unresolved ones are included: the source may only be off right now (e.g. a wireless receiver powered off), and it still needs its subscription.
  3. Read the new device's RX list back and compare it with the saved list, number by number.
- Patches aimed at the old router's channels (e.g. card RX 49 of the VB-Matrix era) feed nothing now.
- Why: the 5.11.2026 move of master onto the AIC128-D carried only the connected entries, so master never got HAND 1 at the 8.11 service (dasio#1).

## 4. Verify with signal

- A subscription in status "Subscribed" proves the transport only. So does a flow's packets in dcontroller's history (`/api/history/{device}`).
- Check the receiving DAW's meter while the sending DAW plays. dasio reads no Ableton itself: ask fohmixer by peer for a read-only meter read of the named track.
- A source nobody can play (a mic with nobody on site) is proven by a substitute source:
  1. Note the RX's current state: its source, or none.
  2. Point that same RX at a channel that carries signal right now, ideally one of our own TX channels. Only that RX changes; no other device's subscriptions are touched. When the RX belongs to a device that is not ours (e.g. the AIC128-D card), the owner OKs the change first, like any subscription change there.
  3. fohmixer reads the DAW track's input meter: above 0 = the path from that RX into the DAW works.
  4. Restore the noted state exactly (a source = re-subscribe it; none = remove the subscription), then read the RX back.
- A track muted in the set passes nothing to the output even when its input meter moves. Report it to the owner; the set is not dasio's.

## Changing an instance's block or channel count

- The shared memory between the driver and the service cannot be resized
  while the DAW holds it.
- Close the DAW's audio device (or the DAW) before a service restart that
  changes `block`, `rx` or `tx`. Otherwise the service refuses to start and
  logs "the DAW still holds the shared memory of the old layout"; SCM keeps
  restarting it until the DAW lets go.
- A restart with the same shape (W, TX latency, margins) is fine with the
  DAW open.

## What a DAW sees before its device is up (dasio#269)

- Until 0.1.194's driver DLL is loaded, a DAW that opens a dasio driver
  while its device is not running (a PC boot, the address wait, a stopped
  or crashed service) is shown a made-up 8 in / 8 out. Ableton then drops
  every channel it had enabled above 8 and does NOT turn them back on when
  the real count returns (mbc, 30.11.2026: most of its enabled inputs
  and outputs above 8 were lost, the solo outputs too). The Input/Output Config in `Preferences.cfg`
  is rewritten from what the DAW saw.
- From 0.1.194 (driver DLL AND service), the service writes the instance's
  shape before any wait and the driver shows that shape with no device
  (`startup-counts.md`, "What a DAW sees before its device is up"). The DAW
  still gets one reset request when the device comes up; its channel
  count is the same, so it keeps its config.
- Safe start order for a PC that still has an OLDER driver DLL installed
  (before 0.1.194): start the PC,
  wait until dtray shows the instance running, only then start the DAW, and
  check the driver shows its real channel count before changing any
  input. Never save the set or change Input Config if the DAW opened 8 x 8;
  keep a copy of `Preferences.cfg` first.
- A PC with the NEW service and an OLD driver DLL gets no protection: the
  record is only read by a 0.1.194+ driver. The shm protocol is unchanged
  (VERSION 6), so the new service and an old loaded DLL still attach to each
  other. Which one a DAW runs: a `dasio_driver.dll.old-*` in the
  program folder that an administrator cannot open for writing is one a DAW
  still has loaded. Not the hash of the path in the DAW's module list: Windows keeps
  the path of the load, where the new file is by now.
- To see which a driver used: its `getErrorMessage` (dtray's Hardware
  Setup, a host's log) starts with `free-run 54x32 block 256 (record)` or
  `free-run 8x8 block 32 (no record|record refused)`.
- To prove what Live opened, read Live's own `Log.txt` (`%APPDATA%\Ableton\Live <ver>\Preferences`): each open logs
  `ASIO: <driver>: GetAsioData: InChannels: N OutChannels: M`, then
  `Audio In Out: Input Channels: X` / `Output Channels: Y` (the enabled count) and one
  `CreateBuffer: In|Out channel k` line per enabled channel; `AsioResetRequest` marks a reset. Compare an earlier good
  open with the suspect one (mbc 30.11.2026: good opens 44/6, the boot open 8x8 left 6/4).
- Before any repair, copy `Preferences.cfg` and the set (`.als` and Live's own `Backup\` copies) off the PC by
  hash (read with `FILE_SHARE_READWRITE`, Live keeps them open), then read Input Config with the private reader
  (`ableton_io.py`). A set's track inputs (`AudioInputRouting`, `AudioIn/External/M<n>|S<n>`) survive a
  disabled Input Config, so the set alone shows which channels it expects.

## Renaming a dasio device in Dante (dasio#271, dcontroller#169)

- The Dante name is `name` in the instance's config; the ASIO name a DAW lists is `install.ps1 -Name` (the
  registry). They are separate. A rename changes the Dante name only: pass the SAME `-Name`. A new ASIO name is a
  new device to Ableton, which enables only 1/2 and drops the rest of its Input/Output Config.
- The instance exe follows the Dante name (`dasio-<name>.exe`). Update the site PC profile's `[[process]]` entry
  for it in the same step: `install.ps1`'s CPU step (`pc-profile instance-cpus --exe <new exe>`) refuses while
  the old exe's entry still holds the instance's CPUs. Ask it before the stop, with `--profile <the changed copy>`
  (soundgrid-pp, 27.12.2026: asked after the stop, the bridge was silent until the old version was started by hand).
- The Windows firewall rule follows the exe too (`install.ps1` from 1.0.18 on, dasio#290). With an older one, on a PC
  whose firewall blocks by default (Windows' own state), the renamed device is listed in Dante and every receiver says "Transmitter setup failed", its
  own page `0x1000: no reply`: point the old rule at the new exe (`Set-NetFirewallRule -Program`).
- The install removes the old name's dtray file (`dstack\devices\<old>.device`) and the old exe once the new
  service runs (`renamed from ...`, `removed the instance's old binary ...`); a rollback puts the old name back.
- The order: dcontroller renames the device in Dante first, then the config gets the same `name` and the install
  runs. The device's state (`state.toml`: its own subscriptions, channel names) stays then (dasio 1.0.0 and newer,
  dasio#290). A config-only rename, or an older `install.ps1`, moves the state aside as `state.toml.replaced-*`
  and the device's own subscriptions are gone.
- Every receiver of the device's TX subscribes by device name: dcontroller re-subscribes them in the same step
  (save the list first, read it back, check levels). The restart is a few seconds without the device's audio.
- One device at a time, dcontroller's timing; log each on dcontroller#169.

## Restarting a DAW or toggling its audio engine

- After a DAW restart or an Audio Engine toggle, check the instance log for
  `attached=1`, and Ableton's own Start line, before the next step.
- A new driver DLL reaches a DAW at the DAW's next start, also when the
  install ran with the DAW open (dasio 1.0.5, dasio#357: the installer moves
  the loaded file aside and puts the new one in its place). An install with
  1.0.4 or older and `-KeepHeldDriver` left the OLD file: a DAW restart
  loaded the old one again (FOH 11.11.2026, the keys notebook 24.12.2026).
  Compare the installed file's hash with the bundle's before you say that a
  PC has the new driver.
- An Audio Engine off/on does not load a new driver. Live keeps
  `dasio_driver.dll` loaded with its engine off (FOH, 10.11.2026). COM
  also keeps a loaded DLL per CLSID, so re-registering another file name
  does not help either (dasio#28).
- Quit a DAW only after checking two things: the window title for `*`
  (unsaved changes), and the PC's last input time (someone working).
- At the save prompt, answer No unless the change is one the set needs
  (owner 4.11.2026). Never save after load or recording tests.
- In event mode, nothing is saved for dasio's sake.
- Before a reboot, quit Live through its own quit (No at the save prompt): `scripts/reboot-daw-pc.ps1` does it
  (`quit-live.ps1`, never a kill) and refuses to go down while a Live runs.
  - After a forced restart, Live offers to recover the set from its undo
    store: answer **No**, so that the saved set loads.
  - On mbc, 10.11.2026, "Yes" brought back three track mutes that differed
    from the saved set. The stream lost its sync mic and was ~19 dB quiet
    until they were set back.
