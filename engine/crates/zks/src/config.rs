//! Host memory configuration (F-48, 0.2.0).
//!
//! The host memory manager is always part of the host; its interface is a
//! host-scoped config file with two budgets (`ram` and explicit disk `scratch`)
//! plus the scratch directory, all host-only and never part of a receipt.
//!
//! Config resolution precedence (highest wins):
//!   1. `--config <path>`
//!   2. project `.zksandbox/config.toml` (nearest ancestor of cwd)
//!   3. user `~/.zksandbox/config.toml`
//!   4. built-in defaults (`ram=1g`, `scratch=2g`, `scratch_dir=~/.zksandbox/tmp`)
//!
//! `--ram`/`--scratch` override the resolved budgets per run. The parser
//! accepts the small TOML subset needed for `[memory]` (`key = "value"` lines
//! and `#` comments) so the CLI stays dependency-free.

use std::path::{Path, PathBuf};

pub const DEFAULT_RAM_BYTES: u64 = 1 << 30;
pub const DEFAULT_SCRATCH_BYTES: u64 = 2 << 30;
pub const TEMPLATE: &str = "\
# zksandbox host memory configuration (zone: host; never part of a receipt).
# Zero config works: defaults are ram = \"1g\", scratch = \"2g\".
# Low-memory example: ram = \"512m\", scratch = \"2g\".
[memory]
# RAM budget served by the host memory manager (default 1g).
# ram = \"1g\"
# Explicit disk scratch budget (default 2g; \"0\" disables spilling = pure RAM).
# scratch = \"2g\"
# Scratch directory; must be on a real disk, not tmpfs (default ~/.zksandbox/tmp).
# scratch_dir = \"~/.zksandbox/tmp\"
";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Default,
    Flag(&'static str),
    File(PathBuf),
}

impl Source {
    pub fn label(&self) -> String {
        match self {
            Source::Default => "default".to_string(),
            Source::Flag(flag) => format!("flag {flag}"),
            Source::File(path) => format!("file {}", path.display()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedMemoryConfig {
    pub ram_bytes: u64,
    pub ram_source: Source,
    pub scratch_bytes: u64,
    pub scratch_source: Source,
    pub scratch_dir: PathBuf,
    pub scratch_dir_source: Source,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overrides {
    pub config_path: Option<String>,
    pub ram_bytes: Option<u64>,
    pub scratch_bytes: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileMemory {
    ram: Option<u64>,
    scratch: Option<u64>,
    scratch_dir: Option<PathBuf>,
}

/// Parse a size accepted by config/flags: decimal bytes or an integer with a
/// binary `k`/`m`/`g` suffix (case-insensitive). Rejects signs, decimals, and
/// overflow.
pub fn parse_size(text: &str) -> Result<u64, String> {
    let s = text.trim();
    if s.is_empty() {
        return Err("size is empty".to_string());
    }
    let digits_end = s
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(s.len());
    if digits_end == 0 {
        return Err(format!(
            "invalid size {text:?}: expected bytes or an integer with k/m/g suffix"
        ));
    }
    let number: u64 = s[..digits_end]
        .parse()
        .map_err(|_| format!("invalid size {text:?}: number out of range"))?;
    let suffix = s[digits_end..].trim().to_ascii_lowercase();
    let mult: u64 = match suffix.as_str() {
        "" | "b" => 1,
        "k" | "kb" => 1 << 10,
        "m" | "mb" => 1 << 20,
        "g" | "gb" => 1 << 30,
        _ => {
            return Err(format!(
                "invalid size {text:?}: suffix must be k/m/g or bytes"
            ));
        }
    };
    number
        .checked_mul(mult)
        .ok_or_else(|| format!("invalid size {text:?}: overflows u64"))
}

fn home_dir() -> Result<PathBuf, String> {
    match std::env::var_os("HOME") {
        Some(h) if !h.is_empty() => Ok(PathBuf::from(h)),
        _ => Err("cannot determine home directory (HOME is unset)".to_string()),
    }
}

fn expand_tilde(raw: &str) -> Result<PathBuf, String> {
    if raw == "~" {
        return home_dir();
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return Ok(home_dir()?.join(rest));
    }
    if raw.starts_with('~') {
        return Err(format!(
            "invalid scratch_dir {raw:?}: only ~ and ~/... are supported"
        ));
    }
    Ok(PathBuf::from(raw))
}

fn strip_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (i, ch) in line.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                '#' => return &line[..i],
                _ => {}
            }
        }
    }
    line
}

fn parse_toml_string(value: &str) -> Result<String, String> {
    let bytes = value.as_bytes();
    if bytes.len() < 2 {
        return Err(format!("expected a quoted string, got {value:?}"));
    }
    let quote = bytes[0];
    if quote != b'"' && quote != b'\'' {
        return Err(format!("expected a quoted string, got {value:?}"));
    }
    if bytes[bytes.len() - 1] != quote {
        return Err(format!("unterminated string {value:?}"));
    }
    let inner = &value[1..value.len() - 1];
    if quote == b'\'' {
        // Literal string: no escapes. Reject embedded single quote by simple
        // character scan (any inner quote means malformed concatenation).
        if inner.contains('\'') {
            return Err(format!("malformed string {value:?}"));
        }
        return Ok(inner.to_string());
    }
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            return Err(format!("malformed string {value:?}"));
        }
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let Some(esc) = chars.next() else {
            return Err(format!("malformed escape in {value:?}"));
        };
        match esc {
            '"' => out.push('"'),
            '\\' => out.push('\\'),
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            other => {
                return Err(format!("unsupported escape \\{other} in {value:?}"));
            }
        }
    }
    Ok(out)
}

