//! `[[nic_driver]]` entries (dasio#128): the measured best driver package
//! for a family of Dante NICs, named by the NIC's hardware (its PnP
//! hardware IDs), not by the driver bound to it now. The driver itself
//! (the entry's `service`) is must-have (dasio#298, owner 18.12.2026: a
//! RTL8168 on Realtek's NetAdapterCx driver ran on a new PC as one silent
//! WARN): a NIC of the family on any other driver stops the device, unless
//! the PC's site profile names that driver with its reason
//! (`[[nic_driver_deviation]]`, [`Deviation`]), which makes it a WARN that
//! quotes the reason. Another version or provider of the pinned driver is a
//! WARN and the tray's count (newer Realtek versions are wanted).
//! `install.ps1 -NicDriver <folder>` installs the pinned package only after
//! [`command`] found the folder to be exactly that package (every file's
//! SHA256, the catalog's Authenticode signer); without `-NicDriver` it asks
//! [`command`] about the driver the NIC runs and refuses another one.
//!
//! The portable part (validation, matching, [`judge`], the check, the
//! package decision) is here; reading the NIC's hardware IDs and driver
//! service is [`windows`](super::windows), hashing, the signature and the
//! running driver are read by install.ps1 and handed to `dasio pc-profile
//! nic-driver`.

use serde::Deserialize;

use super::{Problem, Reader, Value};

/// A NIC family's pinned driver package.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NicDriverEntry {
    /// The family's name (a site entry with the same name wins).
    pub family: String,
    /// Prefixes of the Dante NIC's hardware IDs, e.g.
    /// `PCI\VEN_10EC&DEV_8125` (case ignored, matched up to an `&` or `\`
    /// or the end).
    pub hardware_ids: Vec<String>,
    /// The driver version Windows shows (the class key's `DriverVersion`).
    pub version: String,
    /// The driver's provider (the class key's `ProviderName`).
    pub provider: String,
    /// The package's INF, installed with `pnputil /add-driver`.
    pub inf: String,
    /// The CN of the Authenticode signer of the package's catalog. A CN
    /// alone proves little on a test-signing PC (extra roots); the files'
    /// SHA256 are what pins the package, the signer only adds Windows'
    /// own check of the catalog.
    pub signer: String,
    /// Every file of the package, each with its SHA256.
    pub files: Vec<PackageFile>,
    /// Where the package comes from.
    pub source: String,
    /// Why this driver (the evidence), shown with a mismatch.
    pub why: String,
    /// The driver service the package binds (the NIC's Enum key's
    /// `Service`, e.g. `rt640x64`, case ignored): a NIC of the family on
    /// any other driver is must-have (dasio#298). A site entry of a family
    /// the baseline pins keeps the baseline's ([`super::merge`]; another
    /// one does not load, [`site_services`]); an entry with none judges
    /// only the version and provider.
    #[serde(default)]
    pub service: Option<String>,
}

/// `[[nic_driver_deviation]]` (dasio#298, site profile only): this PC runs
/// `service` on a NIC of `family` on purpose instead of the family's pinned
/// driver, for the reason `why`. That driver is then a WARN quoting the
/// reason, never must-have; a deviation that does nothing says so.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Deviation {
    /// The `[[nic_driver]]` family it departs from (case ignored).
    pub family: String,
    /// The driver service the NIC runs instead (case ignored).
    pub service: String,
    /// Why this PC must deviate, shown with the WARN.
    pub why: String,
}

/// One file of a pinned package.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PackageFile {
    /// Its name in the package's folder (no folder part).
    pub name: String,
    /// Its SHA256 in hex (case ignored).
    pub sha256: String,
}

