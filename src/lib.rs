//! mk-build-deps(1)-compatible build-dependency installer.
//!
//! Reads a Debian source `debian/control` file, extracts
//! `Build-Depends` / `Build-Depends-Indep`, resolves alternatives,
//! version constraints, architecture qualifiers (`[amd64]`,
//! `[!arm64]`, `[linux-any]`), profile restrictions (`<nocheck>`,
//! `<!nocheck>`), and `:any`/`:native` multi-arch suffixes, then
//! produces the package list and the `apt-get`/`aptitude` install
//! command line — the same job `mk-build-deps` performs for
//! `dpkg-buildpackage` workflows.
#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::fmt;

/// Errors produced by control-file parsing and resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MbdError {
    /// No `Source` stanza found in the control file.
    NoSourceStanza,
    /// Malformed field line (no `Field:` prefix, bad continuation).
    BadField(usize, String),
    /// A dependency entry could not be parsed at all.
    BadDependency(String),
}

impl fmt::Display for MbdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MbdError::NoSourceStanza => write!(f, "no Source stanza in control file"),
            MbdError::BadField(line, text) => write!(f, "line {}: bad field {:?}", line + 1, text),
            MbdError::BadDependency(d) => write!(f, "unparseable dependency: {d}"),
        }
    }
}

impl std::error::Error for MbdError {}

// ---------------------------------------------------------------------
// deb822 control parsing
// ---------------------------------------------------------------------

/// A parsed deb822 stanza: ordered field names → values (unfolded).
#[derive(Debug, Clone, Default)]
pub struct Stanza {
    /// Field name → unfolded value. Order preserved via `order`.
    pub fields: Vec<(String, String)>,
}

impl Stanza {
    /// First value for `field` (case-insensitive), if present.
    pub fn get(&self, field: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(field))
            .map(|(_, v)| v.as_str())
    }
}

/// Parse a deb822 control file into stanzas (blank-line separated).
/// Continuation lines (leading space/tab) append to the previous field.
pub fn parse_control(text: &str) -> Result<Vec<Stanza>, MbdError> {
    let mut stanzas = Vec::new();
    let mut cur = Stanza::default();
    let mut last_field: Option<usize> = None;
    for (i, raw) in text.lines().enumerate() {
        if raw.trim().is_empty() {
            if !cur.fields.is_empty() {
                stanzas.push(std::mem::take(&mut cur));
            }
            last_field = None;
            continue;
        }
        if raw.starts_with(' ') || raw.starts_with('\t') {
            // continuation of previous field
            match last_field {
                Some(idx) => {
                    let v = cur.fields[idx].1.clone();
                    cur.fields[idx].1 = format!("{} {}", v, raw.trim());
                }
                None => return Err(MbdError::BadField(i, raw.to_string())),
            }
            continue;
        }
        match raw.split_once(':') {
            Some((k, v)) if !k.trim().is_empty() => {
                cur.fields
                    .push((k.trim().to_string(), v.trim().to_string()));
                last_field = Some(cur.fields.len() - 1);
            }
            _ => return Err(MbdError::BadField(i, raw.to_string())),
        }
    }
    if !cur.fields.is_empty() {
        stanzas.push(cur);
    }
    Ok(stanzas)
}

/// The source stanza of a control file (has `Source:` and no `Package:`).
pub fn source_stanza(stanzas: &[Stanza]) -> Result<&Stanza, MbdError> {
    stanzas
        .iter()
        .find(|s| s.get("Source").is_some() && s.get("Package").is_none())
        .ok_or(MbdError::NoSourceStanza)
}

// ---------------------------------------------------------------------
// dependency parsing
// ---------------------------------------------------------------------

/// Version relation operator in a dependency constraint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    /// `<<`
    StrictlyEarlier,
    /// `<=`
    EarlierOrEqual,
    /// `=`
    Exactly,
    /// `>=`
    LaterOrEqual,
    /// `>>`
    StrictlyLater,
    /// `<!` (not earlier — rare)
    NotEarlier,
    /// no constraint
    Any,
}

