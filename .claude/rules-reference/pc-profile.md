# Full text of `.claude/rules/pc-profile.md` (kept by `airuleset.py rules-split`)

# The PC profile (dasio#5)

- **The baseline first (dasio#128, owner 15.11.2026).** Every proven
  setting lives in `config/baseline-pc-profile.toml`, built into dasio and
  merged with each PC's own profile (`pc_profile::load`). A new finding on
  any PC goes into the baseline (with its why and ticket), not into one
  PC's file; a PC's file holds only site data (adapter GUID, CPU layout,
  its own services, overrides). NIC-family settings carry `nic_service`
  (the Dante NIC's driver service, e.g. `rt640x64`); power-plan values use
  `{active_scheme}`. Never set up a new PC by redoing findings one by one.
  A standard NDIS keyword that means the same on every miniport gets NO
  `nic_service`, else a NIC of another driver skips it while the check
  reads fine: `*LsoV2IPv4/6 = "0"` hold every Dante NIC (`must`, with
  `absent_ok` for a NIC without LSO), since mbc's USB Realtek
  (`rtu56cx22x64`) ran LSO on unseen (19.11.2026, dasio#24). Values that
  differ by driver (`*SpeedDuplex`, `*ReceiveBuffers`, ...) keep the
  scope. EEE is the exception by owner rule (20.11.2026: EEE on any rig
  device is a serious fail, 0.1.154): `*EEE` (NDIS standard) and Realtek's
  own `AdvancedEEE` and `EnableGreenEthernet` = "0" hold every Dante NIC
  that has them, `must` + `absent_ok`; those two names exist on Realtek
  drivers only (rt640x64 from FOH's tuning, dasio#1; mbc's rtu56cx22x64
  read 20.11), where 0
  is off. Since dasio#278 every keyword of dstack's NIC standard's `eee`
  rule (`*EEE`, `EEE`, `AdvancedEEE`, `EnableGreenEthernet`,
  `*EnableGreenEthernet`, `GreenEthernet`, `EEELinkAdvertisement`) holds
  that way; a driver naming EEE otherwise still is not covered: read a new
  NIC's `Get-NetAdapterAdvancedProperty -AllProperties` and ask dstack to
  add it to the standard. A driver-free must-have needs `absent_ok` (a test holds it): one
  driver's keyword must-have on every NIC would stop the device on any
  other NIC. A site copy of such an entry replaces the baseline's whole,
  `absent_ok` included: FOH's, dsg's and mbc's site LSO entries go at
  each PC's next rollout. A Dante NIC whose keys (class key, device key)
  are not found from `nic_guid` (`Reader::nic_found`) is ONE line
  (must-have when a must-have entry sits on its keys or needs its
  driver), and no entry on its keys is read or written, a driver-free one
  included (FOH's site file overrides every NIC entry with a driver-free
  copy). A class key found without `DeviceInstanceID` counts as not found
  (fails closed, never seen on a PC). A NIC found with an
  unreadable driver service gives that line only when driver-scoped
  entries need the driver (must-have only through a driver-scoped
  must-have); its keys are read as ever.
- **The Dante NIC's values come from dstack's NIC standard** (dasio#278,
  0.1.199+): `pc_profile::nic_standard` turns `dstack::lso::standard::FILE`
  (dstack's `docs/nic-standard.json`, embedded; dstack's own `Entry` does not
  parse `values`, so dasio reads them) into `{nic_class}` rows at
  `baseline()`: per chip, each Windows value with one expected string,
  `compare` equals, not `report`, not `link:*`, scoped `nic_service` = each
  allowed driver file's stem (`rt640x64`, `rtu56cx22x64`,
  `rtu53cx22x64`; `rtucx22x64` until the standard's version 17); and each `eee`/`every_nic` keyword driver-free,
  `absent_ok`, left to a driver whose chip entry holds it (`RegEntry::not_on`,
  internal only). Must-have stays dasio's table (`MUST_EVERY_NIC` + every
  `eee` keyword: absent fine; `MUST_PRESENT`, the rt640x64 timing values:
  absent a problem). A baseline row with the same keyword on an overlapping
  driver wins and the standard's row is not added; where its value differs,
  `differences` lists it and a test pins the list (today only LSO absent
  fine on rt640x64 and rtu53cx22x64, dasio#24; the WoL rows of dasio#26 went
  at v0.6.254, standard v11 holds them 1). A value
  the standard should change is asked of dstack, never typed into the
  baseline. `PnPCapabilities` (`compare: bits`) and `link:*` are not taken.
  Moving the dstack tag moves these values: read `differences` and the new
  rows before a rollout (an `apply` writes them).
- **Power-plan values go through powercfg** (dasio#128, mbc 16.11.2026):
  `apply` sets an `{active_scheme}\<subgroup>\<setting>` `ACSettingIndex`
  / `DCSettingIndex` DWORD with `powercfg /setacvalueindex|/setdcvalueindex
  scheme_current <subgroup> <setting> <value>` + `powercfg /setactive
  scheme_current` (`pc_profile::powercfg_commands`), never a registry
  write: a value the scheme never stored stayed absent after one. Keep
  every baseline power entry in that shape (a test checks it).
- **The CPU layout is computed** from the PC's logical CPU count
  (`pc_profile::Layout`, dasio#128): system CPUs first (1 per 8, at least
  1, whole cores from 2 up: Windows, every program, the Dante NIC), then
  each dasio instance (4 CPUs on 16+, else 2), then the DAW. FOH 32/2 =
  0-3, 4-7, 8-11, 12-31; mbc 12/1 = 0-1, 2-3, 4-11; dsg 4/1 = 0, 1-2, 3.
  **With a second system core (17 CPUs or more, FOH) CPUs 2-3 are the Dante
  NIC's alone** (0.1.241, dasio#333): 2 its interrupts and RSS, 3 the
  filter's DPC and rxd; the programs and the
  other devices get 0-1, and Windows reserves 2-3 with dasio's CPUs. Why:
  a program's one large `send` (AbleSet to presenter, 1.6 MB) runs tcpip at
  DISPATCH_LEVEL for 1.4 ms, and on the NIC's CPU its DPC, so every packet
  of ours in and out, waits that long. Thread priorities cannot help.
  The card was on 2 with the NIC until 1.0.14: the Yamaha driver wakes the
  DAW's audio thread before its DPC is done, and a NIC interrupt in between
  (57 500/s) let the thread read the old buffer half, so the card played two
  blocks in the wrong order (dasio#207, FOH 24. to 26.12.2026). Since 1.0.15
  it is on the last CPU of dasio's instance 1 (FOH 7: no other device, no
  work over 11 us), not on 3: one run of the filter's `paceDpc` held that for
  517 us at AbleSet's send. Never put a sound card's interrupts on a CPU
  another device interrupts often.
  `dasio pc-profile layout` prints it. In a profile: `computed =
  "system_cpus"` (binary mask, 0-1 on FOH), `"nic_cpus"` (binary mask: the
  NIC's CPU, else the system CPUs), `"card_cpus"` (binary mask: a PCI audio
  card's), `"reserved_cpus"` (binary mask: every
  instance's CPUs and the NIC's own) or `"rxd_cpu"` (dword) on a registry entry,
  `{system}` / `{dasio:N}` / `{daw}` as a process affinity, `instances = N`
  (default 1) in the site profile. Never write a CPU mask by hand where the
  layout gives it.
- **An instance's CPUs are its own** (dasio#199, owner 19.11.2026: several
  dasio on one PC must not fight, now that Lasso is gone and the keeper
  sets exactly what the profile says). `layout::shares` (WARN + tray count,
  never must-have), in every check; the bridge's in-process check leaves
  `others_affinity` out, so its share shows only in `dasio pc-profile
  check` and a DAW instance's check:
  - a `[[process]]` entry that is not an instance's exe
    (`layout::instance_exe`: `dasio-*.exe` but not `dasio-keep.exe` or
    `dasio.exe`), or `others_affinity`, naming CPUs of an instance
    (`dasio:1..instances` from the layout `resolve` keeps in
    `Profile::layout`, and each instance exe entry's own mask), or the
    Dante NIC's own CPUs (dasio#333);
  - two instance exe entries on a common CPU;
  - an instance exe entry on the CPUs of two or more layout instances. An
    instance's own entry may reach into the DAW's CPUs (dsg's bridge 1-3 is
    its own DAW).
  install.ps1's CPU step (`dasio pc-profile instance-cpus --instance N
  --exe <instance exe>`, in the baseline step right after the nic_guid
  checks, so before the NIC driver step, `apply` and the service stop; a
  test-clock install skips it) refuses `-Instance N` beyond `instances` or
  with any entry but its own exe's (another instance's included) or
  `others_affinity` on its CPUs, or with its own exe's entry off its CPUs
  (some of them, nothing but them and the DAW's): instance N is the
  layout's `dasio:N`.
  `cpus()` and every loop here are bounded (`for i in 0..=MAX_CPUS`): an
  unbounded `while` hung both CI mutation jobs (PR #200).
- **A second instance on FOH** (the Yamaha AIC128-D replaced by dasio, for
  master Live): FOH runs `instances` 1 while `dasio-2` (master-asio-dante)
  stays disabled. To add it: `instances = 2` (layout 0-3 / 4-7 / 8-11 /
  12-31), its exe on `{dasio:2}`, then master Live and AudioGridderServer
  off 8-11 (both on 8-15 today; 12-15, or another split of 12-31 between
  band and master decided with numbers then), reserved CPUs still 2-31;
  `dasio pc-profile instance-cpus --instance 2 --exe
  dasio-master-asio-dante.exe` passes before the install.
- **The Dante NIC's RSS CPU is computed too** (dasio#128, 17.11.2026):
  `computed = "rss_cpu"` gives `*RssBaseProcNumber` and
  `*RssMaxProcNumber` as strings (`Layout::rss_cpu`), `*MaxRssProcessors`
  is 1: CPU 2 where the NIC has its own core, else CPU 0; never
  dasio's or the DAW's (dsg's receive DPCs on its pump CPU: to_asio
  underruns, dasio#120).
  **Windows runs RSS on a core's first thread only (an even CPU with two
  threads a core) and moves a range that holds none up to the next one** (dasio#296, 19.12.2026, read back on the
  songs PC): 0-3 with 2 processors ran on 0 and 2, 1-3 with 3 on 2 alone,
  1-1 on CPU 2, dasio's pump: 17,400 receive DPCs a second, 32 % of that
  CPU, and 14-20 seconds a minute with an overrun against 2 after the move
  to CPU 0. The registry says what was asked; what runs is
  `(Get-NetAdapterRss <name>).RssProcessorArray`. Baseline entries are
  `nic_service = "rt640x64"` only: mbc's USB Realtek (`rtu56cx22x64`) has
  no RSS (`Get-NetAdapterRss` finds nothing), its receive DPCs are the
  USB controller's. Not must-have. `apply` writes the values but never
  restarts the NIC (it prints `set ... (takes effect after a restart of
  the Dante NIC)`), and the check reads the registry, not the running driver
  (dasio#26, 0.1.166): `nic_restart::check` compares the last write of the
  NIC's class and device keys with the adapter's last start
  (`DEVPKEY_Device_LastArrivalDate`); keys written more than 10 s after it,
  while a NIC-keyed entry reads as wanted, give ONE non-must problem
  `the Dante NIC's registry settings: written, NIC not restarted (...)`
  (`unreadable (...)` when a time cannot be read). It clears after the NIC
  restarts; not must-have, since install.ps1 applies without restarting
  (except right after its NIC driver step, below) and refuses only on exit
  2. Key-level time: it cannot name the value. FOH's (0-3,
  base 0) and dsg's hand entries in their site profiles win until the
  rollout removes them; a site overrides all three or none. After FOH's
  rollout read `Get-NetAdapterRss` back.
  A site profile naming `rss_cpu` or `nic_cpus` needs 0.1.241+ (an older
  dasio refuses the whole profile, and 0.1.241 refuses the names before it:
  `dasio_cpus`, `rss_base_cpu`, `rss_max_cpu`, `rss_cpus`).
- **A DWORD on the NIC's class key holds a wanted decimal string** (0.1.222,
  dasio#286, `pc_profile::holds`, shared by `check`, `plan` and
  `nic_restart`). After FOH's NIC restart (17.12.2026, rt640x64) `ASPM` read
  as REG_DWORD 0 where the row wants "0": a false problem, and an `apply`
  would write the string and ask for the next NIC restart. Very likely the
  driver's start writes its own type (seen from the order of reads, not
  traced). On every other key, `{nic_device}` too, the type counts.
