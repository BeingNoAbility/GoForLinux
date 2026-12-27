//! Pure-Rust live APT dependency solver (`resolvo` CDCL SAT solver) + ISO baseline manifest
//! reader (`casper/minimal.manifest.full`) for offline `apt-local.sqfs` vault construction.
//!
//! Resolves the minimal missing `.deb` closure required on top of an official Ubuntu 26.04 LTS
//! desktop ISO for Tier-0 (`flatpak`, `gnome-software`, `gnome-software-plugin-flatpak`
//! **strictly excluding `gnome-software-plugin-snap`**, `ibus-libpinyin`, signed drivers/codecs)
//! and `OFFLINE_GPG_VENDOR_APT` (VS Code, Chrome, Edge).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use hadris_iso::read::IsoImage;
use resolvo::{
    Candidates, Condition, ConditionId, ConditionalRequirement, DenseIndex, Dependencies,
    DependencyProvider, HintDependenciesAvailable, Interner, KnownDependencies, NameId, Problem,
    Requirement, SolvableId, Solver, SolverCache, StringId, UnsolvableOrCancelled, VersionSetId,
    VersionSetUnionId,
};
use sha2::{Digest, Sha256};

use crate::DownloadError;

const ISO_SECTOR: u64 = 2048;

/// Packages explicitly banned from offline APT resolution (Zero-Snap Experience invariant).
pub const EXCLUDED_APT_PACKAGES: &[&str] = &["gnome-software-plugin-snap"];

