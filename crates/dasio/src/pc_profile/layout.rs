//! The CPU layout a dasio PC runs (dasio#128), computed from its logical
//! CPU count, so a new PC never works it out again:
//! - the system CPUs first: Windows, every other process, the Dante NIC's
//!   interrupts and the filter's work on other traffic; one per 8 CPUs, at
//!   least one, and whole cores from two up;
//! - of them, where there is a second core (17 CPUs or more), CPUs 2-3 for
//!   the Dante NIC alone (dasio#333): 2 its interrupts, 3 the filter's DPC.
//!   A program that hands Windows 1.6 MB in one send held its CPU for
//!   1.4 ms at DISPATCH_LEVEL; on the NIC's CPU every packet of ours, in
//!   and out, waited for it (FOH, kernel traces of 23.12.2026);
//! - then each dasio instance's media threads: 4 CPUs on a PC of 16 or
//!   more (FOH's spinning pump, rx, io and helpers; a PCI audio card's
//!   interrupts on the last one, dasio#207), else 2 (mbc's timer-waiting
//!   device);
//! - the DAW the rest.
//!
//! It is what the PCs proved: FOH (32 CPUs, 1 instance) 0-1 / NIC 2-3 /
//! 4-7 / 8-31, mbc (12, 1) 0-1 / 2-3 / 4-11, dsg (4, 1) 0 / 1-2 / 3.
//!
//! A profile asks for it with `computed = "..."` on a registry entry:
//! - `system_cpus`: a binary affinity mask, other devices' interrupts;
//! - `nic_cpus`: the same for the Dante NIC's interrupts
//!   ([`Layout::nic_irq_mask`]);
//! - `card_cpus`: the same for a PCI audio card's ([`Layout::card_irq_mask`]);
//! - `reserved_cpus`: the kernel's `ReservedCpuSets` (dasio#120), a binary
//!   mask of every CPU Windows keeps its threads off;
//! - `rxd_cpu`: a dword, the filter's `RxdCpu`;
//! - `rss_cpu`: the one CPU of the NIC's receive-side scaling (REG_SZ like
//!   every NIC advanced property: `*RssBaseProcNumber`,
//!   `*RssMaxProcNumber`);
//!
//! and with `{system}`, `{dasio:N}` or `{daw}` as a process's affinity;
//! [`resolve`] puts the values in.

use super::{Profile, parse_mask};

/// The names `computed` takes.
pub const COMPUTED: [&str; 6] = [
    "system_cpus",
    "nic_cpus",
    "card_cpus",
    "reserved_cpus",
    "rxd_cpu",
    "rss_cpu",
];

/// The CPUs an affinity mask (a u64) can name: one processor group.
const MAX_CPUS: usize = 64;

/// One PC's CPU layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// Logical CPUs (at most [`MAX_CPUS`] are laid out).
    pub cpus: usize,
    /// The system CPUs, 0 to `system - 1`, the Dante NIC's own included.
    pub system: usize,
    /// CPUs per dasio instance.
    pub per_instance: usize,
    /// dasio instances on the PC.
    pub instances: usize,
}

/// The Dante NIC's own core, where it has one: its interrupts' CPU and the
/// CPU of the filter's work on other traffic.
const NIC_CORE: (u32, u32) = (2, 3);

/// The mask of CPUs `from` to `to - 1`, at least one.
fn range(from: usize, to: usize) -> u64 {
    (u64::MAX >> (MAX_CPUS - (to - from))) << from
}

/// `from-to` (or one CPU) as the layout's text shows it.
fn span(from: usize, to: usize) -> String {
    if to - from == 1 {
        format!("{from}")
    } else {
        format!("{from}-{}", to - 1)
    }
}

impl Layout {
    /// The layout of a PC with `cpus` logical CPUs and `instances` dasio
    /// instances.
    pub fn of(cpus: usize, instances: usize) -> Self {
        let cpus = cpus.clamp(1, MAX_CPUS);
        // Whole cores where there is more than one CPU, so dasio's first
        // CPU never shares a core with the NIC's (dasio#333).
        let system = match cpus.div_ceil(8) {
            1 => 1,
            n => n.next_multiple_of(2),
        };
        Self {
            cpus,
            system,
            per_instance: if cpus >= 16 { 4 } else { 2 },
            instances,
        }
    }

    /// Whether the Dante NIC has a core of its own ([`NIC_CORE`]): on a PC
    /// with a second system core (dasio#333).
    fn nic_alone(&self) -> bool {
        self.system > 2
    }