/// What an entry must hold; the error names the entry and the field.
pub fn validate(e: &NicDriverEntry) -> Result<(), String> {
    let fail = |what: &str| Err(format!("nic_driver {:?}: {what}", e.family));
    if e.family.trim().is_empty() {
        return fail("family must not be empty");
    }
    if e.hardware_ids.is_empty() {
        return fail("give at least one hardware_ids prefix");
    }
    for id in &e.hardware_ids {
        // Down to the device: a vendor alone would take every NIC of it.
        let up = id.to_ascii_uppercase();
        let device = (up.starts_with(r"PCI\VEN_") && up.contains("&DEV_"))
            || (up.starts_with(r"USB\VID_") && up.contains("&PID_"));
        if !device {
            return fail(&format!(
                r"hardware id {id:?} is not a PCI\VEN_...&DEV_... or USB\VID_...&PID_... prefix"
            ));
        }
    }
    for (field, v) in [
        ("version", &e.version),
        ("provider", &e.provider),
        ("signer", &e.signer),
        ("source", &e.source),
        ("why", &e.why),
    ] {
        if v.trim().is_empty() {
            return fail(&format!("{field} must not be empty"));
        }
    }
    if e.service.as_deref().is_some_and(|s| s.trim().is_empty()) {
        return fail("service must not be empty");
    }
    for (i, f) in e.files.iter().enumerate() {
        if f.name.is_empty() || f.name.contains(['\\', '/', ':']) || f.name == ".." {
            return fail(&format!(
                "file {:?}: give the name alone, no folder",
                f.name
            ));
        }
        if f.sha256.len() != 64 || !f.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return fail(&format!("file {}: sha256 is not 64 hex digits", f.name));
        }
        if e.files[..i]
            .iter()
            .any(|g| g.name.eq_ignore_ascii_case(&f.name))
        {
            return fail(&format!("file {} is named twice", f.name));
        }
    }
    if !e.files.iter().any(|f| f.name.eq_ignore_ascii_case(&e.inf)) {
        return fail(&format!("inf {} is not one of its files", e.inf));
    }
    if !e.inf.to_ascii_lowercase().ends_with(".inf") {
        return fail(&format!("inf {} is not an .inf file", e.inf));
    }
    let cats = e.files.iter().filter(|f| is_catalog(&f.name)).count();
    if cats != 1 {
        return fail(&format!("give exactly one .cat file, not {cats}"));
    }
    Ok(())
}

/// A site `[[nic_driver]]` of a family the baseline pins may not name
/// another driver (dasio#298): that would re-pin the family silently; a PC
/// on another driver states a [[`Deviation`]] instead. The same driver, or
/// none (the baseline's is kept), is fine.
pub fn site_services(base: &[NicDriverEntry], site: &[NicDriverEntry]) -> Result<(), String> {
    for s in site {
        let Some(have) = s.service.as_deref() else {
            continue;
        };
        if let Some(pinned) = base
            .iter()
            .find(|b| b.family.eq_ignore_ascii_case(&s.family))
            .and_then(|b| b.service.as_deref())
            && !have.eq_ignore_ascii_case(pinned)
        {
            return Err(format!(
                "nic_driver {:?}: service {have} is not the baseline's {pinned}; a PC that runs another driver says why in [[nic_driver_deviation]] (family, service, why)",
                s.family
            ));
        }
    }
    Ok(())
}

/// What a PC's deviations must hold: a family, a driver and a reason, one
/// deviation per family (a NIC runs one driver).
pub fn validate_deviations(list: &[Deviation]) -> Result<(), String> {
    for (i, d) in list.iter().enumerate() {
        let fail = |what: &str| Err(format!("nic_driver_deviation {:?}: {what}", d.family));
        for (field, v) in [
            ("family", &d.family),
            ("service", &d.service),
            ("why", &d.why),
        ] {
            if v.trim().is_empty() {
                return fail(&format!("{field} must not be empty"));
            }
        }
        if list[..i]
            .iter()
            .any(|x| x.family.eq_ignore_ascii_case(&d.family))
        {
            return Err(format!(
                "nic_driver_deviation {:?} is named twice",
                d.family
            ));
        }
    }
    Ok(())
}

/// Whether `name` is a catalog (`.cat`), the file whose signature covers
/// the package.
pub fn is_catalog(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".cat")
}

/// Whether hardware ID `id` falls under `prefix`: the same text up to its
/// length (case ignored), then the end or an `&` / `\`, so
/// `PCI\VEN_10EC&DEV_8125` takes `...&DEV_8125&SUBSYS_...` but not
/// `...&DEV_81250`.
pub fn id_matches(prefix: &str, id: &str) -> bool {
    let Some(head) = id.get(..prefix.len()) else {
        return false;
    };
    head.eq_ignore_ascii_case(prefix)
        && matches!(id[prefix.len()..].chars().next(), None | Some('&' | '\\'))
}