/// Parsed Debian `Packages` stanza.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebPackage {
    pub name: String,
    pub version: String,
    pub architecture: String,
    pub pre_depends: Vec<Vec<DebConstraint>>,
    pub depends: Vec<Vec<DebConstraint>>,
    pub provides: Vec<(String, Option<String>)>,
    pub filename: String,
    pub size: u64,
    pub sha256: String,
    /// Origin repo base URL used to download `filename`.
    pub repo_base: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RelOp {
    Lt,
    Le,
    Eq,
    Ge,
    Gt,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DebConstraint {
    pub name: String,
    pub op: Option<(RelOp, String)>,
}

/// Compare two Debian package versions following Debian Policy §5.6.12 (`dpkg --compare-versions`).
pub fn compare_deb_versions(a: &str, b: &str) -> Ordering {
    fn split_epoch(v: &str) -> (u64, &str) {
        if let Some((ep, rest)) = v.split_once(':')
            && !ep.is_empty()
            && ep.bytes().all(|c| c.is_ascii_digit())
        {
            return (ep.parse().unwrap_or(0), rest);
        }
        (0, v)
    }

    fn split_revision(v: &str) -> (&str, &str) {
        match v.rsplit_once('-') {
            Some((u, r)) => (u, r),
            None => (v, ""),
        }
    }

    fn char_rank(b: u8) -> u16 {
        if b == b'~' {
            0
        } else if b.is_ascii_alphabetic() {
            u16::from(b)
        } else {
            u16::from(b) + 256
        }
    }

    fn cmp_part(mut a: &[u8], mut b: &[u8]) -> Ordering {
        while !a.is_empty() || !b.is_empty() {
            // 1. Compare non-digit prefix
            while (!a.is_empty() && !a[0].is_ascii_digit())
                || (!b.is_empty() && !b[0].is_ascii_digit())
            {
                let ca = a.first().copied();
                let cb = b.first().copied();
                let ra = match ca {
                    Some(c) if !c.is_ascii_digit() => char_rank(c),
                    _ => 1, // end of non-digit sorts after '~' (0) and before letters ('A'=65)
                };
                let rb = match cb {
                    Some(c) if !c.is_ascii_digit() => char_rank(c),
                    _ => 1,
                };
                if ra != rb {
                    return ra.cmp(&rb);
                }
                if ca.is_some_and(|c| !c.is_ascii_digit()) {
                    a = &a[1..];
                }
                if cb.is_some_and(|c| !c.is_ascii_digit()) {
                    b = &b[1..];
                }
            }
            // 2. Compare numeric prefix
            let na_end = a
                .iter()
                .position(|c| !c.is_ascii_digit())
                .unwrap_or(a.len());
            let nb_end = b
                .iter()
                .position(|c| !c.is_ascii_digit())
                .unwrap_or(b.len());
            let na = &a[..na_end];
            let nb = &b[..nb_end];
            let na_trim = na
                .iter()
                .position(|&c| c != b'0')
                .map(|i| &na[i..])
                .unwrap_or(&[]);
            let nb_trim = nb
                .iter()
                .position(|&c| c != b'0')
                .map(|i| &nb[i..])
                .unwrap_or(&[]);
            match na_trim
                .len()
                .cmp(&nb_trim.len())
                .then_with(|| na_trim.cmp(nb_trim))
            {
                Ordering::Equal => {}
                ord => return ord,
            }
            a = &a[na_end..];
            b = &b[nb_end..];
        }
        Ordering::Equal
    }

    let (ea, ra) = split_epoch(a.trim());
    let (eb, rb) = split_epoch(b.trim());
    ea.cmp(&eb).then_with(|| {
        let (ua, deba) = split_revision(ra);
        let (ub, debb) = split_revision(rb);
        cmp_part(ua.as_bytes(), ub.as_bytes())
            .then_with(|| cmp_part(deba.as_bytes(), debb.as_bytes()))
    })
}

fn version_satisfies(ver: &str, op: &Option<(RelOp, String)>) -> bool {
    let Some((rel, target)) = op else {
        return true;
    };
    let ord = compare_deb_versions(ver, target);
    match rel {
        RelOp::Lt => ord.is_lt(),
        RelOp::Le => ord.is_le(),
        RelOp::Eq => ord.is_eq(),
        RelOp::Ge => ord.is_ge(),
        RelOp::Gt => ord.is_gt(),
    }
}

fn strip_arch_qual(name: &str) -> &str {
    let trimmed = name.trim();
    if let Some((base, qual)) = trimmed.split_once(':')
        && matches!(qual.trim(), "any" | "native" | "amd64")
    {
        return base.trim();
    }
    trimmed
}

fn parse_dep_clause(raw: &str) -> Vec<Vec<DebConstraint>> {
    let mut out = Vec::new();
    for group in raw.split(',') {
        let mut alts = Vec::new();
        for item in group.split('|') {
            let trimmed = item.trim();
            if trimmed.is_empty() {
                continue;
            }
            let (pkg_raw, op) = if let Some((left, rest)) = trimmed.split_once('(') {
                let inner = rest.split_once(')').map(|(v, _)| v.trim()).unwrap_or("");
                let parsed_op = if let Some(v) = inner.strip_prefix(">=") {
                    Some((RelOp::Ge, v.trim().to_string()))
                } else if let Some(v) = inner.strip_prefix("<=") {
                    Some((RelOp::Le, v.trim().to_string()))
                } else if let Some(v) = inner.strip_prefix("<<") {
                    Some((RelOp::Lt, v.trim().to_string()))
                } else if let Some(v) = inner.strip_prefix(">>") {
                    Some((RelOp::Gt, v.trim().to_string()))
                } else {
                    inner
                        .strip_prefix('=')
                        .map(|v| (RelOp::Eq, v.trim().to_string()))
                };
                (left.trim(), parsed_op)
            } else {
                (trimmed, None)
            };
            let name = strip_arch_qual(pkg_raw);
            if !name.is_empty() {
                alts.push(DebConstraint {
                    name: name.to_string(),
                    op,
                });
            }
        }
        if !alts.is_empty() {
            out.push(alts);
        }
    }
    out
}

fn parse_provides(raw: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    for item in raw.split(',') {
        let t = item.trim();
        if t.is_empty() {
            continue;
        }
        if let Some((left, rest)) = t.split_once('(') {
            let v = rest
                .split_once(')')
                .map(|(s, _)| s.trim().trim_start_matches('=').trim().to_string())
                .filter(|s| !s.is_empty());
            let name = strip_arch_qual(left);
            if !name.is_empty() {
                out.push((name.to_string(), v));
            }
        } else {
            let name = strip_arch_qual(t);
            if !name.is_empty() {
                out.push((name.to_string(), None));
            }
        }
    }
    out
}

/// Parse an APT `Packages` index into `amd64`/`all` `DebPackage` records.
pub fn parse_packages_index(packages_text: &str, repo_base: &str) -> Vec<DebPackage> {
    let mut pkgs = Vec::new();
    for stanza in packages_text.split("\n\n") {
        let mut name = String::new();
        let mut version = String::new();
        let mut arch = String::new();
        let mut pre_depends = String::new();
        let mut depends = String::new();
        let mut provides = String::new();
        let mut filename = String::new();
        let mut sha256 = String::new();
        let mut size: u64 = 0;
        let mut active_key: Option<&str> = None;

        for line in stanza.lines() {
            if line.starts_with([' ', '\t']) {
                let cont = line.trim();
                if !cont.is_empty() {
                    match active_key {
                        Some("Pre-Depends") => {
                            if !pre_depends.is_empty() {
                                pre_depends.push(' ');
                            }
                            pre_depends.push_str(cont);
                        }
                        Some("Depends") => {
                            if !depends.is_empty() {
                                depends.push(' ');
                            }
                            depends.push_str(cont);
                        }
                        Some("Provides") => {
                            if !provides.is_empty() {
                                provides.push(' ');
                            }
                            provides.push_str(cont);
                        }
                        _ => {}
                    }
                }
                continue;
            }
            active_key = None;
            if let Some((k, v)) = line.split_once(':') {
                let val = v.trim();
                match k {
                    "Package" => name = val.to_string(),
                    "Version" => version = val.to_string(),
                    "Architecture" => arch = val.to_string(),
                    "Pre-Depends" => {
                        pre_depends = val.to_string();
                        active_key = Some("Pre-Depends");
                    }
                    "Depends" => {
                        depends = val.to_string();
                        active_key = Some("Depends");
                    }
                    "Provides" => {
                        provides = val.to_string();
                        active_key = Some("Provides");
                    }
                    "Filename" => filename = val.to_string(),
                    "SHA256" => sha256 = val.to_ascii_lowercase(),
                    "Size" => size = val.parse().unwrap_or(0),
                    _ => {}
                }
            }
        }
        if name.is_empty()
            || version.is_empty()
            || !matches!(arch.as_str(), "amd64" | "all")
            || filename.is_empty()
            || sha256.len() != 64
        {
            continue;
        }
        pkgs.push(DebPackage {
            name,
            version,
            architecture: arch,
            pre_depends: parse_dep_clause(&pre_depends),
            depends: parse_dep_clause(&depends),
            provides: parse_provides(&provides),
            filename,
            size,
            sha256,
            repo_base: repo_base.trim_end_matches('/').to_string(),
        });
    }
    pkgs
}

/// Parse an Ubuntu `casper/minimal.manifest.full` (or `filesystem.manifest`) text into
/// `package_name -> version`.
pub fn parse_manifest_packages(manifest_text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in manifest_text.lines() {
        let mut cols = line.split_whitespace();
        if let (Some(pkg_raw), Some(ver)) = (cols.next(), cols.next()) {
            let name = strip_arch_qual(pkg_raw);
            if !name.is_empty() && !ver.is_empty() {
                out.insert(name.to_string(), ver.to_string());
            }
        }
    }
    out
}

/// Read `casper/minimal.manifest.full` (falling back to `casper/filesystem.manifest`) directly
/// from a local Ubuntu ISO without mounting it.
pub fn read_iso_baseline_manifest(
    iso_path: &Path,
) -> Result<BTreeMap<String, String>, DownloadError> {
    let image = IsoImage::open(BufReader::new(File::open(iso_path)?)).map_err(|e| {
        DownloadError::Checksum(format!("open Ubuntu ISO `{}`: {e:?}", iso_path.display()))
    })?;
    let root = image
        .root_dirs()
        .iter()
        .copied()
        .find(|r| r.entry_type().supports_rrip())
        .unwrap_or_else(|| image.root_dir());

    let mut casper_ref = None;
    for entry_res in image.open_dir(root.dir_ref()).entries() {
        let entry =
            entry_res.map_err(|e| DownloadError::Checksum(format!("ISO root entry: {e:?}")))?;
        if entry.is_directory() && entry.display_name().eq_ignore_ascii_case("casper") {
            casper_ref = Some(
                entry
                    .as_dir_ref(&image)
                    .map_err(|e| DownloadError::Checksum(format!("ISO casper dir: {e:?}")))?,
            );
            break;
        }
    }
    let Some(casper_dir) = casper_ref else {
        return Err(DownloadError::Checksum(
            "Ubuntu ISO missing /casper directory".into(),
        ));
    };

    let mut fallback_extents: Option<(u64, Vec<(u64, u64)>)> = None;
    let mut preferred_extents: Option<(u64, Vec<(u64, u64)>)> = None;
    for entry_res in image.open_dir(casper_dir).entries() {
        let entry =
            entry_res.map_err(|e| DownloadError::Checksum(format!("ISO casper entry: {e:?}")))?;
        if entry.is_directory() {
            continue;
        }
        let name = entry
            .rrip
            .as_ref()
            .and_then(|r| r.alternate_name.as_deref())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| {
                let raw = entry.display_name();
                raw.split_once(';')
                    .map(|(n, _)| n)
                    .unwrap_or(&raw)
                    .to_string()
            });
        let extents: Vec<(u64, u64)> = entry
            .extents()
            .map(|e| (e.sector.0 as u64 * ISO_SECTOR, u64::from(e.length)))
            .collect();
        if name.eq_ignore_ascii_case("minimal.manifest.full") {
            preferred_extents = Some((entry.total_size(), extents));
            break;
        } else if name.eq_ignore_ascii_case("filesystem.manifest") {
            fallback_extents = Some((entry.total_size(), extents));
        }
    }

    let (size, extents) = preferred_extents.or(fallback_extents).ok_or_else(|| {
        DownloadError::Checksum(
            "Ubuntu ISO missing casper/minimal.manifest.full and casper/filesystem.manifest".into(),
        )
    })?;
    if size > 16 * 1024 * 1024 {
        return Err(DownloadError::Checksum(
            "Ubuntu ISO manifest exceeds 16 MiB safety cap".into(),
        ));
    }

    let mut f = File::open(iso_path)?;
    let mut buf = Vec::with_capacity(size as usize);
    for (off, len) in extents {
        f.seek(SeekFrom::Start(off))?;
        let mut chunk = vec![0u8; len as usize];
        f.read_exact(&mut chunk)?;
        buf.extend_from_slice(&chunk);
    }
    let text = String::from_utf8_lossy(&buf);
    Ok(parse_manifest_packages(&text))
}