    /// The Dante NIC's own CPUs; 0 on a PC whose NIC shares the system's.
    pub fn nic_own_mask(&self) -> u64 {
        if self.nic_alone() {
            // Both threads of the core.
            0b11 << NIC_CORE.0
        } else {
            0
        }
    }

    /// The system CPUs' mask without the NIC's own: Windows, the programs
    /// and the other devices' interrupts.
    pub fn system_mask(&self) -> u64 {
        range(0, self.system) & !self.nic_own_mask()
    }

    /// The CPUs of the Dante NIC's interrupts: the CPU of
    /// [`Layout::rss_cpu`] on a NIC core of its own, else the system CPUs.
    pub fn nic_irq_mask(&self) -> u64 {
        if self.nic_alone() {
            1 << NIC_CORE.0
        } else {
            self.system_mask()
        }
    }

    /// The CPUs of a PCI audio card's interrupts: the last CPU of dasio's
    /// instance 1 on a PC whose NIC has a core of its own, else the system
    /// CPUs. Never the NIC's: FOH's Yamaha driver wakes the DAW's audio
    /// thread before its DPC is done, and one of the NIC's 57 500 interrupts
    /// a second in between let the thread read the old buffer half, so two
    /// blocks played in the wrong order. Nor the filter's: one run of its DPC
    /// held CPU 3 for 0.5 ms. FOH's CPU 7 saw no other device and no work
    /// over 11 us (dasio#207, kernel traces of 23. and 26.12.2026).
    pub fn card_irq_mask(&self) -> u64 {
        match self.dasio_span(1) {
            Ok((_, end)) if self.nic_alone() => 1 << (end - 1),
            _ => self.system_mask(),
        }
    }

    /// The CPU of the filter's deferred receive and of its DPC for other
    /// traffic: the last of the NIC's own, else the last system CPU.
    pub fn rxd_cpu(&self) -> u32 {
        if self.nic_alone() {
            NIC_CORE.1
        } else {
            (self.system - 1) as u32
        }
    }

    /// The one CPU the Dante NIC's receive-side scaling uses (dasio#128),
    /// never dasio's or the DAW's, so the per-packet receive DPCs stay off
    /// dasio's pump (dsg 16.11: to_asio underruns ~10/10 min -> 0,
    /// dasio#120): the first of the NIC's own, else CPU 0.
    ///
    /// It is a core's first thread: Windows runs RSS on no other and moves
    /// a range that holds none up to the next one. With two threads a core,
    /// as on every dasio PC but the 4-CPU one, that is an even CPU; without
    /// them an even CPU is a core as any other. The songs PC's range 1-1
    /// (12 CPUs) ran on CPU 2, dasio's pump: 17,400 receive DPCs a second,
    /// 32 % of it (dasio#296, 19.12.2026).
    pub fn rss_cpu(&self) -> u32 {
        if self.nic_alone() { NIC_CORE.0 } else { 0 }
    }

    /// Instance `n`'s first CPU and the CPU after its last.
    fn dasio_span(&self, n: usize) -> Result<(usize, usize), String> {
        if n == 0 || n > self.instances {
            return Err(format!(
                "dasio:{n}: the profile has instances = {} (1 to {0})",
                self.instances
            ));
        }
        let from = self.system + (n - 1) * self.per_instance;
        let to = from + self.per_instance;
        if to > self.cpus {
            return Err(format!(
                "dasio:{n} needs CPUs {}, the PC has {}",
                span(from, to),
                self.cpus
            ));
        }
        Ok((from, to))
    }

    /// The CPUs of dasio instance `n` (1-based, in install order).
    pub fn dasio_mask(&self, n: usize) -> Result<u64, String> {
        let (from, to) = self.dasio_span(n)?;
        Ok(range(from, to))
    }

    /// The CPUs Windows keeps its threads off (dasio#120): every instance's
    /// and the Dante NIC's own. An instance that does not fit adds none: the
    /// reservation never makes a whole profile refuse to load (a profile
    /// that does not load stops the device), and the affinity placeholder
    /// of such an instance names the problem; 0 (nothing reserved) when
    /// none fits and the NIC has none of its own.
    pub fn reserved_mask(&self) -> u64 {
        let fit = (1..=self.instances)
            .take_while(|&n| self.dasio_mask(n).is_ok())
            .count();
        // Up to the last one's end, every CPU that is not the programs'.
        range(0, self.system + fit * self.per_instance) & !self.system_mask()
    }