- **The USB card RTL8156B has two Realtek drivers, and Windows takes the
  wrong one by itself** (dasio#24, #396): the general `rtucx22x64` 11.19
  loses single packets of every flow under other traffic and counts none;
  the chip's own `rtu56cx22x64` 1156.22, pinned since 1.0.40, loses far
  fewer. `install.ps1 -NicDriver` puts it only on the card that carries
  Dante now; a card that is to take Dante over gets it by hand before the
  move (`pnputil /add-driver <inf> /install`, the files' SHA256 as in the
  baseline).
- **The Dante NIC's driver is a `[[nic_driver]]` entry** (dasio#128,
  17.11.2026), by the NIC's hardware (`hardware_ids` prefixes of its PnP
  hardware IDs, matched up to `&`/`\`), never by the driver bound now.
  Its `service` (the driver itself, the NIC's Enum `Service`; baseline
  `rt640x64`) is MUST-HAVE since dasio#298 (owner 18.12.2026: songs-snv's
  RTL8168 ran Realtek's NetAdapterCx `rt68cx21x64` as one silent WARN, its
  packet thread at priority 8 starved by app threads): any other driver,
  or one not read, refuses the start and `install.ps1` (before anything
  changes, `pc-profile nic-driver --hardware-id .. --service ..`). A PC that
  must deviate says so in its site profile: `[[nic_driver_deviation]]`
  `family`, `service` (exactly the driver it runs), `why` = a WARN quoting
  the why; one that does nothing (back on the pinned driver, another
  family) is a WARN "remove it". A site `[[nic_driver]]` of the same family
  keeps the baseline's `service` (one naming another driver does not
  load: a re-pin would be silent; state the deviation). Another version of the pinned
  driver stays a WARN (newer Realtek wanted, owner 18.11.2026).
  The USB card RTL8156B has its own entry, an RTL8153 none.
  `version`, `provider` (checked, WARN + tray count), `inf`, `signer` (the
  catalog's CN) and every `files` name + SHA256 (checked only by
  `install.ps1 -NicDriver <folder>` through `dasio pc-profile nic-driver`,
  which refuses any extra, missing or changed file and any other signer).
  The baseline pins Realtek 10.79.50.1003 `rt640x64.inf` for RTL8125 and
  RTL8168 (FOH, dsg and songs-snv run it, 18.12.2026; FOH's SHA256, read
  on FOH and songs-snv). Realtek serves only its newest release, so the
  folder is a copy of FOH's package (`pnputil /export-driver <oem inf>
  <folder>`, FOH's oem name read with `pnputil /enum-drivers`; FOH took it
  from the Microsoft Update Catalog, update
  550e9b33-fbee-4f94-91be-35e40347bc1a), put inside the bundle folder.
  The earlier pin, 10.79.20.1003 `rt640x64sta.inf`, measured best on FOH
  (dasio#1). `-NicDriver` is opt-in only: the adapter restarts (inside a
  dead-man whenever the PC's remote path runs on a NIC the driver's INF
  matches). `pnputil /add-driver /install` gives the
  driver to EVERY device the INF matches: a second Realtek NIC (often the
  remote path) restarts too, and a running instance loses its NIC (the
  step is before the instance's stop). `hardware_ids` must name the device (`&DEV_`/`&PID_`),
  never a vendor alone; `why` is required. The package's SHA256 are the
  trust anchor; the signer CN only adds Windows' own catalog check.
  pnputil keeps a driver Windows ranks higher: install.ps1 rolls back and
  refuses after the read-back; force the pinned one (the swap recipe
  below). A site
  `[[nic_driver]]` with the same `family` wins (dsg pins its own
  10.79.50.1003 export); it needs 0.1.121+ on the PC. A new pinned
  package: read its files' SHA256 and the catalog's
  `Get-AuthenticodeSignature` on a PC running it.
  dsg 18.11.2026 (10.79.20 -> 10.79.50.1003, from a dead-man task: the
  old package stays in the driver store, so `pnputil /delete-driver
  <new oem> /uninstall /force` rolls back): the new driver set a second
  NIC's Green Ethernet, Gigabit Lite, Power Saving and Shutdown WOL back
  ON (hold every property of a NIC that matters, the SoundGrid port too,
  in the site profile), and the Dante leg's DHCP client sent no request
  any more (renew hung; switch sniff: nothing on 67/68), so the device
  came up on link-local: give the Dante leg a static address instead.
  - **Layout A only, and it takes the NDIS driver** (owner 18.12.2026:
    "vsade kde ma byt dante vlan tak musi byt ako 70 a obsluzna siet bez
    taggov": Dante tagged on VLAN 70, the service LAN untagged, on every
    PC; never propose another layout). songs-snv (one RTL8168, Dante on
    dstack's Realtek VLAN adapter) went from NetAdapterCx
    `rt68cx21x64` to rt640x64 10.79.50.1003 under a dead-man on 18.12.2026
    and no binding changed: the base kept `ms_tcpip` + `rtk_vlanpt` +
    `dasio_pacer`, its untagged LAN address and gateway, and the VLAN
    adapter kept its address. The iem-snv TCP/IP loss (10.11.2026) came
    from CREATING a VLAN in Realtek's GUI (8169DiagV2), not from the driver
    under an existing VLAN adapter. So `install.ps1 -NicDriver` runs under
    layout A, and the step guards itself (PR 314 review, 18.12.2026;
    `scripts/nic-driver-guard.ps1`, bundled, dot-sourced only when
    SHA256SUMS lists it):
    - Before pnputil it reads every physical NIC (`Get-NetAdapter
      -Physical`: pnputil gives the driver to every device the INF
      matches) by InterfaceGuid: link, first hardware ID, the INF its
      driver came from (`DEVPKEY_Device_DriverInfPath`, the one to go back
      to) and the ComponentIDs of its enabled bindings (`ms_tcpip`,
      `rtk_vlanpt`, `dasio_pacer`), plus the Dante interface's address
      (`iface`, the VLAN adapter, state Preferred). The Dante NIC not
      among them, an unread INF or hardware ID, or the address not held
      refuses with nothing changed. So does a Dante leg on another adapter
      than the NIC (the VLAN adapter) holding its address from DHCP
      (`PrefixOrigin`): it takes a new MAC at each restart of the base
      (`pc-operations.md`), the lease would not come back and the step
      would roll back. Each NIC's line (INF, hardware ID, link, bindings)
      goes to the log, readable even when install.ps1 dies midway. The
      rollback is compiled then too (`Add-Type` of newdev.dll
      `UpdateDriverForPlugAndPlayDevicesW`, flags 5 = `INSTALLFLAG_FORCE` |
      `INSTALLFLAG_NONINTERACTIVE`: as SYSTEM a dialog nobody sees would
      hold the rollback, so it fails instead; TEMP/TMP on the admin-only
      `C:\ProgramData\dasio\tmp` meanwhile).
    - After pnputil it polls up to 60 s until the pinned version runs and
      every NIC is up again (if it was) with every binding it had, and the
      address is back: the restarted adapter's bindings return a moment
      after its driver. A read that fails while an adapter restarts is that
      poll's miss, and the wait goes on. Then it judges; pnputil's exit
      code is logged.
    - After the baseline step's `apply` the Dante NIC restarts
      (`Restart-NetAdapter` on `nic_guid`'s adapter: the driver change
      reset its settings, the apply's values take effect only after a
      restart, songs-snv 18.12.2026), then the same wait and judgement,
      the pinned version included (a dead-man that rolled the driver back
      meanwhile is a miss).
    - Any miss (pnputil's exit, another version, a NIC gone or down, a
      lost binding, the address, an error reading them) rolls back by
      itself, each NIC on its own (its INF read up to 5 times, 2 s apart;
      a NIC still unread or read empty is named and the next one rolled
      back). A NIC on another INF is forced back onto its recorded one
      only when every present device with its hardware ID was recorded on
      that same INF (the force moves every device with the ID; compatible
      IDs are counted too, to be safe) and the NIC itself is among them.
      The force installs from the package's driver store copy
      (`Get-WindowsDriver -Online` `OriginalFileName`, `-All` for an
      inbox INF; of several copies the one equal to the published INF):
      `%windir%\INF\oemNN.inf` is the published INF without the package's
      files. That force has not run on a device yet (CI's hardware ID
      matches none, so newdev never reads the INF): proved by hand on
      songs-snv 18.12.2026, NetAdapterCx and back from the store copies,
      err=0, bindings and addresses kept (dasio#298). When it cannot force,
      `pnputil /delete-driver <new oem> /uninstall /force` runs only when
      the install staged that package and no recorded NIC ran it before
      (it strips every device running it); an exit other than 0 or 3010
      is named as still in the store. Else no automatic step: the
      throw says `not rolled back automatically: <why>; the dead-man rolls
      back`.
      At the end, a package the install staged (not among the store's
      published names read before pnputil) leaves the store: the one a
      force replaced and, also with no NIC moved (pnputil exit 259 or a
      failure, a lost binding or address), every package of the install's
      own INF file name (a package of another INF that Windows staged
      meanwhile stays; install.log names what the match found, `none`
      included, and CI reads the match on the runner's real third-party
      packages), with
      `pnputil /delete-driver <new oem>` (no `/uninstall`; pnputil
      refuses while a device runs it, a refusal is named as not rolled
      back; 3010 counts as done): Windows ranks it higher, so a rescan or reboot would bring it
      back. It waits up to 60 s for the PC
      as it was, and the throw names the misses, what was rolled back,
      what was not, and whether the PC is `back as before`. The instance
      is never touched then (the step is before its stop). The force by
      hand (the swap recipe, a proof under a dead-man): dot-source the
      guard, `Initialize-NicRollback <admin-only folder>`, then
      `Invoke-NicForce <hardware ID> <published INF>` (`Resolve-NicInf`
      alone reads the store copy).
    - CI cannot run it on a real NIC (the runner's NIC carries the job, and
      `-TestClock` skips the step): `ci-service-test.ps1` dot-sources the
      bundle's own guard and runs its reads on the runner's NIC (the INF
      against its class key's `InfPath`), each miss on a changed copy of
      the snapshot, the force's two refusals (a device not recorded, one
      recorded on another INF) on its own NIC, the store's published
      names, the rollback on an unchanged runner, and the forced install
      from its NIC's driver store copy with a hardware ID no device has
      (`ERROR_NO_SUCH_DEVINST`; no INF moved, the store's packages the
      same). The runner (18.12.2026) has two netvsc NICs with the same first
      hardware ID, both recorded on `wnetvsc.inf`, so the force's gate
      passes there and both refusals are read as exact texts. `Restart-NetAdapter` is
      not run there.
    Run `-NicDriver` inside a dead-man whenever the PC's remote path runs
    on a NIC the driver's INF matches (`pc-operations.md`): the guard does
    not cover install.ps1 itself dying midway. The dead-man covers the
    whole install, not a fixed sum of the step's waits (the apply can run
    `[[absent]]` uninstallers, up to 10 min each): write `keep` only after
    `install.done` and a read through the LAN, with a window of at least
    15 min, so it never rolls back while the guard still waits.
  - **The swap recipe** (songs-snv 18.12.2026, dasio#296): Windows keeps a
    driver it ranks higher than the pinned one (there `rt68cx21x64`
    1168.21), so `pnputil /add-driver /install` leaves the NIC on it and
    install.ps1's read-back refuses. One detached dead-man script run as
    SYSTEM: `pnputil /add-driver <the package's inf>` (it is published as
    `oemNN.inf`), then newdev.dll `UpdateDriverForPlugAndPlayDevicesW(<the
    NIC's hardware ID>, <that inf>, INSTALLFLAG_FORCE)`; rollback (no
    `keep` file, and from a boot trigger too): force the old oem inf the
    same way (from its driver store copy, `Invoke-NicForce`), else
    `pnputil /delete-driver <new oem> /uninstall /force`.
    Write `keep` only after an MCP read through the LAN works. The swap
    resets the NIC's advanced settings: the device then refuses to start
    (must-have items) until `pc-profile apply` (as SYSTEM) and a NIC
    restart (`install.ps1 -NicDriver` does both itself).