#[derive(Clone)]
enum SolvableKind {
    Baseline {
        name: String,
        version: String,
        provides: Vec<(String, Option<String>)>,
    },
    Available(usize),
}

/// Optional policy knobs for [`solve_missing_debs_with_options`].
#[derive(Debug, Clone, Copy, Default)]
pub struct AptSolveOptions {
    /// Exclude real `dkms`, `nvidia-dkms-*`, and `linux-image-unsigned-*` packages by real package
    /// name (never by virtual `NameId`), forcing Canonical's pre-signed LRM providers (e.g.
    /// `linux-modules-nvidia-595-open-generic` + signed `linux-image-*-generic`) for Secure Boot.
    pub disallow_dkms: bool,
}

struct AptProvider {
    names: Vec<String>,
    name_to_id: BTreeMap<String, NameId>,
    solvables: Vec<(NameId, SolvableKind)>,
    packages: Vec<DebPackage>,
    candidates_by_name: BTreeMap<NameId, Vec<SolvableId>>,
    baseline_by_name: BTreeMap<NameId, SolvableId>,
    version_sets: Vec<(NameId, Option<(RelOp, String)>)>,
    unions: Vec<Vec<VersionSetId>>,
    strings: Vec<String>,
    excluded_names: BTreeSet<String>,
    disallow_dkms: bool,
}