    /// The DAW's CPUs: those after the last instance's.
    pub fn daw_mask(&self) -> Result<u64, String> {
        let from = self.system + self.instances * self.per_instance;
        if from >= self.cpus {
            return Err(format!(
                "no CPU is left for the DAW: {} system and {} x {} dasio CPUs of {}",
                self.system, self.instances, self.per_instance, self.cpus
            ));
        }
        Ok(range(from, self.cpus))
    }

    /// One line, e.g. `system 0-1, the Dante NIC 2-3 (interrupts 2, rxd 3),
    /// dasio:1 4-7, DAW 8-31`.
    pub fn describe(&self) -> String {
        let system = cpus(self.system_mask());
        let rxd = self.rxd_cpu();
        let mut out = if self.nic_alone() {
            format!(
                "system {system}, the Dante NIC {} (interrupts {}, rxd {rxd})",
                cpus(self.nic_own_mask()),
                self.rss_cpu()
            )
        } else {
            format!("system {system} (NIC interrupts, rxd {rxd})")
        };
        for n in 1..=self.instances {
            match self.dasio_span(n) {
                Ok((from, to)) => out.push_str(&format!(", dasio:{n} {}", span(from, to))),
                Err(e) => out.push_str(&format!(", {e}")),
            }
        }
        let from = self.system + self.instances * self.per_instance;
        if from < self.cpus {
            out.push_str(&format!(", DAW {}", span(from, self.cpus)));
        } else {
            out.push_str(", no CPU left for the DAW");
        }
        out
    }

    /// The mask a process affinity placeholder stands for; `None` when
    /// `text` is not one.
    pub fn placeholder(&self, text: &str) -> Option<Result<u64, String>> {
        let inner = text.trim().strip_prefix('{')?.strip_suffix('}')?;
        match inner {
            "system" => Some(Ok(self.system_mask())),
            "daw" => Some(self.daw_mask()),
            _ => {
                let n = inner.strip_prefix("dasio:")?.parse().ok()?;
                Some(self.dasio_mask(n))
            }
        }
    }
}

/// Whether `text` is a process affinity the profile takes: a hex mask or
/// one of [`Layout::placeholder`]'s.
pub fn affinity_ok(text: &str) -> bool {
    parse_mask(text).is_some() || Layout::of(MAX_CPUS, 1).placeholder(text).is_some()
}

