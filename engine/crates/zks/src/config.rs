//! Host configuration (F-48 budgets + F-53 wall-clock timeout).
//!
//! The host memory manager is always part of the host; its interface is a
//! host-scoped config file with two budgets (`ram` and explicit disk `scratch`)
//! plus the scratch directory, all host-only and never part of a receipt.
//! `[run] timeout` adds an optional host wall-clock guard for run/prove/prerun
//! (default 300s; 0 disables), also host-only and never part of a receipt.
//!
//! Config resolution precedence (highest wins):
//!   1. `--config <path>`
//!   2. project `.zksandbox/config.toml` (nearest ancestor of cwd)
//!   3. user `~/.zksandbox/config.toml`
//!   4. built-in defaults (`ram=1g`, `scratch=2g`, `scratch_dir=~/.zksandbox/tmp`,
//!      `[run] timeout=300s`)
//!
//! `--ram`/`--scratch`/`--timeout` override the resolved settings per run. The
//! parser accepts the small TOML subset needed for `[memory]`/`[run]`/`[image]`
//! (`key = "value"` lines and `#` comments) so the CLI stays dependency-free.

use std::path::{Path, PathBuf};

pub const DEFAULT_RAM_BYTES: u64 = 1 << 30;
pub const DEFAULT_SCRATCH_BYTES: u64 = 2 << 30;
pub const DEFAULT_RUN_TIMEOUT_SECS: u64 = 300;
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
# Host wall-clock timeout for run/prove/prerun (default \"300s\"; \"0\" disables).
# Not applied to `zks verify`; --timeout overrides this per command.
[run]
# timeout = \"300s\"
# Optional default official runtime image installed with `zks image add`:
# [image]
# default = \"js-v1@0.1.0\"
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
    /// `[image] default` from the selected config file (None = bundled default).
    pub image_default: Option<String>,
    /// Effective host wall-clock timeout in seconds (0 = disabled).
    pub timeout_secs: u64,
    pub timeout_source: Source,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overrides {
    pub config_path: Option<String>,
    pub ram_bytes: Option<u64>,
    pub scratch_bytes: Option<u64>,
    pub timeout_secs: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileMemory {
    ram: Option<u64>,
    scratch: Option<u64>,
    scratch_dir: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileRun {
    pub timeout: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedConfig {
    pub memory: FileMemory,
    pub run: FileRun,
    pub image_default: Option<String>,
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

/// Parse a host wall-clock duration: decimal seconds or an integer with an
/// `s`/`m`/`h` suffix (case-insensitive). `"0"`/`"0s"` disables the timeout.
pub fn parse_duration_seconds(text: &str) -> Result<u64, String> {
    let s = text.trim();
    if s.is_empty() {
        return Err("duration is empty".to_string());
    }
    let digits_end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    if digits_end == 0 {
        return Err(format!(
            "invalid duration {text:?}: expected seconds or an integer with s/m/h suffix"
        ));
    }
    let number: u64 = s[..digits_end]
        .parse()
        .map_err(|_| format!("invalid duration {text:?}: number out of range"))?;
    let suffix = s[digits_end..].trim().to_ascii_lowercase();
    let mult: u64 = match suffix.as_str() {
        "" | "s" | "sec" | "secs" => 1,
        "m" | "min" | "mins" => 60,
        "h" | "hr" | "hrs" => 3600,
        _ => {
            return Err(format!(
                "invalid duration {text:?}: suffix must be s/m/h or seconds"
            ));
        }
    };
    number
        .checked_mul(mult)
        .ok_or_else(|| format!("invalid duration {text:?}: overflows u64"))
}

/// Parse one config file's `[memory]`, optional `[run]` and `[image] default`
/// subset. Unknown sections/keys, malformed values, and duplicate keys are
/// errors (typos must not be silently ignored).
pub fn parse_config_file(text: &str) -> Result<ParsedConfig, String> {
    let mut out = ParsedConfig::default();
    let mut section: Option<String> = None;
    let mut seen_memory = false;
    let mut seen_run = false;
    let mut seen_image = false;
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
            match name {
                "memory" => {
                    if seen_memory {
                        return Err(format!("line {lineno}: duplicate [memory] section"));
                    }
                    seen_memory = true;
                    section = Some("memory".to_string());
                }
                "run" => {
                    if seen_run {
                        return Err(format!("line {lineno}: duplicate [run] section"));
                    }
                    seen_run = true;
                    section = Some("run".to_string());
                }
                "image" => {
                    if seen_image {
                        return Err(format!("line {lineno}: duplicate [image] section"));
                    }
                    seen_image = true;
                    section = Some("image".to_string());
                }
                other => {
                    return Err(format!(
                        "line {lineno}: unsupported section [{other}] (only [memory], [run] and [image] are supported)"
                    ));
                }
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("line {lineno}: expected key = \"value\""));
        };
        let key = key.trim();
        let value = value.trim();
        let parsed = parse_toml_string(value)
            .map_err(|e| format!("line {lineno}: {key}: {e}"))?;
        match section.as_deref() {
            Some("memory") => match key {
                "ram" => {
                    if out.memory.ram.is_some() {
                        return Err(format!("line {lineno}: duplicate key ram"));
                    }
                    out.memory.ram = Some(
                        parse_size(&parsed)
                            .map_err(|e| format!("line {lineno}: ram: {e}"))?,
                    );
                }
                "scratch" => {
                    if out.memory.scratch.is_some() {
                        return Err(format!("line {lineno}: duplicate key scratch"));
                    }
                    out.memory.scratch = Some(
                        parse_size(&parsed)
                            .map_err(|e| format!("line {lineno}: scratch: {e}"))?,
                    );
                }
                "scratch_dir" => {
                    if out.memory.scratch_dir.is_some() {
                        return Err(format!("line {lineno}: duplicate key scratch_dir"));
                    }
                    if parsed.is_empty() {
                        return Err(format!("line {lineno}: scratch_dir must not be empty"));
                    }
                    out.memory.scratch_dir = Some(
                        expand_tilde(&parsed)
                            .map_err(|e| format!("line {lineno}: scratch_dir: {e}"))?,
                    );
                }
                other => {
                    return Err(format!(
                        "line {lineno}: unknown key {other:?} in [memory] (expected ram, scratch, scratch_dir)"
                    ));
                }
            },
            Some("run") => match key {
                "timeout" => {
                    if out.run.timeout.is_some() {
                        return Err(format!("line {lineno}: duplicate key timeout"));
                    }
                    out.run.timeout = Some(
                        parse_duration_seconds(&parsed)
                            .map_err(|e| format!("line {lineno}: timeout: {e}"))?,
                    );
                }
                other => {
                    return Err(format!(
                        "line {lineno}: unknown key {other:?} in [run] (expected timeout)"
                    ));
                }
            },
            Some("image") => match key {
                "default" => {
                    if out.image_default.is_some() {
                        return Err(format!("line {lineno}: duplicate key default"));
                    }
                    if parsed.is_empty() {
                        return Err(format!("line {lineno}: image.default must not be empty"));
                    }
                    out.image_default = Some(parsed);
                }
                other => {
                    return Err(format!(
                        "line {lineno}: unknown key {other:?} in [image] (expected default)"
                    ));
                }
            },
            Some(other) => {
                return Err(format!("line {lineno}: key {key:?} in unsupported section [{other}]"));
            }
            None => {
                return Err(format!(
                    "line {lineno}: key {key:?} appears before a section header"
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

fn read_config(path: &Path) -> Result<ParsedConfig, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read config {}: {e}", path.display()))?;
    parse_config_file(&text)
        .map_err(|e| format!("invalid config {}: {e}", path.display()))
}

/// Resolve the effective host config using the precedence
/// `--config` > project `.zksandbox/config.toml` (nearest ancestor) > user
/// `~/.zksandbox/config.toml` > defaults, then apply per-run `--ram`/
/// `--scratch`/`--timeout` overrides.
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
        None => ParsedConfig::default(),
    };
    let image_default = file.image_default.clone();

    let default_dir = home_dir()?.join(".zksandbox").join("tmp");

    let (mut ram_bytes, mut ram_source) = match file.memory.ram {
        Some(v) => (v, Source::File(selected_file.clone().unwrap())),
        None => (DEFAULT_RAM_BYTES, Source::Default),
    };
    let (mut scratch_bytes, mut scratch_source) = match file.memory.scratch {
        Some(v) => (v, Source::File(selected_file.clone().unwrap())),
        None => (DEFAULT_SCRATCH_BYTES, Source::Default),
    };
    let (scratch_dir, scratch_dir_source) = match file.memory.scratch_dir {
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
    let (mut timeout_secs, mut timeout_source) = match file.run.timeout {
        Some(v) => (v, Source::File(selected_file.clone().unwrap())),
        None => (DEFAULT_RUN_TIMEOUT_SECS, Source::Default),
    };
    if let Some(v) = overrides.timeout_secs {
        timeout_secs = v;
        timeout_source = Source::Flag("--timeout");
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
        image_default,
        timeout_secs,
        timeout_source,
    })
}

#[allow(dead_code)]
fn user_config_path() -> Result<PathBuf, String> {
    Ok(home_dir()?.join(".zksandbox").join("config.toml"))
}

#[allow(dead_code)]
fn validate_image_default(spec: &str) -> Result<(), String> {
    if spec.is_empty() || spec.contains(['"', '\n', '\r', '=']) {
        return Err(format!("invalid image default {spec:?}"));
    }
    Ok(())
}

/// Set or clear `[image] default` in the user config file (`~/.zksandbox/config.toml`),
/// preserving all other lines/comments and validating the result before writing.
#[allow(dead_code)]
pub fn set_user_image_default(spec: Option<&str>) -> Result<PathBuf, String> {
    let path = user_config_path()?;
    let existing = if path.is_file() {
        std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read config {}: {e}", path.display()))?
    } else {
        String::new()
    };
    let mut lines: Vec<String> = existing.lines().map(str::to_string).collect();
    let image_start = lines.iter().position(|l| strip_comment(l).trim() == "[image]");
    let new_line = spec.map(|s| format!("default = \"{s}\""));
    match image_start {
        Some(start) => {
            let end = lines
                .iter()
                .enumerate()
                .skip(start + 1)
                .find(|(_, l)| strip_comment(l).trim().starts_with('['))
                .map(|(i, _)| i)
                .unwrap_or(lines.len());
            let key_pos = (start + 1..end).find(|&i| {
                strip_comment(&lines[i])
                    .trim()
                    .split_once('=')
                    .is_some_and(|(k, _)| k.trim() == "default")
            });
            match (key_pos, new_line) {
                (Some(i), Some(line)) => lines[i] = line,
                (Some(i), None) => {
                    lines.remove(i);
                }
                (None, Some(line)) => lines.insert(end, line),
                (None, None) => {}
            }
        }
        None => {
            if let Some(line) = new_line {
                if !lines.is_empty() && lines.last().is_some_and(|l| !l.trim().is_empty()) {
                    lines.push(String::new());
                }
                lines.push("[image]".to_string());
                lines.push(line);
            }
        }
    }
    let mut text = lines.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    if let Some(spec) = spec {
        validate_image_default(spec)?;
        parse_config_file(&text).map_err(|e| format!("refusing to write invalid config: {e}"))?;
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create config directory {}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, &text)
        .map_err(|e| format!("cannot write config {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path)
        .map_err(|e| format!("cannot update config {}: {e}", path.display()))?;
    Ok(path)
}

/// Clear the user `[image] default` only when it equals `spec`.
#[allow(dead_code)]
pub fn clear_user_image_default_if(spec: &str) -> Result<bool, String> {
    let path = user_config_path()?;
    if !path.is_file() {
        return Ok(false);
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("cannot read config {}: {e}", path.display()))?;
    let parsed = parse_config_file(&text)
        .map_err(|e| format!("invalid config {}: {e}", path.display()))?;
    if parsed.image_default.as_deref() == Some(spec) {
        set_user_image_default(None)?;
        Ok(true)
    } else {
        Ok(false)
    }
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
    fn parses_durations() {
        assert_eq!(parse_duration_seconds("0").unwrap(), 0);
        assert_eq!(parse_duration_seconds("0s").unwrap(), 0);
        assert_eq!(parse_duration_seconds("300s").unwrap(), 300);
        assert_eq!(parse_duration_seconds("300").unwrap(), 300);
        assert_eq!(parse_duration_seconds("5m").unwrap(), 300);
        assert_eq!(parse_duration_seconds("1h").unwrap(), 3600);
        assert_eq!(parse_duration_seconds(" 12S ").unwrap(), 12);
        for bad in ["", "-1", "1.5s", "s", "1x", "18446744073709551616", "9999999999999999999h"] {
            assert!(parse_duration_seconds(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn parses_memory_section_and_rejects_malformed() {
        let f = parse_config_file(
            "# comment\n[memory]\nram = \"512m\" # low memory\nscratch = '0'\nscratch_dir = \"/tmp/zks scratch\"\n",
        )
        .unwrap();
        assert_eq!(f.memory.ram, Some(512 << 20));
        assert_eq!(f.memory.scratch, Some(0));
        assert_eq!(f.memory.scratch_dir, Some(PathBuf::from("/tmp/zks scratch")));
        assert_eq!(parse_config_file("").unwrap(), ParsedConfig::default());
        let fi = parse_config_file("[image]\ndefault = \"js-v1@0.1.0\"\n").unwrap();
        assert_eq!(fi.image_default.as_deref(), Some("js-v1@0.1.0"));
        let fr = parse_config_file("[run]\ntimeout = \"5m\"\n").unwrap();
        assert_eq!(fr.run.timeout, Some(300));
        assert_eq!(parse_config_file("[run]\ntimeout = \"0\"\n").unwrap().run.timeout, Some(0));

        for bad in [
            "ram = \"1g\"\n",
            "[image]\nram = \"1g\"\n",
            "[memory]\nram = \"1g\"\nram = \"2g\"\n",
            "[memory]\nram = 1g\n",
            "[memory]\nram = \"1x\"\n",
            "[memory]\nram = \"1g\"\nscratch_dir = \"~bob/x\"\n",
            "[memory]\nunknown = \"1\"\n",
            "[memory]\nram = \"1g\"\n[memory]\n",
            "[run]\ntimeout = 300\n",
            "[run]\ntimeout = \"1x\"\n",
            "[run]\ntimeout = \"1s\"\ntimeout = \"2s\"\n",
            "[run]\nunknown = \"1\"\n",
            "[run]\ntimeout = \"1s\"\n[run]\n",
        ] {
            assert!(parse_config_file(bad).is_err(), "should reject {bad:?}");
        }
    }
}