/// Parse one config file's `[memory]` subset. Unknown sections/keys, malformed
/// values, and duplicate keys are errors (typos must not be silently ignored).
pub fn parse_config_file(text: &str) -> Result<FileMemory, String> {
    let mut out = FileMemory::default();
    let mut section: Option<String> = None;
    let mut seen_memory = false;
    for (idx, raw_line) in text.lines().enumerate() {
        let lineno = idx + 1;
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') {
                return Err(format!("line {lineno}: malformed section header {line:?}"));
            }
            let name = line[1..line.len() - 1].trim();
            if name != "memory" {
                return Err(format!(
                    "line {lineno}: unsupported section [{name}] (only [memory] is supported)"
                ));
            }
            if seen_memory {
                return Err(format!("line {lineno}: duplicate [memory] section"));
            }
            seen_memory = true;
            section = Some("memory".to_string());
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("line {lineno}: expected key = \"value\""));
        };
        if section.as_deref() != Some("memory") {
            return Err(format!(
                "line {lineno}: key {:?} appears before [memory]",
                key.trim()
            ));
        }
        let key = key.trim();
        let value = value.trim();
        let parsed = parse_toml_string(value)
            .map_err(|e| format!("line {lineno}: {key}: {e}"))?;
        match key {
            "ram" => {
                if out.ram.is_some() {
                    return Err(format!("line {lineno}: duplicate key ram"));
                }
                out.ram = Some(
                    parse_size(&parsed)
                        .map_err(|e| format!("line {lineno}: ram: {e}"))?,
                );
            }
            "scratch" => {
                if out.scratch.is_some() {
                    return Err(format!("line {lineno}: duplicate key scratch"));
                }
                out.scratch = Some(
                    parse_size(&parsed)
                        .map_err(|e| format!("line {lineno}: scratch: {e}"))?,
                );
            }
            "scratch_dir" => {
                if out.scratch_dir.is_some() {
                    return Err(format!("line {lineno}: duplicate key scratch_dir"));
                }
                if parsed.is_empty() {
                    return Err(format!("line {lineno}: scratch_dir must not be empty"));
                }
                out.scratch_dir = Some(
                    expand_tilde(&parsed)
                        .map_err(|e| format!("line {lineno}: scratch_dir: {e}"))?,
                );
            }
            other => {
                return Err(format!(
                    "line {lineno}: unknown key {other:?} in [memory] (expected ram, scratch, scratch_dir)"
                ));
            }
        }
    }
    Ok(out)
}