/// One alternative inside a dependency (`name`, optional constraint).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alternative {
    /// Package name (without `:any`/`:native`).
    pub name: String,
    /// Version relation, if specified.
    pub relation: Relation,
    /// Version string, if specified.
    pub version: Option<String>,
    /// `:any` — any architecture's package satisfies.
    pub arch_any: bool,
    /// `:native` — must match the build architecture.
    pub arch_native: bool,
    /// `[arch-list]` qualifier tokens (`amd64`, `!arm64`, `linux-any`).
    pub arches: Vec<String>,
    /// `<profile>` / `<!profile>` restrictions.
    pub profiles: Vec<(bool, String)>, // (negated, name)
    /// `${var}` substitution — cannot be resolved statically.
    pub is_variable: bool,
}

/// A full dependency entry: ordered alternatives (first match wins).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    /// Alternatives in preference order.
    pub alts: Vec<Alternative>,
}

fn split_top_level_commas(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// Extract trailing `[ ... ]` and `< ... >` qualifier groups.
fn take_trailing_qualifiers(s: &str) -> (String, Vec<String>, Vec<(bool, String)>) {
    let mut rest = s.trim().to_string();
    let mut arches_rev = Vec::new();
    let mut profiles_rev = Vec::new();
    loop {
        if rest.ends_with(']') {
            if let Some(open) = rest.rfind('[') {
                let inner = rest[open + 1..rest.len() - 1].trim().to_string();
                arches_rev.push(inner);
                rest = rest[..open].trim().to_string();
                continue;
            }
        }
        if rest.ends_with('>') {
            if let Some(open) = rest.rfind('<') {
                let inner = rest[open + 1..rest.len() - 1].trim().to_string();
                let neg = inner.starts_with('!');
                profiles_rev.push((neg, inner.trim_start_matches('!').to_string()));
                rest = rest[..open].trim().to_string();
                continue;
            }
        }
        break;
    }
    arches_rev.reverse();
    profiles_rev.reverse();
    (rest, arches_rev, profiles_rev)
}

/// Parse one alternative token (no `|` at top level).
fn parse_alternative(tok: &str) -> Result<Alternative, MbdError> {
    let (mut rest, arches, profiles) = take_trailing_qualifiers(tok);
    let mut arch_any = false;
    let mut arch_native = false;
    for suffix in [":any", ":native"] {
        if rest.ends_with(suffix) {
            if suffix == ":any" {
                arch_any = true;
            } else {
                arch_native = true;
            }
            rest = rest[..rest.len() - suffix.len()].trim().to_string();
        }
    }
    // version constraint: first parenthesized group after the name
    let (name, relation, version) = match rest.find('(') {
        Some(op) if rest.ends_with(')') => {
            let name = rest[..op].trim().to_string();
            let inner = rest[op + 1..rest.len() - 1].trim();
            let (rel, ver) = split_relation(inner);
            (name, rel, ver)
        }
        _ => (rest.trim().to_string(), Relation::Any, None),
    };
    if name.is_empty() {
        return Err(MbdError::BadDependency(tok.to_string()));
    }
    let is_variable = name.starts_with("${") && name.ends_with('}');
    Ok(Alternative {
        name,
        relation,
        version,
        arch_any,
        arch_native,
        arches: arches
            .into_iter()
            .flat_map(|g| {
                g.split_whitespace()
                    .map(|t| t.trim_start_matches('[').trim_end_matches(']').to_string())
                    .collect::<Vec<_>>()
            })
            .collect(),
        profiles,
        is_variable,
    })
}

/// Split `(>= 1.0)`-style inner text into relation + version.
fn split_relation(inner: &str) -> (Relation, Option<String>) {
    for (sym, rel) in [
        ("<<", Relation::StrictlyEarlier),
        ("<=", Relation::EarlierOrEqual),
        (">=", Relation::LaterOrEqual),
        (">>", Relation::StrictlyLater),
        ("=", Relation::Exactly),
        ("<!", Relation::NotEarlier),
    ] {
        if let Some(rest) = inner.strip_prefix(sym) {
            let v = rest.trim();
            return (
                rel,
                if v.is_empty() {
                    None
                } else {
                    Some(v.to_string())
                },
            );
        }
    }
    // bare version means "="
    let v = inner.trim();
    if v.is_empty() {
        (Relation::Any, None)
    } else {
        (Relation::Exactly, Some(v.to_string()))
    }
}

/// Index of the `)` matching the `(` at `s[0]`, or None.
fn matching_paren(s: &str) -> Option<usize> {
    if !s.starts_with('(') {
        return None;
    }
    let mut depth = 0i32;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Split alternative text on top-level `|` into parsed alternatives.
fn parse_alternatives(inner: &str) -> Result<Vec<Alternative>, MbdError> {
    let mut alts = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in inner.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            '|' if depth == 0 => {
                let t = cur.trim();
                if !t.is_empty() {
                    alts.push(parse_alternative(t)?);
                }
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    let t = cur.trim();
    if !t.is_empty() {
        alts.push(parse_alternative(t)?);
    }
    Ok(alts)
}

/// Parse a Build-Depends field value into dependencies.
pub fn parse_depends(value: &str) -> Result<Vec<Dependency>, MbdError> {
    let mut out = Vec::new();
    for entry in split_top_level_commas(value) {
        if entry.is_empty() {
            continue;
        }
        let mut alts;
        if entry.starts_with('(') {
            if let Some(close) = matching_paren(&entry) {
                let suffix = entry[close + 1..].trim();
                if !suffix.is_empty() {
                    // `(a | b) [arch] <prof>` — group qualifiers apply to
                    // every alternative in the group.
                    let (rest2, arches, profiles) = take_trailing_qualifiers(suffix);
                    if !rest2.trim().is_empty() {
                        return Err(MbdError::BadDependency(entry.clone()));
                    }
                    alts = parse_alternatives(&entry[1..close])?;
                    for a in &mut alts {
                        for g in &arches {
                            a.arches.extend(
                                g.split_whitespace()
                                    .map(|t| t.trim_matches(|c| c == '[' || c == ']').to_string()),
                            );
                        }
                        a.profiles.extend(profiles.iter().cloned());
                    }
                } else {
                    alts = parse_alternatives(&entry[1..close])?;
                }
            } else {
                return Err(MbdError::BadDependency(entry.clone()));
            }
        } else {
            alts = parse_alternatives(&entry)?;
        }
        if alts.is_empty() {
            return Err(MbdError::BadDependency(entry));
        }
        out.push(Dependency { alts });
    }
    Ok(out)
}

// ---------------------------------------------------------------------
// arch / profile matching
// ---------------------------------------------------------------------

/// Does an architecture qualifier token match `arch`?
/// Handles exact names, `any`, `native` (→ build arch), `!` negation,
/// and `<os>-any` wildcards via a small Debian arch→os table.
pub fn arch_token_matches(token: &str, arch: &str) -> bool {
    let token = token.trim();
    if token.is_empty() {
        return true;
    }
    if let Some(neg) = token.strip_prefix('!') {
        return !arch_token_matches(neg, arch);
    }
    if token == "any" || token == arch {
        return true;
    }
    if let Some(os) = token.strip_suffix("-any") {
        return arch_os(arch) == Some(os);
    }
    false
}

/// OS family for a Debian architecture (small table; unknown → None).
pub fn arch_os(arch: &str) -> Option<&'static str> {
    Some(match arch {
        "amd64" | "i386" | "arm64" | "armhf" | "armel" | "ppc64el" | "ppc64" | "s390x"
        | "riscv64" | "loong64" | "mips64el" | "mipsel" => "linux",
        "kfreebsd-amd64" | "kfreebsd-i386" | "kfreebsd-arm64" => "kfreebsd",
        "hurd-i386" => "hurd",
        "darwin-amd64" | "darwin-arm64" => "darwin",
        _ => return None,
    })
}

/// Is an alternative applicable for `arch` + active `profiles`?
pub fn alt_applicable(alt: &Alternative, arch: &str, profiles: &BTreeSet<String>) -> bool {
    if alt.is_variable {
        return false;
    }
    // arch qualifier: all tokens must... Debian semantics — the list is
    // OR'd for positive tokens, but a leading `!` negates. Treat the
    // bracket content as space-separated alternatives.
    if !alt.arches.is_empty() {
        // split stored group tokens further (we flattened whitespace already)
        let ok = alt.arches.iter().any(|t| arch_token_matches(t, arch));
        if !ok {
            return false;
        }
    }
    for (neg, prof) in &alt.profiles {
        let active = profiles.contains(prof);
        // `<p>` = needed only while p is INACTIVE; `<!p>` = only while
        // p is ACTIVE. Exclude when negation state disagrees.
        if *neg != active {
            return false;
        }
    }
    true
}

/// Resolve the effective package list for a control file.
///
/// `arch` is the build architecture (e.g. `amd64`), `profiles` the
/// active build-profile restrictions (e.g. `nocheck`). For each
/// dependency, alternatives are filtered by applicability and the
/// first surviving alternative's package name is emitted, deduplicated
/// in order. Version constraints are dropped — the archive resolves
/// them (same as upstream mk-build-deps).
pub fn build_deps(
    control_text: &str,
    arch: &str,
    profiles: &BTreeSet<String>,
) -> Result<Vec<String>, MbdError> {
    let stanzas = parse_control(control_text)?;
    let src = source_stanza(&stanzas)?;
    let mut fields: Vec<&str> = Vec::new();
    for f in ["Build-Depends", "Build-Depends-Indep"] {
        if let Some(v) = src.get(f) {
            fields.push(v);
        }
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for v in fields {
        for dep in parse_depends(v)? {
            for alt in &dep.alts {
                if alt_applicable(alt, arch, profiles) {
                    if seen.insert(alt.name.clone()) {
                        out.push(alt.name.clone());
                    }
                    break; // first applicable alternative wins
                }
            }
        }
    }
    Ok(out)
}

/// Tool used to install resolved packages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// `apt-get install -y --no-install-recommends`
    AptGet,
    /// `aptitude install -y --without-recommends`
    Aptitude,
}

impl Tool {
    /// Parse `--tool=` value.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "apt-get" | "apt" => Some(Tool::AptGet),
            "aptitude" => Some(Tool::Aptitude),
            _ => None,
        }
    }

    /// The install argv for a package list (excluding argv[0] prog name
    /// conventions — the vector IS the full command).
    pub fn argv(self, pkgs: &[String]) -> Vec<String> {
        let mut v: Vec<String> = match self {
            Tool::AptGet => vec![
                "apt-get".into(),
                "install".into(),
                "-y".into(),
                "--no-install-recommends".into(),
            ],
            Tool::Aptitude => vec![
                "aptitude".into(),
                "install".into(),
                "-y".into(),
                "--without-recommends".into(),
            ],
        };
        v.extend(pkgs.iter().cloned());
        v
    }
}

