//! Simge tercihleri: tepsi simgesi açık mı ve hangi cihazlar gizli.

use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::keys::{config_dir, show, write_file};
use crate::lang::t;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub tray: bool,
    /// Pili tepsi simgesinde gösterilmeyen cihazların kimlikleri.
    pub hidden: Vec<String>,
}

impl Preferences {
    fn path() -> Result<PathBuf> {
        Ok(config_dir()?.join("settings.toml"))
    }

    pub fn load() -> Self {
        Self::path()
            .and_then(|path| Ok(std::fs::read_to_string(path)?))
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    fn parse(text: &str) -> Self {
        toml::from_str(text).unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path()?;
        write_file(&path, self).with_context(|| {
            t("tercihler kaydedilemedi: ", "could not save preferences: ").to_owned() + &show(&path)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_file_falls_back_to_defaults() {
        assert_eq!(Preferences::parse("tray = 3"), Preferences::default());
        assert_eq!(Preferences::parse("[tray\nbozuk"), Preferences::default());
    }

    #[test]
    fn preferences_round_trip_through_toml() {
        let preferences = Preferences {
            tray: true,
            hidden: vec!["nari".into(), "PM1".into()],
        };
        assert_eq!(
            Preferences::parse(&toml::to_string(&preferences).unwrap()),
            preferences
        );
    }
}