/// The entry for a NIC with hardware IDs `ids`: the first whose prefix
/// takes one of them.
pub fn pick<'a>(entries: &'a [NicDriverEntry], ids: &[String]) -> Option<&'a NicDriverEntry> {
    entries.iter().find(|e| {
        e.hardware_ids
            .iter()
            .any(|p| ids.iter().any(|id| id_matches(p, id)))
    })
}

/// The Dante NIC's driver against the entries and the PC's deviations.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict<'a> {
    /// No entry takes the NIC (or its hardware IDs are not known).
    NoFamily,
    /// Its family's pinned driver, or the entry pins no driver service.
    Pinned(&'a NicDriverEntry),
    /// The driver the PC's site profile names on purpose for its family.
    Deviates(&'a NicDriverEntry, &'a Deviation),
    /// Any other driver, or one not read: must-have.
    Other(&'a NicDriverEntry),
}

/// Which [`Verdict`] a NIC with hardware IDs `ids` running driver service
/// `running` (`None`: not read) gets.
pub fn judge<'a>(
    entries: &'a [NicDriverEntry],
    deviations: &'a [Deviation],
    ids: &[String],
    running: Option<&str>,
) -> Verdict<'a> {
    let Some(e) = pick(entries, ids) else {
        return Verdict::NoFamily;
    };
    let Some(pinned) = e.service.as_deref() else {
        return Verdict::Pinned(e);
    };
    let Some(running) = running else {
        return Verdict::Other(e);
    };
    if running.eq_ignore_ascii_case(pinned) {
        return Verdict::Pinned(e);
    }
    match deviations.iter().find(|d| {
        d.family.eq_ignore_ascii_case(&e.family) && d.service.eq_ignore_ascii_case(running)
    }) {
        Some(d) => Verdict::Deviates(e, d),
        None => Verdict::Other(e),
    }
}

/// A driver as the check names it.
fn driver_text(running: Option<&str>) -> String {
    running.map_or_else(
        || "a driver whose service could not be read".to_string(),
        String::from,
    )
}

/// What the profile wants of a NIC of `e`'s family.
fn want_text(e: &NicDriverEntry) -> String {
    format!(
        "{} {} from {} ({})",
        e.service.as_deref().unwrap_or_default(),
        e.version,
        e.provider,
        e.inf
    )
}

/// The two ways out of another driver: the pinned package, or the PC's
/// stated reason for the driver it runs (only for a driver that was read).
fn way_out(e: &NicDriverEntry, running: Option<&str>) -> String {
    let mut out = format!(
        "put the pinned one with install.ps1 -NicDriver <folder> ({})",
        e.source
    );
    if let Some(s) = running {
        out.push_str(&format!(
            ", or say in this PC's site profile why it runs {s}: [[nic_driver_deviation]] family = \"{}\", service = \"{s}\", why = \"...\"",
            e.family
        ));
    }
    out
}

/// A string value as the check shows it.
fn read_text(r: &dyn Reader, name: &str) -> String {
    match r.reg("{nic_class}", name) {
        Ok(Some(Value::String(s))) => s,
        Ok(Some(other)) => format!("{other:?}"),
        Ok(None) => "absent".into(),
        Err(e) => format!("unreadable ({e})"),
    }
}

