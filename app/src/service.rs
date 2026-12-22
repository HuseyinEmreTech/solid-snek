//! OpenRazer servisinin razer.conf açılış seçenekleri ve yeniden başlatma.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StartupKey {
    RestorePersistence,
    DevicesOffOnShutdown,
}

impl StartupKey {
    fn name(self) -> &'static str {
        match self {
            Self::RestorePersistence => "restore_persistence",
            Self::DevicesOffOnShutdown => "devices_off_on_shutdown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Startup {
    pub restore_persistence: bool,
    pub devices_off_on_shutdown: bool,
}

impl Default for Startup {
    fn default() -> Self {
        Self {
            restore_persistence: true,
            devices_off_on_shutdown: false,
        }
    }
}

pub fn config_path() -> Result<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .context("HOME is not set")?;
    Ok(base.join("openrazer").join("razer.conf"))
}

pub fn read_startup() -> Startup {
    config_path()
        .ok()
        .map(|path| read_startup_at(&path))
        .unwrap_or_default()
}

fn read_startup_at(path: &Path) -> Startup {
    std::fs::read_to_string(path)
        .map(|text| parse_startup(&text))
        .unwrap_or_default()
}

pub fn parse_startup(text: &str) -> Startup {
    let mut startup = Startup::default();
    let mut in_startup = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some(section) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            in_startup = section == "Startup";
            continue;
        }
        if !in_startup {
            continue;
        }
        let Some((key, value)) = split_setting(trimmed) else {
            continue;
        };
        let Some(value) = parse_bool(value.trim()) else {
            continue;
        };
        match key.trim() {
            "restore_persistence" => startup.restore_persistence = value,
            "devices_off_on_shutdown" => startup.devices_off_on_shutdown = value,
            _ => {}
        }
    }
    startup
}

fn parse_bool(text: &str) -> Option<bool> {
    match text.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn split_setting(text: &str) -> Option<(&str, &str)> {
    let mut at = None;
    for (index, ch) in text.char_indices() {
        if ch == '=' || ch == ':' {
            at = Some(index);
            break;
        }
    }
    let at = at?;
    Some((&text[..at], &text[at + 1..]))
}

/// Yalnızca istenen satırı değiştirir; yorumlar ve öteki satırlar aynen kalır.
fn edit_startup(text: &str, key: &str, value: bool) -> String {
    let bool_text = if value { "true" } else { "false" };
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_owned).collect();
    let header = lines.iter().position(|line| {
        let line = line.trim_end_matches(['\r', '\n']);
        line.trim() == "[Startup]"
    });
    let mut insert_at = None;
    if let Some(header) = header {
        let end = lines[header + 1..]
            .iter()
            .position(|line| {
                let line = line.trim_end_matches(['\r', '\n']).trim();
                line.starts_with('[') && line.ends_with(']')
            })
            .map_or(lines.len(), |offset| header + 1 + offset);
        for line in &mut lines[header + 1..end] {
            let content = line.trim_end_matches(['\r', '\n']);
            let ending = &line[content.len()..];
            let trimmed = content.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
                continue;
            }
            let Some((candidate, _)) = split_setting(trimmed) else {
                continue;
            };
            if candidate.trim() != key {
                continue;
            }
            // Değer aralığını koru: `= ` ile değer arasındaki boşluk ve satır sonu kalır.
            let delimiter = content.find(['=', ':']).unwrap();
            let before_value = &content[..=delimiter];
            let after = &content[delimiter + 1..];
            let spacing = &after[..after.len() - after.trim_start().len()];
            let value_part = after.trim_start();
            let trailing = &value_part[value_part.trim_end().len()..];
            *line = format!("{before_value}{spacing}{bool_text}{trailing}{ending}");
            return lines.concat();
        }
        insert_at = Some(end);
    }
    let new_line = format!("{key} = {bool_text}{newline}");
    if let Some(index) = insert_at {
        if index > 0 && !lines[index - 1].ends_with('\n') {
            lines[index - 1].push_str(newline);
        }
        // Bölüm sonundaki boş satırlardan önce ekle.
        let mut index = index;
        while index > 1
            && lines[index - 1]
                .trim_end_matches(['\r', '\n'])
                .trim()
                .is_empty()
        {
            index -= 1;
        }
        if index > 0 && !lines[index - 1].ends_with('\n') {
            lines[index - 1].push_str(newline);
        }
        lines.insert(index, new_line);
        return lines.concat();
    }
    let mut out = text.to_owned();
    if !out.is_empty() {
        if !out.ends_with('\n') {
            out.push_str(newline);
        }
        if !out.ends_with(&format!("{newline}{newline}")) {
            out.push_str(newline);
        }
    }
    out.push_str(&format!("[Startup]{newline}{new_line}"));
    out
}

pub fn save_startup(key: StartupKey, value: bool) -> Result<()> {
    save_startup_at(&config_path()?, key, value)
}

fn save_startup_at(path: &Path, key: StartupKey, value: bool) -> Result<()> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        // Okunamayan dosyanın üstüne yazmak kullanıcının ayarlarını siler.
        Err(error) => {
            return Err(error).with_context(|| format!("could not read {}", path.display()));
        }
    };
    let updated = edit_startup(&text, key.name(), value);
    // Ayar dosyası bağlantıysa bağlantı kalsın, gösterdiği dosya değişsin.
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    write_atomic(&target, updated.as_bytes())
        .with_context(|| format!("could not save {}", path.display()))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("config path has no parent")?;
    std::fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("razer.conf");
    let temporary = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let permissions = std::fs::metadata(path).ok().map(|meta| meta.permissions());
    if let Err(error) = std::fs::write(&temporary, bytes) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error.into());
    }
    if let Some(permissions) = permissions {
        let _ = std::fs::set_permissions(&temporary, permissions);
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error.into());
    }
    Ok(())
}