fn nearest_project_config() -> Result<Option<PathBuf>, String> {
    let cwd = std::env::current_dir()
        .map_err(|e| format!("cannot determine current directory for config resolution: {e}"))?;
    for dir in cwd.ancestors() {
        let candidate = dir.join(".zksandbox").join("config.toml");
        if candidate.is_file() {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

fn read_config(path: &Path) -> Result<FileMemory, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read config {}: {e}", path.display()))?;
    parse_config_file(&text)
        .map_err(|e| format!("invalid config {}: {e}", path.display()))
}

/// Resolve the effective host memory config using the precedence
/// `--config` > project `.zksandbox/config.toml` (nearest ancestor) > user
/// `~/.zksandbox/config.toml` > defaults, then apply per-run `--ram`/
/// `--scratch` overrides.
pub fn resolve(overrides: &Overrides) -> Result<ResolvedMemoryConfig, String> {
    let selected_file: Option<PathBuf> = if let Some(path) = overrides.config_path.as_deref() {
        let p = PathBuf::from(path);
        if !p.is_file() {
            return Err(format!(
                "cannot read --config {}: file does not exist or is not a file",
                p.display()
            ));
        }
        Some(p)
    } else if let Some(project) = nearest_project_config()? {
        Some(project)
    } else {
        let user = home_dir()?.join(".zksandbox").join("config.toml");
        if user.is_file() { Some(user) } else { None }
    };

    let file = match selected_file.as_deref() {
        Some(path) => read_config(path)?,
        None => FileMemory::default(),
    };

    let default_dir = home_dir()?.join(".zksandbox").join("tmp");

    let (mut ram_bytes, mut ram_source) = match file.ram {
        Some(v) => (v, Source::File(selected_file.clone().unwrap())),
        None => (DEFAULT_RAM_BYTES, Source::Default),
    };
    let (mut scratch_bytes, mut scratch_source) = match file.scratch {
        Some(v) => (v, Source::File(selected_file.clone().unwrap())),
        None => (DEFAULT_SCRATCH_BYTES, Source::Default),
    };
    let (scratch_dir, scratch_dir_source) = match file.scratch_dir {
        Some(v) => (v, Source::File(selected_file.clone().unwrap())),
        None => (default_dir, Source::Default),
    };

    if let Some(v) = overrides.ram_bytes {
        ram_bytes = v;
        ram_source = Source::Flag("--ram");
    }
    if let Some(v) = overrides.scratch_bytes {
        scratch_bytes = v;
        scratch_source = Source::Flag("--scratch");
    }
    if ram_bytes == 0 {
        return Err("invalid host memory config: ram must be greater than 0".to_string());
    }
    ram_bytes
        .checked_add(scratch_bytes)
        .ok_or_else(|| "invalid host memory config: ram + scratch overflows u64".to_string())?;
    Ok(ResolvedMemoryConfig {
        ram_bytes,
        ram_source,
        scratch_bytes,
        scratch_source,
        scratch_dir,
        scratch_dir_source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sizes() {
        assert_eq!(parse_size("0").unwrap(), 0);
        assert_eq!(parse_size("1024").unwrap(), 1024);
        assert_eq!(parse_size("1k").unwrap(), 1024);
        assert_eq!(parse_size("512M").unwrap(), 512 << 20);
        assert_eq!(parse_size("2g").unwrap(), 2 << 30);
        assert_eq!(parse_size("1gb").unwrap(), 1 << 30);
        for bad in ["", "-1", "1.5g", "g", "1x", "18446744073709551616"] {
            assert!(parse_size(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn parses_memory_section_and_rejects_malformed() {
        let f = parse_config_file(
            "# comment\n[memory]\nram = \"512m\" # low memory\nscratch = '0'\nscratch_dir = \"/tmp/zks scratch\"\n",
        )
        .unwrap();
        assert_eq!(f.ram, Some(512 << 20));
        assert_eq!(f.scratch, Some(0));
        assert_eq!(f.scratch_dir, Some(PathBuf::from("/tmp/zks scratch")));
        assert_eq!(parse_config_file("").unwrap(), FileMemory::default());

        for bad in [
            "ram = \"1g\"\n",
            "[image]\nram = \"1g\"\n",
            "[memory]\nram = \"1g\"\nram = \"2g\"\n",
            "[memory]\nram = 1g\n",
            "[memory]\nram = \"1x\"\n",
            "[memory]\nram = \"1g\"\nscratch_dir = \"~bob/x\"\n",
            "[memory]\nunknown = \"1\"\n",
            "[memory]\nram = \"1g\"\n[memory]\n",
        ] {
            assert!(parse_config_file(bad).is_err(), "should reject {bad:?}");
        }
    }
}