/// A mask as a registry binary: 8 bytes, little-endian, in hex.
fn mask_hex(mask: u64) -> String {
    mask.to_le_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `p` with its computed values put in, for a PC of `cpus` logical CPUs:
/// each `computed` registry entry gets its value, each placeholder
/// affinity (a process entry's, `others_affinity`) its hex mask. The error
/// names an entry the layout cannot fill.
pub fn resolve(p: &mut Profile, cpus: usize) -> Result<(), String> {
    let layout = Layout::of(cpus, p.instances.unwrap_or(1));
    for e in &mut p.registry {
        match e.computed.take().as_deref() {
            None => {}
            Some("system_cpus") => e.binary = Some(mask_hex(layout.system_mask())),
            Some("nic_cpus") => e.binary = Some(mask_hex(layout.nic_irq_mask())),
            Some("card_cpus") => e.binary = Some(mask_hex(layout.card_irq_mask())),
            Some("reserved_cpus") => e.binary = Some(mask_hex(layout.reserved_mask())),
            Some("rxd_cpu") => e.dword = Some(layout.rxd_cpu()),
            Some("rss_cpu") => e.string = Some(layout.rss_cpu().to_string()),
            Some(other) => {
                return Err(format!(
                    "registry {}\\{}: computed {other} is not one of {COMPUTED:?}",
                    e.key, e.name
                ));
            }
        }
    }
    for e in &mut p.process {
        let Some(a) = &e.affinity else { continue };
        if let Some(mask) = layout.placeholder(a) {
            let mask = mask.map_err(|err| format!("process {}: {err}", e.exe))?;
            e.affinity = Some(format!("0x{mask:X}"));
        }
    }
    if let Some(a) = &p.others_affinity
        && let Some(mask) = layout.placeholder(a)
    {
        let mask = mask.map_err(|err| format!("others_affinity: {err}"))?;
        p.others_affinity = Some(format!("0x{mask:X}"));
    }
    p.layout = Some(layout);
    // Ready to check: its networks too (dasio#298).
    p.networks = super::networks::Scan::Whole;
    Ok(())
}

/// The CPUs of `mask` as runs, e.g. `4-7` or `0-3, 16-31`; empty for 0.
/// One pass over the 64 bits and one past them, which ends a last run.
pub fn cpus(mask: u64) -> String {
    let mut runs = Vec::new();
    let mut from = None;
    for i in 0..=MAX_CPUS {
        let on = i < MAX_CPUS && (mask >> i) & 1 == 1;
        match (on, from) {
            (true, None) => from = Some(i),
            (false, Some(f)) => {
                runs.push(span(f, i));
                from = None;
            }
            _ => {}
        }
    }
    runs.join(", ")
}

/// Whether `exe` is a dasio instance's exe (`dasio-<name>.exe`, as
/// install.ps1 names it): a dasio exe ([`super::keep::dasio_exe`]) but
/// neither `dasio.exe` (the tools' copy) nor the keeper `dasio-keep.exe`,
/// which run on the system CPUs and own none.
pub fn instance_exe(exe: &str) -> bool {
    super::keep::dasio_exe(exe)
        && !exe.eq_ignore_ascii_case("dasio.exe")
        && !exe.eq_ignore_ascii_case("dasio-keep.exe")
}

/// Whether instance `n`, run by `exe`, has CPUs of its own on the PC `p`
/// was loaded for (dasio#199), before install.ps1 touches anything: the
/// layout must hold it (`instances` at least `n`, its CPUs on the PC) and
/// no `[[process]]` entry but `exe`'s own, another instance's exe
/// included, nor `others_affinity`, may name its CPUs; its own entry, when
/// there is one, must run it on some of its CPUs and nothing but them and
/// the DAW's. The line says which CPUs are its own, or what to change
/// first.
pub fn instance_room(p: &Profile, n: usize, exe: &str) -> Result<String, String> {
    let l = p
        .layout
        .ok_or_else(|| "the profile's CPU layout was not computed".to_string())?;
    if n == 0 {
        return Err("instance 0: instances are numbered from 1".into());
    }
    if n > l.instances {
        return Err(format!(
            "instance {n} has no CPUs of its own: the site profile has instances = {} (set instances = {n} there first; dasio pc-profile layout shows the CPUs it then gives)",
            l.instances
        ));
    }
    let own = l
        .dasio_mask(n)
        .map_err(|e| format!("instance {n} has no CPUs of its own: {e}"))?;
    let mut takers: Vec<String> = p
        .process
        .iter()
        .filter(|e| !e.exe.eq_ignore_ascii_case(exe))
        .filter_map(|e| {
            let m = parse_mask(e.affinity.as_deref()?)?;
            (m & own != 0).then(|| format!("{} ({})", e.exe, cpus(m)))
        })
        .collect();
    if let Some(m) = p.others_affinity.as_deref().and_then(parse_mask)
        && m & own != 0
    {
        takers.push(format!("others_affinity ({})", cpus(m)));
    }
    if !takers.is_empty() {
        return Err(format!(
            "instance {n}'s CPUs {} are pinned to {} too: move them off in the site profile first (several dasio on one PC must not fight, dasio#199)",
            cpus(own),
            takers.join(", ")
        ));
    }
    // The instance's own entry, when the profile has one, must run it on
    // its CPUs: on some of them, and on nothing but them and the DAW's (a
    // bridge is its own DAW: dsg's 1-3).
    let daw = l.daw_mask().unwrap_or(0);
    let mine = p
        .process
        .iter()
        .filter(|e| e.exe.eq_ignore_ascii_case(exe))
        .filter_map(|e| parse_mask(e.affinity.as_deref()?));
    for m in mine {
        // `!own & !daw`, never `!(own | daw)`: the two never overlap, so
        // `|` there would have an equivalent `^` mutant.
        if m & own == 0 || m & !own & !daw != 0 {
            return Err(format!(
                "instance {n}'s own entry {exe} runs it on CPUs {}, not on its CPUs {} (and the DAW's {}): set it to {{dasio:{n}}} in the site profile first (dasio#199)",
                cpus(m),
                cpus(own),
                if daw == 0 {
                    "none".to_string()
                } else {
                    cpus(daw)
                }
            ));
        }
    }
    Ok(format!(
        "instance {n} ({exe}): CPUs {} are its own ({})",
        cpus(own),
        l.describe()
    ))
}

/// Why a dasio instance's CPUs are its own (dasio#199), and the NIC's core.
pub const SHARE_WHY: &str = "a dasio instance's CPUs are its own: a DAW or a second instance pinned there takes the pump's time and the device misses its deadlines (dasio#199, owner 19.11.2026: several dasio on one PC must not fight); so is the Dante NIC's core, where one program's large send holds up every packet (dasio#333)";

/// The CPU shares in `p` (dasio#199), one problem each:
/// - a `[[process]]` entry that is not an instance's exe
///   ([`instance_exe`]), or `others_affinity`, whose affinity names a dasio
///   instance's CPUs: the layout's instances (`instances`, when
///   [`resolve`] put the layout in) and each instance exe entry's own mask;
///   or the Dante NIC's own core, where it has one (dasio#333);
/// - two instance exe entries on a common CPU;
/// - an instance exe entry on the CPUs of two or more of the layout's
///   instances (an exe has one instance; the profile does not say which).
///
/// Only hex masks count: a placeholder [`resolve`] did not fill is the
/// load's error, not a share. An instance's own entry may span more than
/// its instance's CPUs into the DAW's (a bridge is its own DAW: dsg's 1-3).
pub fn shares(p: &Profile) -> Vec<super::Problem> {
    let mask_of = |a: &Option<String>| a.as_deref().and_then(parse_mask);
    let dasio: Vec<(&str, u64)> = p
        .process
        .iter()
        .filter(|e| instance_exe(&e.exe))
        .filter_map(|e| Some((e.exe.as_str(), mask_of(&e.affinity)?)))
        .collect();
    let mut layout: Vec<(String, u64)> = Vec::new();
    if let Some(l) = p.layout {
        for n in 1..=l.instances {
            if let Ok(m) = l.dasio_mask(n) {
                layout.push((format!("dasio:{n}"), m));
            }
        }
    }
    let mut owners = layout.clone();
    // A program there holds up every packet (dasio#333).
    if let Some(m) = p.layout.map(|l| l.nic_own_mask()).filter(|m| *m != 0) {
        owners.push(("the Dante NIC".into(), m));
    }
    owners.extend(dasio.iter().map(|(exe, m)| (exe.to_string(), *m)));
    // Without an owner nothing is shared, so the list is never empty in a
    // problem.
    let list: Vec<String> = owners
        .iter()
        .map(|(o, m)| format!("{o} {}", cpus(*m)))
        .collect();
    let want = format!("none of these CPUs ({})", list.join(", "));
    // What an instance's own entry may name: one instance's CPUs (and the
    // DAW's beside them), never another instance exe's.
    let instances: Vec<String> = layout
        .iter()
        .map(|(o, m)| format!("{o} {}", cpus(*m)))
        .collect();
    let own_want = if instances.is_empty() {
        "CPUs no other instance's exe names".to_string()
    } else {
        format!(
            "one instance's CPUs ({}), the DAW's beside them",
            instances.join(", ")
        )
    };
    let problem = |what: String, found: String, want: &str| super::Problem {
        what,
        found,
        want: want.to_string(),
        why: SHARE_WHY.into(),
        must: false,
    };
    let mut out = Vec::new();
    let mut judge = |what: String, mask: u64| {
        // Each shared CPU once, named by its first owner: an instance's
        // entry on the layout's own CPUs adds nothing to its line.
        let mut left = mask;
        let mut hits = Vec::new();
        for (owner, m) in &owners {
            let shared = m & left;
            if shared != 0 {
                hits.push(format!("{} with {owner}", cpus(shared)));
                left &= !shared;
            }
        }
        if !hits.is_empty() {
            out.push(problem(
                what,
                format!("CPUs {} share {}", cpus(mask), hits.join(", ")),
                &want,
            ));
        }
    };
    for e in p.process.iter().filter(|e| !instance_exe(&e.exe)) {
        if let Some(mask) = mask_of(&e.affinity) {
            judge(format!("process {} affinity", e.exe), mask);
        }
    }
    if let Some(mask) = mask_of(&p.others_affinity) {
        judge("others_affinity".into(), mask);
    }
    for (i, (a, ma)) in dasio.iter().enumerate() {
        for (b, mb) in &dasio[i + 1..] {
            if ma & mb != 0 {
                out.push(problem(
                    format!("process {a} affinity"),
                    format!("CPUs {} share {} with {b}", cpus(*ma), cpus(ma & mb)),
                    &own_want,
                ));
            }
        }
        let spanned: Vec<String> = layout
            .iter()
            .filter(|(_, m)| m & ma != 0)
            .map(|(o, m)| format!("{} of {o}", cpus(m & ma)))
            .collect();
        if spanned.len() > 1 {
            out.push(problem(
                format!("process {a} affinity"),
                format!(
                    "CPUs {} span {} instances: {}",
                    cpus(*ma),
                    spanned.len(),
                    spanned.join(", ")
                ),
                &own_want,
            ));
        }
    }
    out
}
