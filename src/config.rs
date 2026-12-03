use crate::i18n::Language;
use crate::models::MarginTarget;
use crate::tui::theme::ThemeMode;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeleteModePref {
    Trash,
    Permanent,
}

impl Default for DeleteModePref {
    fn default() -> Self {
        Self::Trash
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub language: Language,
    pub theme: ThemeMode,
    pub reduce_motion: bool,
    #[serde(
        serialize_with = "serialize_margin",
        deserialize_with = "deserialize_margin"
    )]
    pub margin: MarginTarget,
    pub min_scan_mb: u64,
    pub default_delete_mode: DeleteModePref,
    pub ignored_paths: Vec<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: Language::En,
            theme: ThemeMode::NightCold,
            reduce_motion: false,
            margin: MarginTarget::Percent(15.0),
            min_scan_mb: 1024,
            default_delete_mode: DeleteModePref::Trash,
            ignored_paths: Vec::new(),
        }
    }
}

fn serialize_margin<S>(target: &MarginTarget, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let text = match *target {
        MarginTarget::Percent(v) => {
            if (v.fract()).abs() < 0.01 {
                format!("{:.0}%", v)
            } else {
                format!("{:.1}%", v)
            }
        }
        MarginTarget::Gigabytes(v) => {
            if (v.fract()).abs() < 0.01 {
                format!("{:.0}GB", v)
            } else {
                format!("{:.1}GB", v)
            }
        }
    };
    serializer.serialize_str(&text)
}

fn deserialize_margin<'de, D>(deserializer: D) -> Result<MarginTarget, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = String::deserialize(deserializer)?;
    parse_margin(&raw).map_err(serde::de::Error::custom)
}

/// Parses margin strings such as `"15%"`, `"12.5%"`, `"100GB"`, `"100gb"`, or `"100G"`.
pub fn parse_margin(input: &str) -> Result<MarginTarget> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("Margin cannot be empty (use e.g. '15%' or '120GB').");
    }

    if let Some(num_str) = trimmed.strip_suffix('%') {
        let val: f64 = num_str
            .trim()
            .parse()
            .with_context(|| format!("Invalid percentage margin: '{trimmed}'"))?;
        if !val.is_finite() || val <= 0.0 || val >= 95.0 {
            bail!("Margin percentage must be > 0% and < 95% (got: {val}%).");
        }
        return Ok(MarginTarget::Percent(val));
    }

    let lower = trimmed.to_ascii_lowercase();
    let num_str = lower
        .strip_suffix("gb")
        .or_else(|| lower.strip_suffix('g'))
        .with_context(|| {
            format!("Invalid margin format: '{trimmed}'. Use '%' or 'GB' (e.g. '15%', '120GB').")
        })?;
    let val: f64 = num_str
        .trim()
        .parse()
        .with_context(|| format!("Invalid gigabytes value: '{trimmed}'"))?;
    if !val.is_finite() || val <= 0.0 || val > 100_000.0 {
        bail!("Margin GB must be > 0 and <= 100000 (got: {val} GB).");
    }
    Ok(MarginTarget::Gigabytes(val))
}

pub fn config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("diskguard")
}

pub fn default_config_path() -> PathBuf {
    config_dir().join("config.toml")
}

pub fn audit_log_path() -> PathBuf {
    config_dir().join("audit.jsonl")
}

pub fn load_config() -> Result<Config> {
    load_config_from(&default_config_path())
}

pub fn load_config_from(path: &Path) -> Result<Config> {
    if !path.exists() {
        return Ok(Config::default());
    }
    let raw = fs::read_to_string(path)
        .with_context(|| format!("Failed to read config at {}", path.display()))?;
    let cfg: Config =
        toml::from_str(&raw).with_context(|| format!("Failed to parse {}", path.display()))?;
    Ok(cfg)
}

pub fn save_config(cfg: &Config) -> Result<PathBuf> {
    let path = default_config_path();
    save_config_to(cfg, &path)?;
    Ok(path)
}

pub fn save_config_to(cfg: &Config, path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create directory {}", parent.display()))?;
    }
    let body = toml::to_string_pretty(cfg).context("Failed to serialize config.toml")?;
    fs::write(path, body).with_context(|| format!("Failed to write {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_margins() {
        assert_eq!(parse_margin("15%").unwrap(), MarginTarget::Percent(15.0));
        assert_eq!(parse_margin(" 12.5 % ").unwrap(), MarginTarget::Percent(12.5));
        assert_eq!(parse_margin("100GB").unwrap(), MarginTarget::Gigabytes(100.0));
        assert_eq!(parse_margin("120gb").unwrap(), MarginTarget::Gigabytes(120.0));
        assert_eq!(parse_margin("80G").unwrap(), MarginTarget::Gigabytes(80.0));
    }

    #[test]
    fn rejects_invalid_margins() {
        assert!(parse_margin("0%").is_err());
        assert!(parse_margin("95%").is_err());
        assert!(parse_margin("-5GB").is_err());
        assert!(parse_margin("abc").is_err());
        assert!(parse_margin("").is_err());
    }

    #[test]
    fn toml_round_trip() {
        let dir = std::env::temp_dir().join(format!("diskguard_cfg_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("config.toml");

        let mut cfg = Config::default();
        assert_eq!(cfg.language, Language::En);
        assert_eq!(cfg.theme, ThemeMode::NightCold);
        assert!(!cfg.reduce_motion);
        cfg.language = Language::Es;
        cfg.theme = ThemeMode::WarmCream;
        cfg.reduce_motion = true;
        cfg.margin = MarginTarget::Gigabytes(125.0);
        cfg.min_scan_mb = 512;
        cfg.ignored_paths.push(PathBuf::from("C:\\temp\\keep"));

        save_config_to(&cfg, &path).unwrap();
        let loaded = load_config_from(&path).unwrap();
        assert_eq!(loaded.language, Language::Es);
        assert_eq!(loaded.theme, ThemeMode::WarmCream);
        assert!(loaded.reduce_motion);
        assert_eq!(loaded.margin, MarginTarget::Gigabytes(125.0));
        assert_eq!(loaded.min_scan_mb, 512);
        assert_eq!(loaded.ignored_paths, vec![PathBuf::from("C:\\temp\\keep")]);

        let _ = fs::remove_dir_all(&dir);
    }
}