impl AptProvider {
    fn new(
        baseline: &BTreeMap<String, String>,
        packages: Vec<DebPackage>,
        excluded: &[&str],
        opts: AptSolveOptions,
    ) -> Self {
        let mut p = Self {
            names: Vec::new(),
            name_to_id: BTreeMap::new(),
            solvables: Vec::new(),
            packages,
            candidates_by_name: BTreeMap::new(),
            baseline_by_name: BTreeMap::new(),
            version_sets: Vec::new(),
            unions: Vec::new(),
            strings: Vec::new(),
            excluded_names: excluded.iter().map(|s| (*s).to_string()).collect(),
            disallow_dkms: opts.disallow_dkms,
        };

        // Build lookup of known `Provides:` by package name (+ exact version preference) so
        // ISO baseline entries (such as Ubuntu 26.04 `t64` transition libraries `libasound2t64`)
        // inherit their virtual `Provides:` at zero download cost.
        type ProvideEntry<'a> = (&'a str, &'a [(String, Option<String>)]);
        let mut repo_provides: BTreeMap<&str, Vec<ProvideEntry<'_>>> = BTreeMap::new();
        for pkg in &p.packages {
            if !pkg.provides.is_empty() {
                repo_provides
                    .entry(pkg.name.as_str())
                    .or_default()
                    .push((pkg.version.as_str(), pkg.provides.as_slice()));
            }
        }
        let baseline_provides_map: BTreeMap<String, Vec<(String, Option<String>)>> = baseline
            .iter()
            .map(|(pkg_name, ver)| {
                let inherited = repo_provides
                    .get(pkg_name.as_str())
                    .and_then(|cands| {
                        cands
                            .iter()
                            .find(|(v, _)| *v == ver.as_str())
                            .or_else(|| {
                                cands
                                    .iter()
                                    .max_by(|(va, _), (vb, _)| compare_deb_versions(va, vb))
                            })
                            .map(|(_, prov)| prov.to_vec())
                    })
                    .unwrap_or_default();
                (pkg_name.clone(), inherited)
            })
            .collect();

        // 1. Register ISO baseline packages first as favored zero-download solvables.
        for (pkg_name, ver) in baseline {
            let nid = p.intern_name(pkg_name);
            let sid = SolvableId::from_index(p.solvables.len());
            let provides = baseline_provides_map
                .get(pkg_name)
                .cloned()
                .unwrap_or_default();
            p.solvables.push((
                nid,
                SolvableKind::Baseline {
                    name: pkg_name.clone(),
                    version: ver.clone(),
                    provides: provides.clone(),
                },
            ));
            p.candidates_by_name.entry(nid).or_default().push(sid);
            p.baseline_by_name.insert(nid, sid);
            for (virt_name, _) in provides {
                if virt_name == *pkg_name {
                    continue;
                }
                let vnid = p.intern_name(&virt_name);
                p.candidates_by_name.entry(vnid).or_default().push(sid);
                p.baseline_by_name.entry(vnid).or_insert(sid);
            }
        }

        // 2. Register available repository packages & their virtual Provides.
        let pkg_count = p.packages.len();
        for idx in 0..pkg_count {
            let name = p.packages[idx].name.clone();
            let nid = p.intern_name(&name);
            let sid = SolvableId::from_index(p.solvables.len());
            p.solvables.push((nid, SolvableKind::Available(idx)));
            p.candidates_by_name.entry(nid).or_default().push(sid);

            let provides = p.packages[idx].provides.clone();
            for (virt_name, _virt_ver) in provides {
                if virt_name == name {
                    continue;
                }
                let vnid = p.intern_name(&virt_name);
                p.candidates_by_name.entry(vnid).or_default().push(sid);
            }
        }

        // 3. Pre-intern dependency version sets & unions so `get_dependencies` is immutable.
        for idx in 0..pkg_count {
            let mut deps = p.packages[idx].pre_depends.clone();
            deps.extend(p.packages[idx].depends.clone());
            for group in deps {
                let mut vs_ids = Vec::new();
                for c in group {
                    let nid = p.intern_name(&c.name);
                    let vs = p.intern_version_set(nid, c.op);
                    vs_ids.push(vs);
                }
                if vs_ids.len() > 1 {
                    p.intern_union(vs_ids);
                }
            }
        }
        p.intern_string("excluded by Zero-Snap / signed-kernel policy");
        p
    }

    fn is_real_package_excluded(&self, real_name: &str) -> bool {
        if self.excluded_names.contains(real_name) {
            return true;
        }
        self.disallow_dkms
            && (real_name == "dkms"
                || real_name.starts_with("nvidia-dkms-")
                || real_name.starts_with("linux-image-unsigned-"))
    }

    fn intern_name(&mut self, name: &str) -> NameId {
        if let Some(&id) = self.name_to_id.get(name) {
            return id;
        }
        let id = NameId::from_index(self.names.len());
        self.names.push(name.to_string());
        self.name_to_id.insert(name.to_string(), id);
        id
    }

    fn intern_version_set(&mut self, nid: NameId, op: Option<(RelOp, String)>) -> VersionSetId {
        if let Some(pos) = self
            .version_sets
            .iter()
            .position(|(n, o)| *n == nid && *o == op)
        {
            return VersionSetId::from_index(pos);
        }
        let id = VersionSetId::from_index(self.version_sets.len());
        self.version_sets.push((nid, op));
        id
    }

    fn intern_union(&mut self, items: Vec<VersionSetId>) -> VersionSetUnionId {
        if let Some(pos) = self.unions.iter().position(|u| *u == items) {
            return VersionSetUnionId::from_index(pos);
        }
        let id = VersionSetUnionId::from_index(self.unions.len());
        self.unions.push(items);
        id
    }

    fn intern_string(&mut self, s: &str) -> StringId {
        if let Some(pos) = self.strings.iter().position(|x| x == s) {
            return StringId::from_index(pos);
        }
        let id = StringId::from_index(self.strings.len());
        self.strings.push(s.to_string());
        id
    }