pub fn restart() -> Result<()> {
    restart_with(crate::driver::run_command)
}

fn restart_with(run: impl FnOnce(&[&str]) -> crate::driver::RunOutput) -> Result<()> {
    let output = run(&["systemctl", "--user", "restart", "openrazer-daemon.service"]);
    ensure!(
        output.code == Some(0),
        "{}",
        if output.text.trim().is_empty() {
            "systemctl failed"
        } else {
            output.text.trim()
        }
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_reads_defaults_and_values() {
        assert_eq!(parse_startup(""), Startup::default());
        let text = "[General]\nverbose_logging = true\n[Startup]\nrestore_persistence = false\ndevices_off_on_shutdown = yes\n";
        assert_eq!(
            parse_startup(text),
            Startup {
                restore_persistence: false,
                devices_off_on_shutdown: true,
            }
        );
    }

    #[test]
    fn editing_keeps_comments_and_changes_only_one_line() {
        let text = "# top\n[General]\nverbose_logging = False\n\n[Startup]\n# keep\nrestore_persistence = True\nother = 1\n\n[Device:ABC]\ndriver_mode = False\n";
        let edited = edit_startup(text, "restore_persistence", false);
        assert_eq!(
            edited,
            "# top\n[General]\nverbose_logging = False\n\n[Startup]\n# keep\nrestore_persistence = false\nother = 1\n\n[Device:ABC]\ndriver_mode = False\n"
        );
        let edited = edit_startup(&edited, "devices_off_on_shutdown", true);
        assert!(edited.contains("# keep\nrestore_persistence = false\nother = 1\n"));
        assert!(edited.contains("devices_off_on_shutdown = true"));
    }

    #[test]
    fn editing_creates_the_section_when_missing() {
        let text = "[General]\nverbose_logging = False\n";
        let edited = edit_startup(text, "restore_persistence", false);
        assert_eq!(
            edited,
            "[General]\nverbose_logging = False\n\n[Startup]\nrestore_persistence = false\n"
        );
        let created = edit_startup("", "restore_persistence", false);
        assert_eq!(created, "[Startup]\nrestore_persistence = false\n");
    }

    #[test]
    fn editing_inserts_into_existing_section_and_keeps_crlf() {
        let text = "[Startup]\r\n# comment\r\nrestore_persistence = true\r\n[Other]\r\nx = 1\r\n";
        let edited = edit_startup(text, "devices_off_on_shutdown", true);
        assert!(
            edited.contains(
                "restore_persistence = true\r\ndevices_off_on_shutdown = true\r\n[Other]"
            )
        );
        assert!(edited.contains("# comment\r\n"));
    }

    #[test]
    fn saving_and_reading_temp_file_works_and_keeps_other_lines() {
        let dir = std::env::temp_dir().join(format!("snek-service-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("razer.conf");
        std::fs::write(&path, "[Startup]\n# comment\nrestore_persistence = true\n").unwrap();
        let updated = edit_startup(
            &std::fs::read_to_string(&path).unwrap(),
            StartupKey::DevicesOffOnShutdown.name(),
            true,
        );
        write_atomic(&path, updated.as_bytes()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains(
                "# comment\nrestore_persistence = true\ndevices_off_on_shutdown = true\n"
            )
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_startup_creates_and_updates_the_file() {
        let dir = std::env::temp_dir().join(format!("snek-service-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("openrazer").join("razer.conf");
        save_startup_at(&path, StartupKey::RestorePersistence, false).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[Startup]\nrestore_persistence = false\n"
        );
        assert_eq!(
            read_startup_at(&path),
            Startup {
                restore_persistence: false,
                devices_off_on_shutdown: false,
            }
        );
        save_startup_at(&path, StartupKey::DevicesOffOnShutdown, true).unwrap();
        assert_eq!(
            read_startup_at(&path),
            Startup {
                restore_persistence: false,
                devices_off_on_shutdown: true,
            }
        );
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains(
                "[Startup]\nrestore_persistence = false\ndevices_off_on_shutdown = true\n"
            )
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_startup_never_overwrites_an_unreadable_file_or_a_link() {
        let dir = std::env::temp_dir().join(format!("snek-service-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("razer.conf");
        let bytes = b"[Startup]\n# \xff\n";
        std::fs::write(&path, bytes).unwrap();
        assert!(save_startup_at(&path, StartupKey::RestorePersistence, true).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);

        let real = dir.join("real.conf");
        let link = dir.join("link.conf");
        std::fs::write(&real, "[Startup]\n").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        save_startup_at(&link, StartupKey::RestorePersistence, false).unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert!(!read_startup_at(&real).restore_persistence);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restart_runs_systemctl_for_the_service() {
        let seen = std::cell::RefCell::new(Vec::new());
        let result = restart_with(|args| {
            seen.borrow_mut()
                .push(args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>());
            crate::driver::RunOutput {
                code: Some(0),
                text: String::new(),
            }
        });
        assert!(result.is_ok());
        assert_eq!(
            seen.into_inner(),
            [vec![
                "systemctl",
                "--user",
                "restart",
                "openrazer-daemon.service"
            ]]
        );
        let failed = restart_with(|_| crate::driver::RunOutput {
            code: Some(1),
            text: "unit not found".into(),
        });
        assert!(failed.unwrap_err().to_string().contains("unit not found"));
    }
}