- **`apply` never writes a driver's own values** (dasio#26, 0.1.190): in a driver's class key (`{nic_class}` or a
  literal `HKLM\SYSTEM\CurrentControlSet\Control\Class\...`), `DriverVersion`, `ProviderName`, `DriverDate`,
  `DriverDateData`, `DriverDesc`, `InfPath`, `InfSection`, `InfSectionExt`, `MatchingDeviceId` and `ComponentId` are
  only checked, whatever the entry says (`pc_profile::DRIVER_OWNED`); the same name under another key is an ordinary
  value. FOH 28.11.2026: a site `[[registry]] DriverVersion = "10.79.20.1003"` without
  `check_only` made the install's apply write the old version back into the class key right after the
  10.79.50 install, and the `[[nic_driver]]` check read 10.79.20 while the device ran 10.79.50
  (`DEVPKEY_Device_DriverVersion`). Pin a driver only with `[[nic_driver]]`.
- **A value in SYSTEM's own hive** (dasio#191, 0.1.137+): `[[registry]]`
  takes `HKU\S-1-5-18\...` besides `HKLM\...`. dasio runs as SYSTEM, so
  that hive is the HKCU of dasio's process, where an ASIO driver dasio
  loads keeps its per-user settings (dsg's SoundGrid ASIO buffer, #190).
  Anything else under `HKU\` (another user's hive, loaded only while that
  user is logged on; `HKU\.DEFAULT`, a lowercase SID) is a problem of its
  entry, never a refused profile (that would stop the device). An older
  dasio reports such an entry as one problem too ("only HKLM\ keys").
- **A device the PC does not need is a `[[device]]` entry** (dasio#181,
  0.1.134+; an older dasio refuses the whole profile): `instance_id` (Device
  Manager's "Device instance path", site data), `name`, `why`, `absent_ok`.
  Fine only when the device is off now (problem 22) AND at every boot
  (CONFIGFLAG_DISABLED), or unplugged with the flag; else a WARN naming the
  state (`on`, `off until the next boot`, `not connected, on when
  connected`). `apply` runs `CM_Disable_DevNode(PERSIST)` and sets the flag
  (a vetoed stop is a FAILED line).
  - **A firmware TPM can stop every CPU** (mbc's AMD fTPM, dasio#24): all
    senders lost packets in the same instant at the same second of an hour,
    and a trace showed a TPM command at the pause. That Windows sends one
    every hour is read from those times. Losses in that minute: 9 on
    22.12.2026, 4 on 23.12. with the card's bigger receive buffers
    (`PendingReceives` 64), none in the 24 h with the TPM off as well (a
    `[[device]]` entry; Windows refuses to stop it while it runs, so it counts
    from the next boot). Test a PC before switching it off: ask the TPM for
    random numbers and watch two CPUs for a common pause at a fixed time after
    the command. FOH's fTPM has none and stays on. Off only without BitLocker,
    PIN or a key in it.
  - **The guard** (`device::judge`, one judge for check and plan): an entry
    that would be disabled (on, off only until the boot, unplugged without
    the flag, or unreadable) is refused, never planned, when disabling it
    can cut a network path: the Dante NIC or a device it hangs on (its
    `CM_Get_Parent` chain); any PRESENT Net-class device
    (`CM_Get_Device_ID_List` class + present filter, whatever its address
    or link: the remote path, a Realtek VLAN adapter (layout A's Dante
    leg), a VF under a synthetic adapter, a Wintun adapter, KDNIC too), a
    device in its parent
    chain or below it; a device whose removal stops one (its
    `DEVPKEY_Device_Children` and `DEVPKEY_Device_RemovalRelations`, each
    read whole in one `CM_Get_DevNode_PropertyW` call, followed down as
    Windows removes them, at most `MAX_REACH` 4096 devices).
  - A device with no children or no removal relations answers
    CR_NO_SUCH_VALUE (CONFIGRET 37), not an empty list: read as none
    (runner 19.11.2026; before that fix every entry read as unread).
  - An entry already off is fine and never judged (dsg's KDNIC and Wi-Fi):
    the Net list is read only for an entry that would be disabled. So a
    Net-class device that is on (mbc's KDNIC) is never disabled by `apply`,
    nor is a Bluetooth radio while its PAN/RFCOMM children (Net class) are
    there: disable such a device by hand once (Device Manager, no flag);
    it then reads `off until the next boot`, its Net children are gone, and
    `apply` sets the flag.
  - Not guarded: an unplugged device (both lists hold present devices only,
    so an unplugged adapter, a spare USB NIC, is held off like any other
    device), a dependency outside the device tree, and the moment between
    `plan` and the disable (`disable()` does not judge again).
  - Fail closed: without the NIC's chain nothing is checked or disabled; an
    unread Net list, parents or relations leave the entry alone, its line
    ending `; not disabled: <what was not read>`.
  - `instance_id` holds PnP's charset only (printable ASCII, no space, no
    comma), so the guard's ASCII case-blind compare is exact. A path outside
    it is a parse error: the whole profile is refused (like any parse error,
    the device does not start); a path copied from Device Manager never is.
  - Tests: the decision is portable (`tests/device_guard.rs`, a fake
    tree); the glue's reads are compared with `Get-PnpDevice` /
    `Get-PnpDeviceProperty` on the runner. A device-changing test needs
    `GITHUB_ACTIONS` and `RUNNER_ENVIRONMENT=github-hosted`; no test picks or
    counts `ROOT\KDNIC\0000` (one disables it while the others run).

  Never hold a device with a
  raw `Enum\...\ConfigFlags` `[[registry]]` entry (exact DWORD, clobbers
  other bits, only at boot): dsg's 16 move to `[[device]]` at its next
  deploy. Read a PC's devices with `Get-PnpDevice` (InstanceId, Status,
  Problem) before writing entries.
- **Never reserve the DAW's CPUs on a PC with 2 system CPUs** (mbc
  19.11.2026): ReservedCpuSets confines KERNEL threads too, unlike Lasso's
  catch-all (user processes only). mbc with 2-11 reserved ran its USB NIC's
  work on CPUs 0-1 only: CPU0 79 %, System 71 % of a CPU, kernel TX
  max_out 200, RX packets late and missing at stream-obs. Reverted to the
  baseline's dasio CPUs (2-3); keeping other processes off the DAW's CPUs
  is the keeper's job: the site profile's `others_affinity` (#185, below).
- **Reserved CPUs** (dasio#120): the baseline's `ReservedCpuSets`
  (`Session Manager\kernel`, `computed = "reserved_cpus"`, read at boot) keeps
  every thread off dasio's CPUs and the Dante NIC's own unless its process asks (CPU sets) or is
  pinned there (affinity wins over CPU sets): Defender's MsMpEng, which
  Lasso cannot pin, had run on dsg's pump CPU. At start the service takes
  its instance's CPUs as its default CPU sets (`cpu_sets`, a bridge also
  the reserved DAW CPUs) when all are reserved, else a WARN ("not
  reserved ... after a reboot") and only Lasso's affinity, as before. Not
  must-have. A site value overrides it (FOH's 2-31, the DAW's too: its NIC has a core
  of its own, so 0-1 carry Windows and the programs only; the check names a
  value without the NIC's core, dasio#333; dsg's bridge on 1-3
  needs its own `0e00000000000000`). Judge it after the reboot: the start's
  `reserved CPUs` INFO line, then `engine pump lost` by `cause=`. A site
  profile with `reserved_cpus` needs dasio 0.1.241+.
- **Must-have items** (`must = true`, dasio#128): the Dante NIC's timing
  settings (Realtek PCIe), LSO and EEE off on every Dante NIC that has the
  keyword (an absent keyword is fine, dasio#24), `testsigning` and the
  Dante NIC's driver (`[[nic_driver]] service`, dasio#298). A wrong or missing one: the device
  does not start / ends at the 10-min check (the SCM restarts it, the start
  names it again), `dasio pc-profile check|apply` exits 2 with a
  `MUST-HAVE` line, and `install.ps1` refuses before touching the instance.
  A site value for a must-have item stays must-have. A profile that does
  not load counts as must-have too (start refused, exit 2). The start
  checks the whole profile (test signing included); the bridge's 10-min
  in-process check skips `[[bcd]]`/`[[task]]` (no process started from the
  media process). A Dante NIC not found ends the device as well.
  `install.ps1` refuses a PC without a site profile naming the device's
  adapter as `nic_guid` (it prints the GUID to write).
- At rollout, a site entry for the NIC's interrupt affinity must use the
  `{nic_device}` key (or go): a literal `Enum\PCI\...` path (dsg's) is a
  second entry for the same value, and the two fight. FOH's profile gets
  `instances = 2` only with its second instance (above: master Live moves
  off 8-11 first, dasio#199).
- **Other devices' interrupts: `{device:service=X}` / `{device:class=X}`**
  (dasio#26, 0.1.198+; in a site file an older dasio reports each such
  entry as a problem, `only HKLM\ ... keys`). The key
  stands for the `Enum\<instance>\Device Parameters` key of EVERY present
  PCI device (`PCI\` instance path, `CM_Locate_DevNode` present) whose
  driver service / setup class (`CM_DRP_SERVICE` / `CM_DRP_CLASS`; the Enum
  key's `Class` value is not there on Server 2025) is X (case ignored); `pc_profile::device_keys::expand`
  turns the entry into one literal entry per device before the check and
  the plan, so a problem names the device's own key and `apply` prints
  `takes effect after a restart of that device (or a reboot)`. No such
  device: no entry, no problem. A site's literal `Enum\...` entry for the
  same key and name wins over a selector's expansion (0.1.202, dasio#26: FOH's
  site NVMe pins and the baseline's `service=stornvme` made apply and check
  disagree forever); better still, drop such a site copy. The device list unreadable: ONE non-must
  problem, its entries not read or planned. A malformed selector is a
  parse error. The baseline pins DevicePolicy 4 + AssignmentSetOverride
  `system_cpus` for `class=Display` (GPU), `service=HDAudBus` (the HD
  Audio controllers; their codecs are `HDAUDIO\`, not matched),
  `service=stornvme` (an NVMe on a vendor driver needs its own selector),
  and `card_cpus` for `class=MEDIA` (a PCI audio card, FOH's AIC128-D). Read at the driver's start: judge it after a reboot (FOH:
  shutdown + WoL). Never a selector matching the Dante NIC: its
  `{nic_device}` entries already hold it.
- **A one-leg PC: `single_nic = true`** (dasio#26, 0.1.201+; an older
  dasio refuses the whole profile). dstack's two-networks standard §6
  item 1 (dstack#155, owner 7.12.2026: FOH and mbc stay one-leg on a pure
  Dante switch port, no LAN leg). A site-profile key, never the baseline
  (dsg runs two NICs). `pc_profile::single_nic::check`: one non-must
  problem `single NIC (...): also up: <name> (<description>), ...` naming
  every PHYSICAL adapter up other than `nic_guid` (physical = connector
  present and not a filter interface, hidden ones included: the set
  `Get-NetAdapter -Physical -IncludeHidden` lists; a vSwitch, tunnel or
  loopback up does not count), and one when
  the Dante NIC is not up or not there; an unreadable list or a profile
  without `nic_guid` is one line. Read (`GetIfTable2`,
  `pc_profile/windows/links.rs`) only when set. Check only: `apply` never
  enables or disables an adapter and `apply --plan` is the same with or
  without it (a runner test pins that). dstack's §6 item 5 (the mDNS cap)
  is in the baseline since 8fe371a; item 8 (live flows, late 0) is
  runtime, not the profile. FOH and mbc set it (owner 7.12.2026); add the
  key to a site profile only after that PC runs 0.1.201+.
- **The oldest graphics driver: `[[gpu_driver]]`** (dasio#296, 0.1.232+; an older dasio refuses a site profile naming
  it): `vendor` (PCI vendor ID, `1002` = AMD), `min_version`, `why`. Read only on a PC with two or more present PCI
  devices of class Display (a virtual display is no PCI device); each one of that vendor must run `min_version` or
  newer, read through its own `Driver` value; one that is disabled or on Microsoft Basic Display is
  counted but not judged. A WARN, never must-have; `apply` installs no driver. A site entry of the
  same vendor replaces the baseline's. Why and how to install: `pc-operations.md`, "The graphics driver".
- **The PC's networks** (dasio#298, 0.1.211+, `pc_profile::networks`): every
  check reads the Dante adapter of each enabled `dasio-N` service (its
  `ImagePath` and device.toml) and whether Dante is a network of its own:
  two networks = that adapter has a VLAN ID, or another Ethernet/Wi-Fi
  adapter holds an IPv4 default route (a VPN tunnel does not count); never
  a profile key. Warnings only, `apply` sets nothing.
  - dstack's own `dante-leg.ps1` beside dasio.exe decides the firewall:
    `-Mode check` on two networks, `-Mode mdns-cap-check` on one; each
    `ERROR` line is one finding. CI copies it into the bundle from cargo's
    checkout of the pinned dstack: never commit a copy, never type a rule
    here. The group's and the task's names are the two strings dasio
    repeats; `tests/dstack_scripts.rs` holds them to the pinned scripts.
    After a tag move that changes the rules, every two-network PC warns
    until dstack's script is run there again.
  - **A PC that loses its second network loses the group and the LAN
    self-heal task too** (dasio#325; the check names both since 1.0.16): the group's
    Block rules cut a one-network PC off from everything but Dante and TCP
    22, 8092 and 8898. dsg kept it from 27.11. to 21.12.2026. Repair:
    `dante-leg.ps1 -Mode uninstall`, then `-Mode mdns-cap -InterfaceAlias
    <adapter>`; `lan-selfheal.ps1 -Mode uninstall`. Only when the second
    network is gone for good: a LAN cable out can look the same.
  - **A gateway in the settings is no proof of a way out**: claim that a PC
    reaches the internet or another network only after a TCP connect and a
    DNS answer from that PC.
  - One PowerShell, below normal on the system CPUs, ended after 60 s. Not
    at the device's start (`Scan::Off`: no finding is must-have).
  - **The script never runs every 10 min beside audio**: its WMI work is in
    WmiPrvSE, which dasio's affinity and priority do not reach. The
    service's check (`--reuse-leg-report`) repeats the last report per
    mode, adapter and script from
    `C:\ProgramData\dasio\dante-leg-reports.json`: a clean one 24 h, any
    other 1 h (`networks/stored.rs`). A store that cannot be written = a
    finding, not a run. After a repair run `dasio pc-profile check` elevated:
    it runs the script now and the service takes its report over.
  - Read at every check: the firewall profiles, the group's presence, the
    VLAN route, the self-heal task's presence (its state is the report's).
  - Two networks also: the start's own route rule (`kernel_tx::route_of`:
    VLAN ID, NIC, `*PriorityVLANTag`) and the task `dstack LAN self-heal`
    in state Running.
  - A bridge checks in its media process and starts none (dasio#106): it
    reads the VLAN route, the profiles, the group's and the task's presence
    only (not the rules, the mDNS cap or the task's state). Its full answer is `dasio pc-profile check` by hand.
  - install.ps1 refuses a two-network PC without the group
    (`dasio pc-profile networks --ip <address>`, exit 2), nothing changed.
- `computed`, `must`, `instances` and placeholder affinities need dasio
  0.1.107+ on the PC: an older one refuses the whole profile.
- Tests: a site profile (`parse`/`load`) with a `{nic_class}`/`{nic_device}`
  key needs `nic_guid`, the baseline (`parse_with(.., false)`) does not. A
  test that reads install.ps1 or a source file as text replaces `\r\n`
  first: the Windows runner checks out CRLF. The Windows glue (exit codes,
  `layout`) is tested through the built exe in `tests/pc_profile_cli.rs`.
  A process check there reads the exe's own process (`dasio.exe`, running
  while it checks); the runner's integrity level is not pinned, so the
  integrity test asserts exactly one of medium / high holds. Inside
  `pc_profile/tests.rs`, `keep::X` is the TEST module `tests/keep.rs`, not
  `pc_profile::keep`: write `super::keep::X` there (a bare `keep::` broke
  every test build, #185).

- Every Windows, NIC, driver-parameter or Process Lasso change on a dasio
  PC goes into that PC's profile in the same step. A change that lives only
  on the PC is lost with the next Windows upgrade or reinstall.
- The profile is site data: it lives at `C:\ProgramData\dasio\pc-profile.toml`
  on the PC, never in the repo. The dev box keeps a copy of each PC's
  profile: `~/.config/dasio/foh-pc-profile.toml` and
  `~/.config/dasio/mbc-pc-profile.toml` (since 10.11.2026). Keep each copy
  the same as its PC's.
- A NIC advanced-property change restarts the adapter.
  - Set it from a detached script at a fixed UTC time. The remote shell
    can ride that NIC: mbc has no other one.
  - The script sets the keys with `-NoRestart`, restarts the adapter once,
    waits for the link and the address, then reads them back.
  - Tell the receivers about 30 s. On mbc, 10.11, the adapter was down 6 s
    and the address was back after 9 s, but a receiver whose flow request
    went unanswered retried only 18 s later. Its holes lasted 19 s.
- Check it: `dasio pc-profile check`. Preview and set what differs:
  `dasio pc-profile apply --plan`, then `dasio pc-profile apply`. The
  service checks it at start, again 30 s later, then every 10 min: each problem is a WARN line
  in the instance log, and dtray's line shows `PC profile: N problems`.
  The DAW kind checks again 30 s after its first check (`pc_profile::next_check_s`,
  `check_due`, `checks_after`, dasio#237): at start the first check can read the new
  instance before dasio's keeper set its affinity, so a WARN then an INFO that it is
  fixed is normal there. A try skipped while a check still runs is not counted and
  comes again after the same gap. The bridge kind's first check is already 60 s in
  (`PROFILE_FIRST`), so it stays on 10 min.
- `[[process]]` entries (affinity, priority class) are HELD by dasio's
  process keeper since 0.1.135 (dasio#185, owner 18.11.2026: what Process
  Lasso did, dasio does): `dasio pc-profile keep`, run as the SYSTEM task
  `dasio-pc-keep` at boot and every 5 min, one at a time (a task's
  restart-on-failure covers only a failed start, so the repetition brings a
  dead keeper back). install.ps1 copies dasio.exe as `dasio-keep.exe`:
  task off, the keeper ended through its stop file
  `C:\ProgramData\dasio\pc-keep.stop` (it exits within 2 s; killed only
  after 15 s: `Stop-ScheduledTask` left it running in CI), copy with a few
  tries, then in a `finally` the stop file removed, task on and started,
  refused when it does not run or ends at once; uninstall.ps1 removes it
  with the last instance the same way. Every 2 s it
  sets what differs on every running process of the entry's exe, through
  one handle per process (image name checked, so a reused pid is never
  touched), affinity first (a mask naming a CPU the PC lacks is refused)
  and the priority after it, each read back; below normal on the system CPUs,
  outside the media process. A process something sets back 5 times in
  10 min rests until they are over, with one line (dasio#356).
  Log: `C:\ProgramData\dasio\pc-keep.log` (1 MB, then `.log.1`).
  `integrity` stays check-only.
- The keeper also holds Lasso's other per-process settings (dasio#185,
  0.1.138+; an older dasio refuses the whole profile): `io_priority`
  (very low | low | normal | high, ntdll ProcessIoPriority),
  `memory_priority` (very low | low | medium | below normal | normal),
  `gpu_priority` (idle | below normal | normal | above normal | high |
  realtime, D3DKMT; gdi32 is loaded only for an entry naming it, never in
  a media process) and `priority_boost = false` (Lasso's
  `ThreadPriorityBoosts=<exe>;0`). Each is set only when read and
  different, then read back; an unreadable one is the check's problem, not
  a set. Lasso's numbers: IO 0-3 = the names in order, memory 1-5, GPU 0-5.
- **An app that plays through an instance goes on the DAW's CPUs by itself**
  (dasio#296, 0.1.233+, `keep::app_wanted`): the keeper asks each
  instance's directory for the app's process id (`shm::host_pid`) and gives
  it `{daw}` while it runs on EVERY CPU or on `others_affinity`'s (the
  catch-all pins an app before it attaches, and one started from a pinned
  desktop is born there). No entry needed for it; one that names an
  affinity wins, an app on any other mask is left alone, and so is one on a
  PC whose DAW part is under half of its CPUs (4 CPUs) or with more than one
  processor group. The check has no line for it: read `pc-keep.log` (`it
  plays through instance N`). Found on the songs PC: Resolume without an entry ran its audio
  thread on the system CPUs under the NIC's interrupts and on dasio's own:
  its longest callback was 2.9-4.1 ms a minute against 1.6 ms on 4-11 with
  remote shells running in both (block 64 at 96 kHz), and 98 late blocks in
  3 min against 3 in 2 min; with no remote shell 1.1 ms and 0 late. Judge
  such a PC by its `counters-<date>.csv` minutes without a remote command.
  - **Resolume is back on every CPU at each new NDI receiver** of one of its
    outputs (songs PC, 24.12.2026, dasio#356; read from the times, not from a
    trace). The keeper sets it back within 2 s, at most 5 times in 10 min,
    then rests until those 10 min are over (`Fights::rests`). Up to 1.0.3 it
    gave the process up until its next start: 0.38 lost blocks a minute
    against 0.11 while held.
- **An app on an instance never stays in the realtime class** (dasio#351,
  1.0.7+, `keep::app_class`): `dasio-keep` puts it back to high within 2 s
  (log: `priority realtime -> high (it plays through instance N)`), counted
  apart from the changes of its CPUs, and the check names one that runs
  elevated (`app <exe> on instance N, integrity`). An app that asks again and
  again is taken out every time; after five times in 10 min only the log line
  rests. Not for an app whose entry
  names a `priority` (band Live on FOH wants realtime).
  - Why: Windows' MIDI library (`wdmaud2.drv`) asks for high and then
    realtime for the whole program wherever MMCSS is off, so on every PC of
    ours; only an elevated program gets realtime. The Resolume that ran when
    the songs PC hung on 25.12.2026 had it: started from a remote elevated
    shell, its threads went before all of Windows on 8 of 12 CPUs.
  - So start a DAW or Resolume as a user does: `explorer.exe "<shortcut>"`.
  - The class alone is not the hang: on 17.12.2026 it hung with Resolume at
    high.
- **The sound thread of an app on an instance goes before the app's other
  threads** (dasio#296, 0.1.234+, `keep::sound_held`, `windows/sound.rs`):
  the thread the driver names `dasio` gets base priority 24 while it runs at
  15 (time critical outside the realtime class). Not for an app whose entry
  names a `priority`: band Live in the realtime class has its thread at 31,
  and mbc's Live, `high` in its entry, keeps it at 15 without harm (block
  256; 18.12.2026: `wake_max_us` 159 in the median minute, 355 at p99). The
  keeper finds it by the instance's `host_pid` and the thread's name, so an
  app that starts its sound again is raised within 2 s; a change counts
  toward a fight per thread. Log: `sound thread <tid> priority 15 -> 24`.
  - Why: MMCSS is off here (dasio#1), and a HIGH app's busy threads are
    boosted to 15 as well. At a song change Resolume's ten clip-decoding
    threads filled CPUs 4-11 and its sound thread, made ready on time by the
    engine, waited 0.7-4.5 ms for a CPU, 14 times in 45 ms. Seven song
    changes a minute with BlinderKitten running, the thread's priority
    changed every minute: at 15 118 and 131 missed blocks a minute, at 24 no
    burst started in three minutes.
  - Alternate the settings minute by minute in such a comparison: one minute
    each gave 133 once and 5 another time for the same setting. A burst that
    began just before the change is counted in the next minute, so read the
    `a burst starts` lines, not only the counters.
  - Seen in a kernel trace as: the thread is readied at once (R row) but
    switched in much later (C row), and every CPU it may use runs a thread
    of the same priority. BlinderKitten's CPUs made no difference.
- **The keeper's catch-all** (dasio#185, Lasso's `*,0,0-1` on mbc; needs
  dasio 0.1.141+, an older dasio refuses the whole profile): the site
  profile's top-level `others_affinity = "{system}"` (a hex mask or a
  layout placeholder, as a process `affinity`; parse refuses anything else
  and `0x0`, a placeholder the layout cannot fill refuses the load). Every
  2 s the keeper sets it on every running process that runs on EVERY CPU
  (one on another mask set its own, Lasso's
  DoNotAdjustAffinityIfCustomized, or the keeper set it), affinity only,
  read back, one log line per process (`... (others_affinity)`), inside
  the fight limit; one it cannot open: one `could not keep` line (per
  process id: a protected service started again logs again). Never taken
  (`keep::catch_all_takes`): an exe ANY `[[process]]` entry names (a
  check-only one too), the keeper itself, every dasio exe (`dasio.exe`,
  `dasio-*`), a name without `.exe` (System, Idle, Registry, Memory
  Compression, Secure System, vmmem) and the session-0 core
  `keep::NEVER` (smss, csrss, wininit, services, lsass, winlogon; their
  children are taken; widened only in code). The kernel's threads are
  never touched (that is why it is not `ReservedCpuSets`).
  - A child inherits its parent's mask, as under Lasso: a DAW started from
    a pinned explorer or task begins on the catch-all's CPUs. Only an
    entry's `affinity` moves it (at its start since 1.0.9, before that within
    one pass), or, since 0.1.233, its
    playing through an instance (the rule above); a DAW on another card needs
    an affinity entry (`{daw}`), never only the baseline's integrity one;
    what it started before the move,
    and every child of an entry's process (mbc's Ableton Index on Live's
    4-11), keeps that mask: name such a child in an entry to move it
    (FOH: crashpad_handler, max helper).
  - **Live counts its CPUs once, 1 to 2 s after its start** (dasio#24): it
    makes `2 x (CPUs - 1)` threads named `AudioCalc` by the mask it has
    then, and keeps them. Moved after that, mbc's Live ran on 2 threads
    instead of 14 (0.30 of its blocks over the period instead of 0.10), and
    FOH's would have 62 instead of 30. Its log's "CPU Count For Real-Time
    Threads" is the mask at its first moment, not the number it uses: count
    the named threads (a kernel trace, or GetThreadDescription). A Live
    whose blocks got slower at a restart: look here first.
  - A changed value reaches a process at its next start.
  - The keeper's start line says what it holds, or why not (a mask naming
    CPUs the PC lacks, the PC's CPUs unreadable).
  - The check shows at most ONE problem, `others_affinity: not held:
    a.exe, b.exe ... on every CPU`: processes it takes still on every CPU,
    older than 10 s, distinct exe names (5 named), read with the checking
    process's rights (the service's check runs as SYSTEM like the keeper;
    an admin shell counts fewer). A bridge's in-process check leaves it
    out (it opens every process): `dasio pc-profile check` shows it.
  - The runner test passes over its own two processes only
    (`windows::keep::pass_over`): a whole-list pass pins the runner.
  - Rollout on a PC: dasio 0.1.141+ there first (an older one refuses the
    profile and the device does not start), then the key; read the
    keeper's pass, Live's mask after a start and the late RX before and
    after.
- Removing Lasso (dsg 18.11, FOH 19.11.2026): its uninstaller DELETES its
  Bitsum Highest Performance plan and makes another plan active (dsg: High
  performance, FOH: Balanced). Before the removal copy the active plan
  (`powercfg /duplicatescheme <bitsum> <new guid>`, compare `powercfg
  /query` of both), set the copy active, pin the profile's
  `ActivePowerScheme` to it; after the removal set it active again and
  read `powercfg /getactivescheme`. `apply` prints FAILED ("ProcessLasso.exe
  is still there", uninstaller exit 0) while the uninstaller finishes in
  the background: check again a minute later.
  On a Modern Standby laptop (mbc 19.11.2026) the uninstaller deleted
  EVERY plan but Balanced, the copy too, and CLEARED `ReservedCpuSets`:
  `powercfg /export` Lasso's plan first, `/import` it under a NEW GUID
  after (the deleted copy's GUID is refused), pin that, and set reserved
  CPUs only after Lasso is gone (a second `apply`).
- A player's own PC (alex-nb, dasio#234, 25.11.2026) comes with its own
  Lasso rules: `AutomaticGamingModeProcessPaths=ableton live 12 suite.exe`
  with `GamingChangePowerPlan=true` switched the plan to Balanced at every
  Live start (System log: ProcessGovernor `reset policy scheme`), and
  `DefaultAffinitiesEx=ableton live 12 suite.exe,0,2-11` ran Live on
  dasio's CPUs. The baseline has no entry for those lists: read every
  `Default*` and `*ProcessPaths` line before the install, give Live a
  `[[process]]` entry (DAW CPUs), then remove Lasso. Its GUI rewrites
  prolasso.ini as UTF-16 at start and drops keys it does not know (181 ->
  161 lines); its uninstaller cleared `ReservedCpuSets` there too (a second
  `apply`, a reboot to take it).
- A new PC's other two pieces (alex-nb, 25.11.2026): `install.ps1` sets
  dtray's autostart (HKLM Run) but does not start it, so start it once
  for the logged-on user (`explorer.exe "C:\Program Files\dasio\dtray.exe"`).
  An old DanteSync (`C:\Program Files\DanteSync`, service `dantesync`;
  alex-nb had 1.18.0) is replaced by dsync through dsync's own
  `install.ps1`, read and pinned to a commit (raw URL + sha256). It removes
  the legacy service and folder and Dante Time Sync's leftovers, keeps the
  data dir, and installs Npcap only when it is missing (the NIC untouched).
  Read dsync's `[PTP] LOCK` and dasio's `media clock out of holdover` after.
- A Realtek USB Dante NIC (dasio#237, alex-nb 25.11.2026): the baseline
  holds `*FlowControl` 0 on every Dante NIC (must-have: a PAUSE stops the
  whole send queue) and the USB driver's `EnableExtraPowerSaving` 0,
  `PendingTransmits` 8, `TransmitBufferLen` 64 (dstack#465's standard;
  since dasio#278 scoped to the USB drivers' services and generated from
  the standard, so a PCIe NIC is untouched; absent is a WARN, `apply`
  writes it). A driver install RESETS the
  advanced values (alex-nb's 1153.22: EEE, Green, power saving, URBs and
  buffers back to the driver's defaults): run `apply` after it and restart
  the NIC (dead-man), until the check's "written, NIC not restarted" line is
  gone.
- A written `ReservedCpuSets` is not a reserved CPU until Windows boots:
  the check names it (dasio#237, `pc_profile/reserved.rs`): `dasio's
  reserved CPUs (ReservedCpuSets): written (0x..) but Windows reserves 0x..
  now: it reads the value at boot, so a reboot is pending`. It reads the
  `Allocated` CPU sets, as the service's start does. alex-nb ran 4 h after
  `apply` with nothing reserved and its TX thread oversleeping 5-10 ms.
- Its clock: an RTL8153 (alex-nb, drivers 1153.13 and 1153.22) holds
  sparse inbound frames ~1 ms at the driver's default, so with PTP as its
  only inbound traffic the PC's clock settled ~1 ms behind the network and
  its packets arrived that much late (1.3 ms instead of 0.3 at the in-ear
  mixer). `EnableRxAggregation` 0 ends it (dstack issue 498, NIC standard
  16, in the baseline since dasio 1.0.1): a hidden value the driver reads
  at the card's start, as a string like a DWORD (both measured
  24.12.2026). A driver install removes it: run `apply`, restart the card.
  A silent RX flow, the remedy before, is not needed with it. Without it
  the RX arrival mean reads ~0.00 ms against 0.2-0.3 ms on mbc and FOH.
- Before a PC's Lasso goes: Lasso's `DefaultPriorities` for exes without
  a `[[process]]` entry (FOH: dsend, dlisten above normal, cg below
  normal, dvs_service high) and its I/O, GPU and memory priorities become
  `[[process]]` entries; its catch-all `*` affinity becomes
  `others_affinity` where `ReservedCpuSets` does not cover the DAW CPUs
  (mbc: `{system}`; never reserve the DAW's CPUs there, above). dsg needs
  none of that (ReservedCpuSets 1-3, its only priority rule is
  SGDawNodeService).
  Then the site profile names `no_ini = ['C:\ProgramData\ProcessLasso\config\prolasso.ini']`
  (0.1.135+; an older dasio refuses the whole profile): every `[[ini]]`
  entry for that file, the baseline's 150 and the site's, is left out.
  While a PC still runs Lasso, both set the same values from the profile.
- `[[process]]` also takes `integrity = "low"|"medium"|"high"|"system"`
  (dasio#128, 0.1.126+): the token's level (`OpenProcessToken` +
  `TokenIntegrityLevel`, a limited query handle is enough). Checked only,
  a running process is never de-elevated; an unreadable token is a
  problem. The baseline holds both Lives (`Ableton Live 12 Suite.exe`,
  `AbletonLiveMaster.exe`) at `medium`. A site `[[process]]` for the
  same exe takes over only the fields it sets: FOH's and mbc's affinity
  entries keep the baseline's integrity, each with its own `why`; a
  site turns a baseline field off only by naming another value.
- `[[disk]]` entries (`drive = "C:"`, `min_free_gb = N`) are a floor of
  free space: below it, the check reports a problem. Checked only, never
  applied. Add one to a PC's profile only after that PC runs a dasio that
  knows `[[disk]]` (0.1.15+): an older one refuses the whole profile and
  its checks go off.
- A `[[registry]]` entry with `absent_ok = true` accepts an absent value:
  use it for the `Start` of a service that may be uninstalled. Any other
  value is still a problem, and `apply` creates nothing for an absent one.
  Add it to a PC's profile only after that PC runs a dasio that knows it
  (0.1.46+): an older one refuses the whole profile. FOH's
  `GigabyteUpdateService` has been gone since the 10.11.2026 reboot.
- `[[bcd]]` entries (`name = "disabledynamictick"`, `value = "Yes"`) check
  one setting of the running boot entry (`bcdedit /enum {current}`, name
  and value without case). Checked only, never applied: a BCD change takes
  a reboot. Add one to a PC's profile only after that PC runs a dasio that
  knows `[[bcd]]` (0.1.54+): an older one refuses the whole profile.
- `[[task]]` entries (`name = '\fleetbackup-main'`, `enabled = true`,
  `triggers = ["daily 04:00"]`) check one Task Scheduler task. A task's
  triggers read as short lines: `daily HH:MM`, `every Nd HH:MM`,
  `weekly HH:MM`, `time HH:MM`, `boot`, `logon`, with ` every PT2H` for a
  repeat and ` (off)` for a disabled trigger. `absent_ok = true` accepts an
  uninstalled task. Checked only, never applied: the task belongs to its
  tool. Add one to a PC's profile only after that PC runs a dasio that
  knows `[[task]]` (0.1.61+): an older one refuses the whole profile.

## After a reboot

- The service's first check runs about a minute before Process Lasso
  starts. Its power plan and process affinity findings at boot are Lasso's
  pending work, not drift. Judge the second check, 10 min later: it logs
  "fixed" for them.
- A board's firmware can re-install a vendor service at every boot through
  WPBT: the exe in `System32` is rewritten at boot and its `Start` goes back
  to 2, with no SCM 7040 event. Disabling the service does not hold.
  `HKLM\SYSTEM\CurrentControlSet\Control\Session Manager`
  `DisableWpbtExecution` = 1 (DWORD) stops it from the next boot on. The
  profile holds it next to the service's `Start`. Seen on FOH, 9.11.2026
  (dasio#1).
- Windows (WaaSMedic) sets UsoSvc, the Update Orchestrator, back to
  automatic at boot (FOH 8.11 + 15.11.2026, SCM 7040; not seen yet on the
  LTSC 24H2 boxes). The service holds it itself (dasio#158,
  `pc_profile::hold`, 0.1.119+): right before each profile check (the
  first after start, then every 10 min, on the helper CPUs at the thread's
  lowest priority) it sets the start type back to disabled through the SCM
  and stops it (waiting out a start in progress), in process, with a WARN
  `UsoSvc held off (dasio#158): ...`; a reset after a check waits for the
  next one (up to 10 min). No task is installed for it. FOH's hand-made
  `\dasio-usosvc-off` goes only after the dsg reboot proof on #158.
  Another service Windows resets by itself goes on `hold::HELD` (only
  through a reviewed code change, never from a profile) with the same
  `Start` in the baseline (a test keeps them equal). Held since 0.1.130:
  DoSvc (Delivery Optimization) at 4 too: on FOH 18.11.2026 05:03 CET an
  SPP start was followed by UsoSvc set to automatic and DoSvc's `Start`
  4 -> 3 by a direct registry write (no SCM 7040, so look at the profile
  check's drift line, not only 7040) (dasio#26). DoSvc is a protected
  service (`sc qprotection DoSvc`: WINDOWS LIGHT): the SCM refuses its
  start type even to SYSTEM ("Access is denied. (os error 5)", dsg 0.1.130),
  so the hold writes a refused start type to the service's registry
  `Start` (0.1.131, `hold::registry_fallback`); a protected service may
  also refuse the stop. Prove a held service on dsg first: set its `Start`
  by hand, wait for the next check (10 min) and read the "held off" line
  before deploying to FOH or mbc. install.ps1's `gpupdate /force` (for
  the QoS policies) removes Defender's `DisableAntiSpyware` policy value on
  mbc (24H2, a Local GPO Registry.pol with QoS entries): the install applies
  the profile again after it (0.1.132, dasio#24) and refuses on exit 2;
  a drift seen only in the service's first check after an install points
  at that refresh. Since 0.1.152 the baseline's `DisableAntiSpyware`
  accepts an absent value (`absent_ok`): a Group Policy refresh at boot
  removes it too, and current Defender ignores it (real-time protection
  stays off through `Real-Time Protection\DisableRealtimeMonitoring`; dsg
  19.11, no Defender state event while it was absent, dasio#120). Windows Update still
  works: dasio's update runs (`wu.ps1`, dasio#109) use the Windows Update
  Agent API through `wuauserv` (manual start), not UsoSvc (mbc 13.11: 5
  updates installed with UsoSvc disabled and stopped). Never hold
  `wuauserv`.
- Process Lasso can migrate its ini at start: the `Version` key changes and
  new default keys appear. Diff the ini against the newest backup dasio
  made before a Lasso change (`prolasso.ini.bak-*` / `prolasso.ini.before-*`
  next to the ini). Every rule line unchanged: move the profile's expected
  `Version`. A rule line changed: restore it first (or, when the change is
  wanted, update the profile's entry for it in the same step), then move
  `Version`.
- The two Abletons on FOH (band and master) never start on their own after
  a reboot. The dasio session starts both itself; the launch commands are in
  its local memory (`foh-reboot-ableton-start`), not in the repo. It starts them
  NOT elevated (through explorer.exe, never a direct start from the elevated
  remote shell): an elevated Live blocks fohmixer's hub from its windows
  (17.11.2026; the profile reports it as `process ... integrity: high`).
  Then it
  checks that the band Ableton is attached to its dasio instance
  (`attached=1` in the instance log) and that Lasso's affinities hold.

## CPU sets on a PC with a timer-waiting device (mbc)

- mbc's dasio runs `timing = "normal"`: no spin, timers for the whole wait.
  On 14.11.2026, `pump_cpu = 2` and `rx_cpu = 3` inside a Lasso set of
  CPUs 2-3 made its pump wake ~31 ms late about 300 times an hour. Each
  late wake re-bootstrapped the engine and dropped ~12 blocks
  (`cause=late`, `missed=12`). Removing the two keys, so the threads float
  on the process's CPUs, brought it to 0 in 30 min (dasio#24).
- So on such a PC, give the process its CPUs with Lasso and pin no thread.
  FOH's thread pins (pump/rx/io) belong to its spinning real-time profile.
- After any CPU change, count `engine pump lost` lines per hour by
  `cause=` before and after, not only network loss.

## The full fold and what must not exist (dasio#128, owner 16.11.2026)

- The baseline holds EVERY non-site key of FOH's and mbc's profiles, not
  a hand-picked subset (it had 72 entries while FOH's file had 235; dsg,
  set up from it, still ran Defender, Edge's updater and 216 tasks).
  `pc_profile/tests/fold-keys.txt` lists those keys with generic names; a
  test fails when the baseline misses one. A new proven key on any PC: the
  baseline AND the fixture, in the same step. Site only (stays in a PC's
  file): the active plan's GUID, `dasio-N` ImagePath/Start, the adapter's
  subnet, a literal `Enum\PCI` path, CPU masks the layout gives, Lasso
  rules naming site exes (DefaultPriorities, DefaultAffinitiesEx, ...),
  Lasso's `Version`/`DefaultsLevel`, other tools' tasks, the disk floor.
  The classification table is on dasio#128 (16.11.2026).
  Committing baseline `[[ini]]` lines trips the secret-staging hook
  (`key = '...'` reads as a credential): it is a Lasso key name, commit
  with `# airuleset:secret-ok Process Lasso ini key names`.
- Defender: Windows will not uninstall it, so the baseline holds FOH's
  whole policy set off (`Policies\Microsoft\Windows Defender`); its
  `WinDefend` Start 4 is `check_only` (Windows 11's self-protection
  refuses the write, mbc 10.11), so it stays a WARN there until set by
  hand with Tamper Protection off.
- An unreadable ini file (no Process Lasso) is ONE problem naming how many
  keys it holds, not one per key; `apply` plans one write for it.
- `[[absent]]` entries name something that must not exist: exactly one of
  `exe = '<full path>'` (with `uninstall = ['<uninstaller>', args...]`,
  one `\*\` folder allowed: the newest version folder is run),
  `service = '<name>'` (only `pc_profile::absent::DELETABLE_SERVICES`:
  `sc stop` + `sc delete`; widen the list in code, under review, never in
  a profile), `task = '\<path>'` (a trailing `*` matches the rest of a
  name in that folder: Edge's task names end in a GUID). The check reports
  each one found (WARN + tray count, every 10 min, so a Windows upgrade
  bringing it back shows); `apply` removes exactly what was found and
  prints each removal; what an earlier removal already took with it
  (EdgeUpdate's uninstaller removes its services and tasks) is fine; an
  exe still there after its uninstaller, or an uninstaller still running
  after 10 min (killed), is a FAILED line. Tasks are read from
  `System32\Tasks` (no process), so the bridge's in-process check covers
  absences too. A site profile with `[[absent]]` needs the first dasio
  after 0.1.113 (the one shipping it): an older one refuses the whole
  profile.
- The baseline removes Edge (`setup.exe --uninstall --msedge
  --system-level --verbose-logging --log-file=... --force-uninstall`),
  EdgeUpdate (`/uninstall`), its services edgeupdate / edgeupdatem / MicrosoftEdgeElevationService and
  its two task families and `\MicrosoftEdgeUpdateBrowserReplacementTask`
  (Edge's MSI install adds it, dsg 17.11.2026). EdgeUpdate's `/uninstall`
  exits 0 but keeps
  itself while WebView2 (`EdgeWebView`, which stays, owner 16.11) is
  installed (dsg + mbc 16.11), so its entry names a fallback (0.1.117+):
  `remove_dir` (the exe's own folder, only one on
  `pc_profile::absent::REMOVABLE_DIRS`, a parse error otherwise; widen it
  in code, under review) and `stop_processes` (exe file names, stopped
  only while their image is inside that folder). When the exe stays after
  the uninstaller, `apply` prints a `fallback for ...` line, stops each
  named process (`fallback: stopped|left ...`), deletes the folder
  (`fallback: deleted ...`) and looks again; the exe still there is a
  FAILED line. Its tasks and services go by their own entries, which run
  after it.
- Edge's setup refuses `--uninstall --force-uninstall` on Windows 10 LTSC
  (FOH 17.11.2026, EdgeUpdate's log: "Edge not uninstallable per regional
  policy", though FOH's device region is SK and
  `IntegratedServicesRegionPolicySet.json` lists SK: the EEA uninstall is
  Windows 11's). So Edge's entry names `before_uninstall =
  ['HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdateDev\AllowUninstall']`
  (0.1.124+): `apply` writes it (REG_SZ "", the value the known removers
  write) right before the uninstaller, only while the exe is there,
  printing `before the uninstaller of ...: set ...`. Only a value on
  `pc_profile::absent::PRE_UNINSTALL_WRITES` (key, name and data in code;
  widen it under review, a parse error otherwise). The value stays after.
  Even so setup refused on FOH ("Not a Windows caller", `Uninstall was
  blocked for this product: 532`): its `edge_install_util` allows the
  uninstall only when setup's PARENT process is `dllhost.exe` in Windows'
  own folder (log: `Parent process: ...`, `Uninstall allowed: Windows
  caller`). So the entry names `windows_caller = true` (0.1.125+, exe
  only): `apply` copies `%SystemRoot%\System32\cmd.exe` to
  `%SystemRoot%\SystemTemp\dllhost.exe` (another file there is refused,
  never overwritten; a byte-equal copy a killed apply left is replaced),
  runs `dllhost.exe /d /v:off /c ""<setup>" <args>"`
  (`pc_profile::absent::caller_command`; an uninstaller or argument holding
  `" & | < > ^ % !`, a newline, or an empty or spaced argument is a parse
  error), deletes the copy (also after a failed run; past 10 min the
  caller's tree is ended with `taskkill /T /F`) and looks again. The glue is
  `pc_profile/windows/exe.rs`
  (FOH 17.11.2026: Edge 156 removed, exit 20, a few in-use files left in
  the version folder). Refused on FOH 17.11 and not worth retrying: an
  empty `windir` ("No windir environment variable found", he3als's method
  2), a setup.exe copy under `C:\Windows\Temp`, a SYSTEM cmd.exe from
  System32. Not needed: the placeholder `SystemApps\...\MicrosoftEdge.exe`,
  a region change. Setup's reason is in
  `C:\ProgramData\dasio\msedge_installer.log` (`--verbose-logging
  --log-file`; without `--verbose-logging` setup logs nothing).