    /// Debian Policy §7.5: returns `true` iff `sid` satisfies `(target_name, op)`.
    /// An unversioned `Provides:` (`None`) MUST NOT satisfy any versioned `Depends:` (`Some(_)`).
    fn solvable_matches_constraint(
        &self,
        sid: SolvableId,
        target_name: &str,
        op: &Option<(RelOp, String)>,
    ) -> bool {
        let (real_name, real_ver, provides) = match &self.solvables[sid.to_index()].1 {
            SolvableKind::Baseline {
                name,
                version,
                provides,
            } => (name.as_str(), version.as_str(), provides.as_slice()),
            SolvableKind::Available(idx) => {
                let pkg = &self.packages[*idx];
                (
                    pkg.name.as_str(),
                    pkg.version.as_str(),
                    pkg.provides.as_slice(),
                )
            }
        };
        if real_name == target_name {
            return version_satisfies(real_ver, op);
        }
        for (vn, vv) in provides {
            if vn == target_name {
                match (vv.as_deref(), op) {
                    (Some(ver), _) if version_satisfies(ver, op) => return true,
                    (None, None) => return true,
                    _ => {}
                }
            }
        }
        false
    }

    fn lookup_requirement(&self, group: &[DebConstraint]) -> Option<ConditionalRequirement> {
        let mut vs_ids = Vec::new();
        for c in group {
            let &nid = self.name_to_id.get(&c.name)?;
            let pos = self
                .version_sets
                .iter()
                .position(|(n, o)| *n == nid && *o == c.op)?;
            vs_ids.push(VersionSetId::from_index(pos));
        }
        if vs_ids.is_empty() {
            None
        } else if vs_ids.len() == 1 {
            Some(Requirement::Single(vs_ids[0]).into())
        } else {
            let u_pos = self.unions.iter().position(|u| *u == vs_ids)?;
            Some(Requirement::Union(VersionSetUnionId::from_index(u_pos)).into())
        }
    }
}

impl Interner for AptProvider {
    type NameId = NameId;
    type SolvableId = SolvableId;

    fn display_solvable(&self, solvable: SolvableId) -> impl Display + '_ {
        match &self.solvables[solvable.to_index()].1 {
            SolvableKind::Baseline { name, version, .. } => format!("{name}={version} (installed)"),
            SolvableKind::Available(idx) => {
                let p = &self.packages[*idx];
                format!("{}={}", p.name, p.version)
            }
        }
    }

    fn display_name(&self, name: NameId) -> impl Display + '_ {
        self.names[name.to_index()].as_str()
    }

    fn display_version_set(&self, version_set: VersionSetId) -> impl Display + '_ {
        match &self.version_sets[version_set.to_index()].1 {
            None => "*".to_string(),
            Some((op, v)) => {
                let sym = match op {
                    RelOp::Lt => "<<",
                    RelOp::Le => "<=",
                    RelOp::Eq => "=",
                    RelOp::Ge => ">=",
                    RelOp::Gt => ">>",
                };
                format!("{sym} {v}")
            }
        }
    }

    fn display_string(&self, string_id: StringId) -> impl Display + '_ {
        self.strings[string_id.to_index()].as_str()
    }

    fn version_set_name(&self, version_set: VersionSetId) -> NameId {
        self.version_sets[version_set.to_index()].0
    }

    fn solvable_name(&self, solvable: SolvableId) -> NameId {
        self.solvables[solvable.to_index()].0
    }

    fn version_sets_in_union(
        &self,
        version_set_union: VersionSetUnionId,
    ) -> impl Iterator<Item = VersionSetId> {
        self.unions[version_set_union.to_index()]
            .clone()
            .into_iter()
    }

    fn resolve_condition(&self, _condition: ConditionId) -> Condition {
        unreachable!("AptProvider does not emit conditional requirements")
    }
}

impl DependencyProvider for AptProvider {
    async fn filter_candidates(
        &self,
        candidates: &[SolvableId],
        version_set: VersionSetId,
        inverse: bool,
    ) -> Vec<SolvableId> {
        let (nid, op) = &self.version_sets[version_set.to_index()];
        let target_name = &self.names[nid.to_index()];
        candidates
            .iter()
            .copied()
            .filter(|&sid| {
                let matches = self.solvable_matches_constraint(sid, target_name, op);
                if inverse { !matches } else { matches }
            })
            .collect()
    }

    async fn get_candidates(&self, name: NameId) -> Option<Candidates<SolvableId>> {
        let pkg_name = &self.names[name.to_index()];
        let all = self.candidates_by_name.get(&name)?;
        let mut cands = Candidates {
            hint_dependencies_available: HintDependenciesAvailable::All,
            ..Candidates::default()
        };
        if self.excluded_names.contains(pkg_name) {
            for &sid in all {
                cands.excluded.push((sid, StringId::from_index(0)));
            }
            return Some(cands);
        }
        let mut eligible = Vec::with_capacity(all.len());
        for &sid in all {
            let real_name = match &self.solvables[sid.to_index()].1 {
                SolvableKind::Baseline { name, .. } => name.as_str(),
                SolvableKind::Available(idx) => self.packages[*idx].name.as_str(),
            };
            if self.is_real_package_excluded(real_name) {
                cands.excluded.push((sid, StringId::from_index(0)));
            } else {
                eligible.push(sid);
            }
        }
        cands.candidates = eligible;
        if let Some(&fav) = self.baseline_by_name.get(&name)
            && cands.candidates.contains(&fav)
        {
            cands.favored = Some(fav);
        }
        Some(cands)
    }

    async fn sort_candidates(&self, _solver: &SolverCache<Self>, solvables: &mut [SolvableId]) {
        solvables.sort_by(|&a, &b| {
            let ka = &self.solvables[a.to_index()].1;
            let kb = &self.solvables[b.to_index()].1;
            match (ka, kb) {
                // Strongly prefer already-installed ISO baseline packages (0 bytes download!).
                (SolvableKind::Baseline { .. }, SolvableKind::Available(_)) => Ordering::Less,
                (SolvableKind::Available(_), SolvableKind::Baseline { .. }) => Ordering::Greater,
                (SolvableKind::Available(ia), SolvableKind::Available(ib)) => {
                    compare_deb_versions(&self.packages[*ib].version, &self.packages[*ia].version)
                }
                _ => Ordering::Equal,
            }
        });
    }