/// The Dante NIC's driver against its family's entry ([`judge`]): another
/// driver, or one not read, is one must-have problem naming both ways
/// out; a stated deviation one WARN quoting its reason; the pinned driver
/// at another version or provider one WARN. Then a WARN for each
/// deviation that does nothing. Nothing at all for a NIC not found (its
/// own problem says that) or whose hardware IDs were not read (the Enum
/// key's `HardwareID`, written by PnP for every device).
pub fn check(entries: &[NicDriverEntry], deviations: &[Deviation], r: &dyn Reader) -> Vec<Problem> {
    let ids = r.nic_hardware_ids();
    if ids.is_empty() {
        return Vec::new();
    }
    let running = r.nic_service();
    let running = running.as_deref();
    let verdict = judge(entries, deviations, &ids, running);
    let mut out = Vec::new();
    let found = || {
        format!(
            "{} ({} from {})",
            driver_text(running),
            read_text(r, "DriverVersion"),
            read_text(r, "ProviderName")
        )
    };
    match verdict {
        Verdict::NoFamily => {}
        Verdict::Other(e) => out.push(Problem {
            what: format!("the Dante NIC's driver ({})", e.family),
            found: found(),
            want: want_text(e),
            why: format!(
                "{}; a NIC of this family on another driver is must-have (dasio#298): {}",
                e.why,
                way_out(e, running)
            ),
            must: true,
        }),
        Verdict::Deviates(e, d) => out.push(Problem {
            what: format!("the Dante NIC's driver ({})", e.family),
            found: found(),
            want: want_text(e),
            why: format!("on purpose, this PC's site profile says: {}", d.why),
            must: false,
        }),
        Verdict::Pinned(e) => {
            let version = read_text(r, "DriverVersion");
            let provider = read_text(r, "ProviderName");
            if version != e.version || provider != e.provider {
                out.push(Problem {
                    what: format!("the Dante NIC's driver ({})", e.family),
                    found: format!("{version} from {provider}"),
                    want: format!("{} from {} ({})", e.version, e.provider, e.inf),
                    why: format!(
                        "{}; install it with install.ps1 -NicDriver <folder> (inside a dead-man whenever the PC's remote path runs on a NIC the driver's INF matches): {}",
                        e.why, e.source
                    ),
                    must: false,
                });
            }
        }
    }
    let family = match &verdict {
        Verdict::NoFamily => "no pinned family".to_string(),
        Verdict::Pinned(e) | Verdict::Deviates(e, _) | Verdict::Other(e) => e.family.clone(),
    };
    for d in deviations {
        if matches!(verdict, Verdict::Deviates(_, used) if used == d) {
            continue;
        }
        out.push(Problem {
            what: format!(
                "the site profile's nic_driver_deviation ({} on {})",
                d.family, d.service
            ),
            found: format!("the Dante NIC ({family}) runs {}", driver_text(running)),
            want: "a deviation only for the driver a NIC of its family runs instead of the pinned one: remove it".into(),
            why: d.why.clone(),
            must: false,
        });
    }
    out
}

/// A driver package as install.ps1 read it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Package {
    /// Every file of the folder: name and SHA256.
    pub files: Vec<(String, String)>,
    /// The catalog's Authenticode status (`Valid`, `NotSigned`, ...).
    pub signature: String,
    /// The catalog's signer subject (`CN=..., O=...`).
    pub signer: String,
}

/// The CN of a certificate subject (`CN=Microsoft ..., O=...`); `None`
/// without one.
pub fn common_name(subject: &str) -> Option<&str> {
    subject
        .split(',')
        .map(str::trim)
        .find_map(|part| part.strip_prefix("CN="))
}

/// Why `pkg` is not `e`'s package: every reason, empty when it is.
pub fn verify(e: &NicDriverEntry, pkg: &Package) -> Vec<String> {
    let mut out = Vec::new();
    for f in &e.files {
        match pkg
            .files
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(&f.name))
        {
            None => out.push(format!("{}: missing", f.name)),
            Some((_, got)) if !got.eq_ignore_ascii_case(&f.sha256) => out.push(format!(
                "{}: SHA256 {got}, the baseline pins {}",
                f.name, f.sha256
            )),
            Some(_) => {}
        }
    }
    for (n, _) in &pkg.files {
        if !e.files.iter().any(|f| f.name.eq_ignore_ascii_case(n)) {
            out.push(format!("{n}: not a file of the pinned package"));
        }
    }
    if !pkg.signature.eq_ignore_ascii_case("Valid") {
        out.push(format!(
            "the catalog's signature is {:?}, not Valid",
            pkg.signature
        ));
    }
    if !common_name(&pkg.signer).is_some_and(|cn| cn.eq_ignore_ascii_case(&e.signer)) {
        out.push(format!(
            "the catalog is signed by {:?}, the baseline pins CN={}",
            pkg.signer, e.signer
        ));
    }
    out
}