/// Full pipeline: control text → install argv.
pub fn install_argv(
    control_text: &str,
    arch: &str,
    profiles: &BTreeSet<String>,
    tool: Tool,
) -> Result<Vec<String>, MbdError> {
    let pkgs = build_deps(control_text, arch, profiles)?;
    Ok(tool.argv(&pkgs))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profiles(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    const CONTROL: &str = "Source: foo\nSection: devel\nPriority: optional\nBuild-Depends: debhelper-compat (= 13),\n\tcargo:native, libssl-dev | libressl-dev [amd64],\n\tcmake <nocheck>, ${misc:Depends}\nBuild-Depends-Indep: texlive-latex-base | texlive-latex-recommended\n\nPackage: foo\nArchitecture: any\n";

    #[test]
    fn parses_source_stanza() {
        let stanzas = parse_control(CONTROL).unwrap();
        assert_eq!(stanzas.len(), 2);
        let src = source_stanza(&stanzas).unwrap();
        assert_eq!(src.get("Source"), Some("foo"));
        assert!(src
            .get("Build-Depends")
            .unwrap()
            .contains("debhelper-compat"));
    }

    #[test]
    fn resolves_build_deps() {
        let pkgs = build_deps(CONTROL, "amd64", &profiles(&[])).unwrap();
        assert_eq!(
            pkgs,
            vec![
                "debhelper-compat".to_string(),
                "cargo".to_string(),
                "libssl-dev".to_string(),
                "cmake".to_string(),
                "texlive-latex-base".to_string()
            ]
        );
        // ${misc:Depends} variable dep is skipped
        assert!(!pkgs.iter().any(|p| p.contains("misc")));
    }

    #[test]
    fn arch_qualifier_filters_alternative() {
        let c = "Source: x\nBuild-Depends: libfoo-dev [amd64] | libbar-dev [arm64]\n";
        // on arm64 the [amd64] alternative is excluded → second wins
        let pkgs = build_deps(c, "arm64", &profiles(&[])).unwrap();
        assert_eq!(pkgs, vec!["libbar-dev".to_string()]);
        let pkgs = build_deps(c, "amd64", &profiles(&[])).unwrap();
        assert_eq!(pkgs, vec!["libfoo-dev".to_string()]);
    }

    #[test]
    fn profile_restriction() {
        let with = build_deps(CONTROL, "amd64", &profiles(&["nocheck"])).unwrap();
        assert!(!with.contains(&"cmake".to_string()));
        let without = build_deps(CONTROL, "amd64", &profiles(&[])).unwrap();
        assert!(without.contains(&"cmake".to_string()));
    }

    #[test]
    fn arch_token_matching() {
        assert!(arch_token_matches("amd64", "amd64"));
        assert!(arch_token_matches("any", "riscv64"));
        assert!(arch_token_matches("linux-any", "arm64"));
        assert!(!arch_token_matches("linux-any", "hurd-i386"));
        assert!(!arch_token_matches("!amd64", "amd64"));
        assert!(arch_token_matches("!amd64", "arm64"));
    }

    #[test]
    fn dep_parsing_forms() {
        let deps =
            parse_depends("foo (>= 1.0) [amd64] <nocheck>, bar:any | baz, qux <!cross>").unwrap();
        assert_eq!(deps.len(), 3);
        assert_eq!(deps[0].alts[0].name, "foo");
        assert_eq!(deps[0].alts[0].relation, Relation::LaterOrEqual);
        assert_eq!(deps[0].alts[0].version.as_deref(), Some("1.0"));
        assert_eq!(deps[0].alts[0].arches, vec!["amd64".to_string()]);
        assert_eq!(
            deps[0].alts[0].profiles,
            vec![(false, "nocheck".to_string())]
        );
        assert_eq!(deps[1].alts.len(), 2);
        assert!(deps[1].alts[0].arch_any);
        assert_eq!(deps[2].alts[0].profiles, vec![(true, "cross".to_string())]);
    }

    #[test]
    fn wrapped_alternatives() {
        let deps = parse_depends("(foo | bar) [amd64]").unwrap();
        assert_eq!(deps[0].alts.len(), 2);
        // trailing [amd64] applies to the group → both alternatives carry it
        assert!(deps[0]
            .alts
            .iter()
            .all(|a| a.arches == vec!["amd64".to_string()]));
    }

    #[test]
    fn install_argv_apt() {
        let argv = install_argv(CONTROL, "amd64", &profiles(&[]), Tool::AptGet).unwrap();
        assert_eq!(
            argv,
            vec![
                "apt-get",
                "install",
                "-y",
                "--no-install-recommends",
                "debhelper-compat",
                "cargo",
                "libssl-dev",
                "cmake",
                "texlive-latex-base"
            ]
        );
    }

    #[test]
    fn install_argv_aptitude() {
        let argv = install_argv(CONTROL, "amd64", &profiles(&[]), Tool::Aptitude).unwrap();
        assert_eq!(argv[0], "aptitude");
        assert!(argv.contains(&"--without-recommends".to_string()));
    }

    #[test]
    fn no_source_stanza_errors() {
        assert_eq!(
            build_deps("Package: x\nArchitecture: any\n", "amd64", &profiles(&[])),
            Err(MbdError::NoSourceStanza)
        );
    }

    #[test]
    fn dedup_across_fields() {
        let c = "Source: x\nBuild-Depends: foo,\n\tbar\nBuild-Depends-Indep: foo, baz\n";
        let pkgs = build_deps(c, "amd64", &profiles(&[])).unwrap();
        assert_eq!(
            pkgs,
            vec!["foo".to_string(), "bar".to_string(), "baz".to_string()]
        );
    }
}