    async fn get_dependencies(&self, solvable: SolvableId) -> Dependencies {
        match &self.solvables[solvable.to_index()].1 {
            // Baseline packages are already installed on the target Ubuntu ISO!
            SolvableKind::Baseline { .. } => Dependencies::Known(KnownDependencies::default()),
            SolvableKind::Available(idx) => {
                let mut reqs = Vec::new();
                for group in self.packages[*idx]
                    .pre_depends
                    .iter()
                    .chain(self.packages[*idx].depends.iter())
                {
                    if let Some(r) = self.lookup_requirement(group) {
                        reqs.push(r);
                    }
                }
                Dependencies::Known(KnownDependencies {
                    requirements: reqs,
                    constrains: Vec::new(),
                })
            }
        }
    }
}

/// Solve the minimal missing `.deb` closure for `requested_packages` given `baseline` packages
/// already present in the ISO and `available` repository packages, strictly excluding
/// [`EXCLUDED_APT_PACKAGES`].
pub fn solve_missing_debs(
    baseline: &BTreeMap<String, String>,
    available: Vec<DebPackage>,
    requested_packages: &[String],
) -> Result<Vec<DebPackage>, DownloadError> {
    solve_missing_debs_with_options(
        baseline,
        available,
        requested_packages,
        AptSolveOptions::default(),
    )
}

/// Like [`solve_missing_debs`] with explicit [`AptSolveOptions`] (e.g. `disallow_dkms` for
/// Linux To Go Secure Boot pre-signed NVIDIA LRM packages).
pub fn solve_missing_debs_with_options(
    baseline: &BTreeMap<String, String>,
    available: Vec<DebPackage>,
    requested_packages: &[String],
    opts: AptSolveOptions,
) -> Result<Vec<DebPackage>, DownloadError> {
    if requested_packages.is_empty() {
        return Ok(Vec::new());
    }
    let mut provider = AptProvider::new(baseline, available, EXCLUDED_APT_PACKAGES, opts);
    let mut root_reqs = Vec::new();
    for pkg in requested_packages {
        if EXCLUDED_APT_PACKAGES.contains(&pkg.as_str()) {
            continue;
        }
        let nid = provider.intern_name(pkg);
        let vs = provider.intern_version_set(nid, None);
        root_reqs.push(Requirement::Single(vs).into());
    }

    let problem = Problem::new().requirements(root_reqs);
    let mut solver = Solver::new(provider);
    let solved = solver.solve(problem).map_err(|err| match err {
        UnsolvableOrCancelled::Unsolvable(conflict) => DownloadError::Checksum(format!(
            "APT dependency resolution failed: {}",
            conflict.display_user_friendly(&solver)
        )),
        UnsolvableOrCancelled::Cancelled(_) => DownloadError::Cancelled,
    })?;

    let prov = solver.provider();
    let mut needed = Vec::new();
    let mut seen = BTreeSet::new();
    for sid in solved {
        if let SolvableKind::Available(idx) = prov.solvables[sid.to_index()].1 {
            let pkg = &prov.packages[idx];
            if seen.insert((pkg.name.clone(), pkg.version.clone())) {
                needed.push(pkg.clone());
            }
        }
    }
    needed.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.version.cmp(&b.version)));
    Ok(needed)
}