/// `dasio pc-profile nic-driver --hardware-id <id>... --file
/// <name>=<sha256>... --signature <status> --signer <subject>`
/// (install.ps1's `-NicDriver` step): whether the package install.ps1 read
/// is the pinned one for the Dante NIC with those hardware IDs. The lines
/// to print and the exit code: 0 with `INF <name>` and `VERSION <v>` on a
/// match, 2 with a `REFUSED` line naming every reason otherwise, 64 on
/// arguments it cannot read.
///
/// `--hardware-id <id>... --service <driver>` instead (install.ps1's step
/// without `-NicDriver`, dasio#298): whether the driver the NIC runs may
/// stay ([`running_driver`]); `none` = a service install.ps1 could not
/// read.
pub fn command(
    entries: &[NicDriverEntry],
    deviations: &[Deviation],
    args: &[String],
) -> (Vec<String>, u8) {
    let mut ids = Vec::new();
    let mut pkg = Package::default();
    let (mut signature, mut signer, mut service) = (None, None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let Some(v) = it.next() else {
            return (vec![format!("{a}: needs a value")], 64);
        };
        match a.as_str() {
            "--hardware-id" => ids.push(v.clone()),
            "--file" => match v.split_once('=') {
                Some((n, h)) if !n.is_empty() => pkg.files.push((n.to_string(), h.to_string())),
                _ => return (vec![format!("--file {v}: give <name>=<sha256>")], 64),
            },
            "--signature" => signature = Some(v.clone()),
            "--signer" => signer = Some(v.clone()),
            "--service" => service = Some(v.clone()),
            _ => return (vec![format!("{a}: not an argument of nic-driver")], 64),
        }
    }
    if let Some(service) = service {
        if !pkg.files.is_empty() || signature.is_some() || signer.is_some() {
            return (
                vec![
                    "give --service alone, or the package's --file, --signature and --signer"
                        .into(),
                ],
                64,
            );
        }
        if ids.is_empty() {
            return (vec!["give --hardware-id with --service".into()], 64);
        }
        let running = (!service.eq_ignore_ascii_case("none")).then_some(service.as_str());
        return running_driver(entries, deviations, &ids, running);
    }
    let (Some(signature), Some(signer)) = (signature, signer) else {
        return (vec!["give --signature and --signer".into()], 64);
    };
    if ids.is_empty() || pkg.files.is_empty() {
        return (vec!["give --hardware-id and --file".into()], 64);
    }
    pkg.signature = signature;
    pkg.signer = signer;
    let Some(e) = pick(entries, &ids) else {
        return (
            vec![format!(
                "REFUSED the Dante NIC ({}) is of no family the baseline pins a driver for",
                ids.join(", ")
            )],
            2,
        );
    };
    let why = verify(e, &pkg);
    if !why.is_empty() {
        return (
            vec![format!(
                "REFUSED this is not {}'s pinned package ({} {} from {}): {}",
                e.family,
                e.inf,
                e.version,
                e.source,
                why.join("; ")
            )],
            2,
        );
    }
    (
        vec![
            format!(
                "the package is {}'s pinned driver ({} {}, signed by {})",
                e.family, e.inf, e.version, e.signer
            ),
            format!("INF {}", e.inf),
            format!("VERSION {}", e.version),
        ],
        0,
    )
}

/// Whether the Dante NIC with hardware IDs `ids` may run driver `running`
/// (`None`: not read), for [`command`]: 0 for no pinned family, the pinned
/// driver or the PC's stated deviation, 2 with a `REFUSED` line naming
/// both ways out for any other.
fn running_driver(
    entries: &[NicDriverEntry],
    deviations: &[Deviation],
    ids: &[String],
    running: Option<&str>,
) -> (Vec<String>, u8) {
    let driver = driver_text(running);
    match judge(entries, deviations, ids, running) {
        Verdict::NoFamily => (
            vec![format!(
                "the Dante NIC ({}) is of no family the baseline pins a driver for",
                ids.join(", ")
            )],
            0,
        ),
        Verdict::Pinned(e) => (
            vec![format!(
                "the Dante NIC runs {driver}, {}'s driver",
                e.family
            )],
            0,
        ),
        Verdict::Deviates(e, d) => (
            vec![format!(
                "the Dante NIC runs {driver}, not {}'s pinned {}: on purpose, this PC's site profile says: {}",
                e.family,
                e.service.as_deref().unwrap_or_default(),
                d.why
            )],
            0,
        ),
        Verdict::Other(e) => (
            vec![format!(
                "REFUSED the Dante NIC runs {driver}, not {}'s pinned {} ({} {}), a must-have item (dasio#298): {}",
                e.family,
                e.service.as_deref().unwrap_or_default(),
                e.inf,
                e.version,
                way_out(e, running)
            )],
            2,
        ),
    }
}