fn format_dep_groups(groups: &[Vec<DebConstraint>]) -> String {
    groups
        .iter()
        .map(|grp| {
            grp.iter()
                .map(|c| match &c.op {
                    None => c.name.clone(),
                    Some((op, v)) => {
                        let sym = match op {
                            RelOp::Lt => "<<",
                            RelOp::Le => "<=",
                            RelOp::Eq => "=",
                            RelOp::Ge => ">=",
                            RelOp::Gt => ">>",
                        };
                        format!("{} ({sym} {v})", c.name)
                    }
                })
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Render a self-contained local APT `Packages` + `Release` index for a flat `pool/*.deb`
/// directory inside `apt-local.sqfs` so `apt-get` installs offline with zero network calls.
pub fn write_local_apt_index(
    repo_root: &Path,
    debs: &[(DebPackage, String)],
) -> Result<(), DownloadError> {
    let mut packages_txt = String::new();
    for (pkg, rel_filename) in debs {
        packages_txt.push_str(&format!(
            "Package: {}\nVersion: {}\nArchitecture: {}\nFilename: {}\nSize: {}\nSHA256: {}\n",
            pkg.name, pkg.version, pkg.architecture, rel_filename, pkg.size, pkg.sha256
        ));
        if !pkg.pre_depends.is_empty() {
            packages_txt.push_str(&format!(
                "Pre-Depends: {}\n",
                format_dep_groups(&pkg.pre_depends)
            ));
        }
        if !pkg.depends.is_empty() {
            packages_txt.push_str(&format!("Depends: {}\n", format_dep_groups(&pkg.depends)));
        }
        if !pkg.provides.is_empty() {
            let prov_str = pkg
                .provides
                .iter()
                .map(|(n, v)| match v {
                    Some(ver) => format!("{n} (= {ver})"),
                    None => n.clone(),
                })
                .collect::<Vec<_>>()
                .join(", ");
            packages_txt.push_str(&format!("Provides: {prov_str}\n"));
        }
        packages_txt.push_str("Description: GoForLinux verified offline package\n\n");
    }

    let pkg_bytes = packages_txt.as_bytes();
    let pkg_sha = hex::encode(Sha256::digest(pkg_bytes));
    std::fs::write(repo_root.join("Packages"), pkg_bytes)?;

    let release_txt = format!(
        "Origin: GoForLinux-Local\n\
Label: GoForLinux-Local\n\
Suite: local\n\
Codename: local\n\
Architectures: amd64 all\n\
Description: GoForLinux host-verified offline APT vault\n\
SHA256:\n \
{pkg_sha} {} Packages\n",
        pkg_bytes.len()
    );
    std::fs::write(repo_root.join("Release"), release_txt.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpkg_version_ordering_handles_epochs_tildes_and_revisions() {
        assert_eq!(compare_deb_versions("1.0~beta1", "1.0"), Ordering::Less);
        assert_eq!(compare_deb_versions("1.0-1", "1.0-2"), Ordering::Less);
        assert_eq!(compare_deb_versions("1:0.1", "99.0"), Ordering::Greater);
        assert_eq!(
            compare_deb_versions("1.16.0-1ubuntu1", "1.16.0-1ubuntu1"),
            Ordering::Equal
        );
    }

    #[test]
    fn resolvo_solves_minimal_closure_skipping_baseline_and_excluding_snap_plugin() {
        let mut baseline = BTreeMap::new();
        baseline.insert("libc6".into(), "2.41-0ubuntu1".into());
        baseline.insert("libglib2.0-0t64".into(), "2.84.0-1".into());

        let index = "\
Package: flatpak
Architecture: amd64
Version: 1.16.0-1
Depends: libc6 (>= 2.38), libostree-1-1 (>= 2024.1)
Filename: pool/universe/f/flatpak/flatpak_1.16.0-1_amd64.deb
Size: 1200000
SHA256: 1111111111111111111111111111111111111111111111111111111111111111

Package: libostree-1-1
Architecture: amd64
Version: 2025.2-1
Depends: libc6 (>= 2.38), libglib2.0-0t64 (>= 2.80)
Filename: pool/universe/o/ostree/libostree-1-1_2025.2-1_amd64.deb
Size: 400000
SHA256: 2222222222222222222222222222222222222222222222222222222222222222

Package: gnome-software
Architecture: amd64
Version: 49.0-1
Depends: libc6 (>= 2.38), gnome-software-plugin-flatpak | gnome-software-plugin-snap
Filename: pool/main/g/gnome-software/gnome-software_49.0-1_amd64.deb
Size: 900000
SHA256: 3333333333333333333333333333333333333333333333333333333333333333

Package: gnome-software-plugin-flatpak
Architecture: amd64
Version: 49.0-1
Depends: flatpak (>= 1.16.0)
Filename: pool/universe/g/gnome-software/gnome-software-plugin-flatpak_49.0-1_amd64.deb
Size: 150000
SHA256: 4444444444444444444444444444444444444444444444444444444444444444

Package: gnome-software-plugin-snap
Architecture: amd64
Version: 49.0-1
Depends: libc6 (>= 2.38)
Filename: pool/main/g/gnome-software/gnome-software-plugin-snap_49.0-1_amd64.deb
Size: 140000
SHA256: 5555555555555555555555555555555555555555555555555555555555555555
";
        let available = parse_packages_index(index, "https://archive.ubuntu.com/ubuntu");
        let solved = solve_missing_debs(
            &baseline,
            available,
            &["gnome-software".into(), "flatpak".into()],
        )
        .unwrap();
        let names: Vec<&str> = solved.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "flatpak",
                "gnome-software",
                "gnome-software-plugin-flatpak",
                "libostree-1-1",
            ]
        );
        assert!(
            !names.contains(&"libc6"),
            "baseline packages must not be downloaded"
        );
        assert!(
            !names.contains(&"gnome-software-plugin-snap"),
            "Zero-Snap invariant: snap plugin must be excluded"
        );
    }

    #[test]
    fn baseline_inherits_t64_provides_and_enforces_debian_policy_7_5() {
        let mut baseline = BTreeMap::new();
        baseline.insert("libasound2t64".into(), "1.2.12-1ubuntu1".into());
        baseline.insert("virtual-unversioned-provider".into(), "9.0-1".into());

        let index = "\
Package: libasound2t64
Architecture: amd64
Version: 1.2.12-1ubuntu1
Provides: libasound2 (= 1.2.12-1ubuntu1)
Filename: pool/main/a/alsa-lib/libasound2t64_1.2.12-1ubuntu1_amd64.deb
Size: 400000
SHA256: 1111111111111111111111111111111111111111111111111111111111111111

Package: vendor-app
Architecture: amd64
Version: 1.0.0
Pre-Depends: libasound2 (>= 1.2.0)
Provides: custom-editor (= 1.0.0)
Filename: pool/main/v/vendor-app/vendor-app_1.0.0_amd64.deb
Size: 500000
SHA256: 2222222222222222222222222222222222222222222222222222222222222222

Package: virtual-unversioned-provider
Architecture: amd64
Version: 9.0-1
Provides: unversioned-cap
Filename: pool/main/v/v/v_9.0-1_amd64.deb
Size: 100
SHA256: 3333333333333333333333333333333333333333333333333333333333333333

Package: needs-versioned-cap
Architecture: amd64
Version: 1.0
Depends: unversioned-cap (>= 1.0)
Filename: pool/main/n/n/n_1.0_amd64.deb
Size: 100
SHA256: 4444444444444444444444444444444444444444444444444444444444444444
";
        let available = parse_packages_index(index, "https://archive.ubuntu.com/ubuntu");
        let solved = solve_missing_debs(&baseline, available.clone(), &["vendor-app".into()])
            .expect("baseline libasound2t64 must satisfy libasound2 (>= 1.2.0)");
        let names: Vec<&str> = solved.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["vendor-app"]);

        // Debian Policy §7.5: unversioned Provides MUST NOT satisfy a versioned Depends!
        assert!(
            solve_missing_debs(&baseline, available, &["needs-versioned-cap".into()]).is_err(),
            "unversioned Provides must not satisfy versioned Depends"
        );

        let tmp = tempfile::tempdir().unwrap();
        let pairs: Vec<(DebPackage, String)> = solved
            .into_iter()
            .map(|p| (p, "pool/vendor-app_1.0.0_amd64.deb".into()))
            .collect();
        write_local_apt_index(tmp.path(), &pairs).unwrap();
        let written = std::fs::read_to_string(tmp.path().join("Packages")).unwrap();
        assert!(written.contains("Pre-Depends: libasound2 (>= 1.2.0)"));
        assert!(written.contains("Provides: custom-editor (= 1.0.0)"));
    }

    #[test]
    fn disallow_dkms_picks_presigned_nvidia_lrm_and_signed_kernel_never_dkms() {
        // Real Ubuntu 26.04 version relationship: `nvidia-dkms-595-open` has higher version string
        // (595.112.07) than virtual provider `linux-modules-nvidia-595-open-generic` (7.0.0-56.56).
        // Exclusion MUST match real package names (not NameId) so the virtual LRM provider stays
        // solvable while real `nvidia-dkms-595-open`, `dkms`, and `linux-image-unsigned-*` are excluded.
        let mut baseline = BTreeMap::new();
        baseline.insert("linux-image-7.0.0-30-generic".into(), "7.0.0-30.30".into());
        let index = "\
Package: dkms
Architecture: all
Version: 3.1.5-1ubuntu1
Filename: pool/main/d/dkms/dkms_3.1.5_all.deb
Size: 60000
SHA256: 0000000000000000000000000000000000000000000000000000000000000001

Package: nvidia-dkms-595-open
Architecture: amd64
Version: 595.112.07-0ubuntu0.26.04.1
Depends: dkms (>= 3.0)
Filename: pool/restricted/n/nvidia-graphics-drivers-595-open/nvidia-dkms-595-open_595.112.07_amd64.deb
Size: 20000000
SHA256: 0000000000000000000000000000000000000000000000000000000000000002

Package: linux-image-unsigned-7.0.0-56-generic
Architecture: amd64
Version: 7.0.0-56.56
Filename: pool/main/l/linux/linux-image-unsigned-7.0.0-56-generic_7.0.0-56.56_amd64.deb
Size: 15000000
SHA256: 0000000000000000000000000000000000000000000000000000000000000003

Package: linux-image-7.0.0-56-generic
Architecture: amd64
Version: 7.0.0-56.56
Filename: pool/main/l/linux-signed/linux-image-7.0.0-56-generic_7.0.0-56.56_amd64.deb
Size: 15000000
SHA256: 0000000000000000000000000000000000000000000000000000000000000004

Package: linux-modules-nvidia-595-open-7.0.0-56-generic
Architecture: amd64
Version: 7.0.0-56.56
Depends: linux-image-7.0.0-56-generic | linux-image-unsigned-7.0.0-56-generic
Provides: nvidia-dkms-595-open (= 595.112.07-0ubuntu0.26.04.1)
Filename: pool/restricted/l/linux-restricted-modules/linux-modules-nvidia-595-open-7.0.0-56-generic_7.0.0-56.56_amd64.deb
Size: 18000000
SHA256: 0000000000000000000000000000000000000000000000000000000000000005

Package: linux-modules-nvidia-595-open-generic
Architecture: amd64
Version: 7.0.0-56.56
Depends: linux-modules-nvidia-595-open-7.0.0-56-generic (= 7.0.0-56.56)
Provides: nvidia-dkms-595-open (= 595.112.07-0ubuntu0.26.04.1)
Filename: pool/restricted/l/linux-restricted-modules/linux-modules-nvidia-595-open-generic_7.0.0-56.56_amd64.deb
Size: 8000
SHA256: 0000000000000000000000000000000000000000000000000000000000000006

Package: nvidia-driver-595-open
Architecture: amd64
Version: 595.112.07-0ubuntu0.26.04.1
Depends: nvidia-dkms-595-open (>= 595.112.07)
Filename: pool/restricted/n/nvidia-graphics-drivers-595-open/nvidia-driver-595-open_595.112.07_amd64.deb
Size: 500000
SHA256: 0000000000000000000000000000000000000000000000000000000000000007
";
        let available = parse_packages_index(index, "https://archive.ubuntu.com/ubuntu");
        let solved = solve_missing_debs_with_options(
            &baseline,
            available,
            &[
                "linux-modules-nvidia-595-open-generic".into(),
                "nvidia-driver-595-open".into(),
            ],
            AptSolveOptions {
                disallow_dkms: true,
            },
        )
        .expect("pre-signed LRM provider must satisfy nvidia-dkms-595-open");

        let names: Vec<&str> = solved.iter().map(|p| p.name.as_str()).collect();
        assert!(names.contains(&"linux-modules-nvidia-595-open-generic"));
        assert!(names.contains(&"linux-modules-nvidia-595-open-7.0.0-56-generic"));
        assert!(names.contains(&"linux-image-7.0.0-56-generic"));
        assert!(names.contains(&"nvidia-driver-595-open"));
        assert!(!names.contains(&"nvidia-dkms-595-open"));
        assert!(!names.contains(&"dkms"));
        assert!(!names.contains(&"linux-image-unsigned-7.0.0-56-generic"));
    }
}
