//! Sistem tepsisinde cihazların pil durumunu gösteren arka plan süreci.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use ksni::blocking::TrayMethods;
use zbus::blocking::Connection;
use zbus::fdo::RequestNameFlags;
use zbus::zvariant::OwnedValue;

use crate::daemon::{Battery, Client, Snapshot};
use crate::desk::{self, Desk, Scene, Show};
use crate::keys::show;
use crate::lang::t;
use crate::pairing::{self, HEADSET_ID, Headset};
use crate::preferences::Preferences;

const TRAY_BUS: &str = "io.github.HuseyinEmreTech.SolidSnek.Tray";
const WINDOW_BUS: &str = "io.github.HuseyinEmreTech.SolidSnek";
const WATCHER_BUS: &str = "org.kde.StatusNotifierWatcher";
const TITLE: &str = "Solid Snek";
const TICK: Duration = Duration::from_secs(2);
const FAST_TICK: Duration = Duration::from_millis(500);
const READ_INTERVAL: Duration = Duration::from_secs(60);
const LIGHT_INTERVAL: Duration = Duration::from_secs(30);
const EXTENSION_UUID: &str = "appindicatorsupport@rgcjonas.gmail.com";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    Present,
    ExtensionMissing,
    ExtensionOff,
    Missing,
}

#[derive(Debug, Clone, Default)]
struct Readings {
    devices: Vec<(String, String, Battery)>,
    headset: Option<Headset>,
}

#[derive(Debug, Clone, PartialEq)]
struct View {
    devices: Vec<(String, String, Battery)>,
    headset: Option<Headset>,
    window_open: bool,
}

impl View {
    fn new(readings: &Readings, hidden: &[String], window_open: bool) -> Self {
        let devices = readings
            .devices
            .iter()
            .filter(|(serial, _, _)| !hidden.contains(serial))
            .cloned()
            .collect();
        let headset = readings
            .headset
            .clone()
            .filter(|_| !hidden.iter().any(|id| id == HEADSET_ID));
        Self {
            devices,
            headset,
            window_open,
        }
    }

    fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .devices
            .iter()
            .map(|(_, name, battery)| {
                format!(
                    "{}: {}",
                    name.strip_prefix("Razer ").unwrap_or(name),
                    crate::gui::battery_text(*battery)
                )
            })
            .collect();
        if let Some(headset) = &self.headset {
            let text = headset
                .battery
                .map_or_else(|| t("Kapalı", "Off").to_owned(), crate::gui::battery_text);
            lines.push(format!(
                "{}: {text}",
                headset.name.strip_prefix("Razer ").unwrap_or(&headset.name)
            ));
        }
        if lines.is_empty() {
            lines.push(t("Pil bilgisi yok", "No battery information").to_owned());
        }
        lines
    }

    fn lowest(&self) -> Option<(f64, bool)> {
        let mut lowest: Option<(f64, bool)> = None;
        let mut consider = |percent: f64, charging: bool| {
            if lowest.is_none_or(|(low, _)| percent < low) {
                lowest = Some((percent, charging));
            }
        };
        for (_, _, battery) in &self.devices {
            if let Some(percent) = battery.percent {
                consider(percent, battery.charging);
            }
        }
        if let Some(Headset {
            battery:
                Some(Battery {
                    percent: Some(percent),
                    charging,
                }),
            ..
        }) = &self.headset
        {
            consider(*percent, *charging);
        }
        lowest
    }
}

fn read() -> Readings {
    let devices = Client::connect()
        .and_then(|client| client.batteries())
        .unwrap_or_default();
    let headset = pairing::headset_status();
    Readings { devices, headset }
}

enum ExtensionInfo {
    Missing,
    State(f64),
}

pub fn host() -> Host {
    let Ok(connection) = Connection::session() else {
        return Host::Missing;
    };
    if has_owner(&connection, WATCHER_BUS) {
        return Host::Present;
    }
    let gnome = std::env::var("XDG_CURRENT_DESKTOP")
        .is_ok_and(|desktop| desktop.to_ascii_lowercase().contains("gnome"))
        || has_owner(&connection, "org.gnome.Shell");
    if !gnome {
        return Host::Missing;
    }
    match extension_info(&connection) {
        ExtensionInfo::Missing => Host::ExtensionMissing,
        ExtensionInfo::State(1.0) => Host::Present,
        ExtensionInfo::State(_) => Host::ExtensionOff,
    }
}

fn extension_info(connection: &Connection) -> ExtensionInfo {
    let Ok(reply) = connection.call_method(
        Some("org.gnome.Shell"),
        "/org/gnome/Shell",
        Some("org.gnome.Shell.Extensions"),
        "GetExtensionInfo",
        &(EXTENSION_UUID,),
    ) else {
        return ExtensionInfo::Missing;
    };
    let Ok(info) = reply.body().deserialize::<HashMap<String, OwnedValue>>() else {
        return ExtensionInfo::Missing;
    };
    if info.is_empty() {
        return ExtensionInfo::Missing;
    }
    info.get("state")
        .and_then(|state| f64::try_from(state).ok())
        .map_or(ExtensionInfo::State(0.0), ExtensionInfo::State)
}

fn gnome_call<B, R>(method: &str, body: &B) -> Result<R>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
    R: serde::de::DeserializeOwned + zbus::zvariant::Type,
{
    let connection = Connection::session()?;
    let reply = connection.call_method(
        Some("org.gnome.Shell"),
        "/org/gnome/Shell",
        Some("org.gnome.Shell.Extensions"),
        method,
        body,
    )?;
    Ok(reply.body().deserialize()?)
}

pub fn install_extension() -> Result<()> {
    let answer: String = gnome_call("InstallRemoteExtension", &(EXTENSION_UUID,))?;
    match answer.as_str() {
        "successful" | "cancelled" => Ok(()),
        other => bail!("{other}"),
    }
}

pub fn enable_extension() -> Result<()> {
    let enabled: bool = gnome_call("EnableExtension", &(EXTENSION_UUID,))?;
    if enabled {
        Ok(())
    } else {
        bail!("extension stayed off")
    }
}

struct StatusTray {
    view: View,
    connection: Connection,
}

impl StatusTray {
    fn open_window(&mut self) {
        if self.view.window_open || has_owner(&self.connection, WINDOW_BUS) {
            return;
        }
        if let Err(error) = spawn_window() {
            eprintln!("{error:#}");
        }
    }
}

impl ksni::Tray for StatusTray {
    fn id(&self) -> String {
        "solid-snek".into()
    }

    fn title(&self) -> String {
        TITLE.into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let level = self.view.lowest();
        vec![icon(22, level), icon(44, level)]
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: TITLE.into(),
            description: self.view.lines().join("\n"),
            ..Default::default()
        }
    }

    fn x_ayatana_label(&self) -> String {
        self.view.lowest().map_or_else(String::new, |(percent, _)| {
            crate::gui::percent_text(percent)
        })
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::{MenuItem, StandardItem};
        let mut menu: Vec<MenuItem<Self>> = self
            .view
            .lines()
            .into_iter()
            .map(|label| {
                StandardItem {
                    label,
                    enabled: false,
                    ..Default::default()
                }
                .into()
            })
            .collect();
        menu.push(MenuItem::Separator);
        menu.push(
            StandardItem {
                label: t("Pencereyi aç", "Open window").into(),
                enabled: !self.view.window_open,
                activate: Box::new(|tray: &mut Self| tray.open_window()),
                ..Default::default()
            }
            .into(),
        );
        menu.push(
            StandardItem {
                label: t("Simgeyi kapat", "Turn off this icon").into(),
                activate: Box::new(|_| turn_off()),
                ..Default::default()
            }
            .into(),
        );
        menu
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.open_window();
    }
}

pub fn run() -> Result<()> {
    let connection = Connection::session().context(t(
        "oturum D-Bus'ına bağlanılamadı",
        "could not connect to the session D-Bus",
    ))?;
    match claim(&connection, TRAY_BUS) {
        Ok(()) => {}
        Err(zbus::Error::NameTaken) => return Ok(()),
        Err(error) => {
            return Err(error).context(t(
                "simge adı alınamadı",
                "could not claim the tray icon's bus name",
            ));
        }
    }

    let mut readings = Readings::default();
    let mut next_read = Instant::now();
    let mut handle: Option<ksni::blocking::Handle<StatusTray>> = None;
    let mut shown: Option<View> = None;
    let mut player: Option<Player> = None;
    let mut playing: Option<Scene> = None;
    let mut snapshot: Option<Snapshot> = None;
    let mut next_light = Instant::now();
    loop {
        // Oturum kapanınca bağlantı kopar; yeni oturumun süreciyle birlikte ışık göndermesin.
        if !background_running(&connection) {
            return Ok(());
        }
        let preferences = Preferences::load();
        crate::lang::set(preferences.language);
        if !preferences.tray && !preferences.background {
            if let Some(handle) = handle.take() {
                handle.shutdown().wait();
            }
            if let Some(scene) = playing.take() {
                let commands = snapshot
                    .as_ref()
                    .map_or_else(Vec::new, |snapshot| desk::own_effects(&scene, snapshot));
                if let Some(mut player) = player.take() {
                    player.send(Show::Rest(commands));
                    player.finish();
                }
            }
            return Ok(());
        }
        let now = Instant::now();
        let window_open = has_owner(&connection, WINDOW_BUS);
        if preferences.tray {
            if now >= next_read {
                readings = read();
                next_read = now + READ_INTERVAL;
            }
            let view = View::new(&readings, &preferences.hidden, window_open);
            if shown.as_ref() != Some(&view) {
                if let Some(handle) = &handle {
                    handle.update(|tray| tray.view = view.clone());
                } else {
                    let tray = StatusTray {
                        view: view.clone(),
                        connection: connection.clone(),
                    };
                    let spawned = tray.assume_sni_available(true).spawn().context(t(
                        "tepsi simgesi başlatılamadı",
                        "could not start the tray icon",
                    ))?;
                    handle = Some(spawned);
                }
                shown = Some(view);
            }
        } else if let Some(handle) = handle.take() {
            handle.shutdown().wait();
            shown = None;
        }
        if window_open {
            if playing.take().is_some()
                && let Some(player) = player.as_mut()
            {
                player.send(Show::Stop);
            }
            next_light = now;
        } else if !preferences.background {
            if let Some(scene) = playing.take() {
                let commands = snapshot
                    .as_ref()
                    .map_or_else(Vec::new, |snapshot| desk::own_effects(&scene, snapshot));
                if let Some(player) = player.as_mut() {
                    player.send(Show::Rest(commands));
                }
            }
        } else if playing.is_some() {
            if now >= next_light {
                next_light = now + LIGHT_INTERVAL;
                match Client::connect().and_then(|client| client.snapshot()) {
                    Ok(new_snapshot) => {
                        let scene = Scene::new(&new_snapshot, Desk::load());
                        if scene != playing {
                            if should_play(preferences.background, window_open, scene.as_ref()) {
                                if let Some(scene) = scene {
                                    player.get_or_insert_with(Player::start).send(Show::Play {
                                        scene: Box::new(scene.clone()),
                                    });
                                    playing = Some(scene);
                                }
                            } else {
                                let commands = playing.as_ref().map_or_else(Vec::new, |old| {
                                    desk::own_effects(old, &new_snapshot)
                                });
                                if let Some(player) = player.as_mut() {
                                    player.send(Show::Rest(commands));
                                }
                                playing = None;
                            }
                        }
                        snapshot = Some(new_snapshot);
                    }
                    Err(_) => {
                        let commands = playing.as_ref().map_or_else(Vec::new, |old| {
                            snapshot
                                .as_ref()
                                .map_or_else(Vec::new, |snapshot| desk::own_effects(old, snapshot))
                        });
                        if let Some(player) = player.as_mut() {
                            player.send(Show::Rest(commands));
                        }
                        playing = None;
                    }
                }
            }
        } else if now >= next_light {
            next_light = now + LIGHT_INTERVAL;
            if let Ok(new_snapshot) = Client::connect().and_then(|client| client.snapshot()) {
                let scene = Scene::new(&new_snapshot, Desk::load());
                if should_play(preferences.background, window_open, scene.as_ref())
                    && let Some(scene) = scene
                {
                    player.get_or_insert_with(Player::start).send(Show::Play {
                        scene: Box::new(scene.clone()),
                    });
                    playing = Some(scene);
                }
                snapshot = Some(new_snapshot);
            }
        }
        sleep(if preferences.background {
            FAST_TICK
        } else {
            TICK
        });
    }
}

/// Arka planda oynatılacak bir sahne var mı.
pub fn should_play(background: bool, window_open: bool, scene: Option<&Scene>) -> bool {
    background && !window_open && scene.is_some_and(Scene::needs_frames)
}

struct Player {
    shows: Sender<Show>,
    thread: thread::JoinHandle<()>,
}

impl Player {
    fn start() -> Self {
        let (shows, receiver) = channel();
        let thread = thread::spawn(move || desk::play(&receiver));
        Self { shows, thread }
    }

    /// Süreç kapanmadan önce son komutların cihaza ulaşmasını bekler.
    fn finish(self) {
        drop(self.shows);
        self.thread.join().ok();
    }

    fn send(&mut self, show: Show) {
        if let Err(error) = self.shows.send(show) {
            *self = Self::start();
            self.shows.send(error.0).ok();
        }
    }
}

pub fn apply(preferences: &Preferences) -> Result<()> {
    preferences.save()?;
    let path = autostart_path()?;
    if preferences.tray || preferences.background {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).with_context(|| show(dir))?;
        }
        let exe = own_exe()?;
        fs::write(&path, desktop_entry(&exe.to_string_lossy())).with_context(|| show(&path))?;
        start_background()?;
    } else {
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).with_context(|| show(&path)),
        }
    }
    Ok(())
}

pub fn start_background() -> Result<()> {
    let exe = own_exe()?;
    let mut command = Command::new(exe);
    command.arg("background");
    spawn_detached(command).context(t(
        "tepsi simgesi başlatılamadı",
        "could not start the tray icon",
    ))
}

/// Pencerenin açık olduğunu bildirir; bağlantı kapanınca bildirim de kalkar.
pub fn claim_window(connection: &Connection) {
    claim(connection, WINDOW_BUS).ok();
}

/// Arka plan sürecinin çalışıp çalışmadığı.
pub fn background_running(connection: &Connection) -> bool {
    has_owner(connection, TRAY_BUS)
}

/// Adı ya hemen alır ya da `NameTaken` döner. `request_name` belgesinin aksine sıraya giriyor.
fn claim(connection: &Connection, name: &str) -> zbus::Result<()> {
    connection
        .request_name_with_flags(name, RequestNameFlags::DoNotQueue.into())
        .map(|_| ())
}

fn has_owner(connection: &Connection, name: &str) -> bool {
    connection
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &(name,),
        )
        .ok()
        .and_then(|reply| reply.body().deserialize::<bool>().ok())
        .unwrap_or(false)
}

fn autostart_path() -> Result<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .context(t("HOME tanımlı değil", "HOME is not set"))?;
    Ok(base.join("autostart/solid-snek-background.desktop"))
}

fn desktop_entry(exe: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={TITLE}\nExec={} background\nIcon=solid-snek\nX-GNOME-Autostart-enabled=true\nNoDisplay=true\n",
        quote_exec_arg(exe)
    )
}

fn own_exe() -> Result<PathBuf> {
    let exe = std::env::current_exe().context(t(
        "uygulama yolu bulunamadı",
        "could not find the application path",
    ))?;
    Ok(installed_path(exe))
}

/// Çalışırken güncellenen uygulamanın yoluna çekirdek " (deleted)" ekler; yenisi aynı yerdedir.
fn installed_path(exe: PathBuf) -> PathBuf {
    exe.to_str()
        .and_then(|path| path.strip_suffix(" (deleted)"))
        .map(PathBuf::from)
        .unwrap_or(exe)
}

/// Masaüstü girişi iki kez kaçış uygular: önce metin, sonra Exec bağımsız değişkeni.
fn quote_exec_arg(arg: &str) -> String {
    let mut out = String::from("\"");
    for ch in arg.chars() {
        match ch {
            '"' | '`' => {
                out.push_str("\\\\");
                out.push(ch);
            }
            '$' => out.push_str("\\\\$"),
            '\\' => out.push_str("\\\\\\\\"),
            '%' => out.push_str("%%"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn spawn_window() -> Result<()> {
    let exe = own_exe()?;
    spawn_detached(Command::new(exe)).context(t("pencere açılamadı", "could not open the window"))
}

fn spawn_detached(mut command: Command) -> std::io::Result<()> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Çocuk süreç kapanınca zombi kalmasın.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn turn_off() {
    let mut preferences = Preferences::load();
    preferences.tray = false;
    if let Err(error) = apply(&preferences) {
        eprintln!("{error:#}");
    }
}

fn icon(size: usize, level: Option<(f64, bool)>) -> ksni::Icon {
    const GREY: [u8; 4] = [0xFF, 0x9A, 0x9A, 0x9A];
    const GREEN: [u8; 4] = [0xFF, 0x44, 0xD6, 0x2C];
    const YELLOW: [u8; 4] = [0xFF, 0xFF, 0xD0, 0x00];
    const RED: [u8; 4] = [0xFF, 0xFF, 0x3B, 0x30];
    const CYAN: [u8; 4] = [0xFF, 0x00, 0xB7, 0xFF];

    let mut data = vec![0; size * size * 4];
    let mut put = |x: usize, y: usize, color: [u8; 4]| {
        if x < size && y < size {
            let at = (y * size + x) * 4;
            data[at..at + 4].copy_from_slice(&color);
        }
    };
    let stroke = (size / 11).max(1);
    let body_right = size - stroke;
    let top = size * 5 / 22;
    let body_height = size * 12 / 22;
    let bottom = top + body_height;
    let inner_left = stroke;
    let inner_right = body_right - stroke;
    let inner_top = top + stroke;
    let inner_bottom = bottom - stroke;
    let nub_height = body_height / 3;
    let nub_top = top + (body_height - nub_height) / 2;

    for y in nub_top..nub_top + nub_height {
        for x in body_right..size {
            put(x, y, GREY);
        }
    }
    for y in top..bottom {
        for x in 0..body_right {
            let edge = x < stroke || x >= inner_right || y < inner_top || y >= inner_bottom;
            if edge {
                put(x, y, GREY);
            }
        }
    }
    if let Some((percent, charging)) = level {
        let color = if charging {
            CYAN
        } else if percent <= 15.0 {
            RED
        } else if percent <= 30.0 {
            YELLOW
        } else {
            GREEN
        };
        let inner_width = inner_right - inner_left;
        let filled = ((percent.clamp(0.0, 100.0) / 100.0) * inner_width as f64).round() as usize;
        for y in inner_top..inner_bottom {
            for x in inner_left..inner_left + filled.min(inner_width) {
                put(x, y, color);
            }
        }
    }
    ksni::Icon {
        width: size as i32,
        height: size as i32,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opaque(icon: &ksni::Icon) -> usize {
        icon.data
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] != 0)
            .count()
    }

    #[test]
    fn icon_has_expected_size_and_fills_proportionally() {
        for size in [22, 44] {
            assert_eq!(icon(size, None).data.len(), size * size * 4);
        }
        let fuller = icon(22, Some((80.0, false)));
        let emptier = icon(22, Some((20.0, false)));
        assert!(opaque(&fuller) > opaque(&emptier));

        let half = icon(22, Some((50.0, false)));
        let at = (11 * 22 + 2) * 4;
        assert_eq!(half.data[at..at + 4], [0xFF, 0x44, 0xD6, 0x2C]);
    }

    #[test]
    fn view_filters_hidden_devices_and_finds_the_lowest_battery() {
        let readings = Readings {
            devices: vec![(
                "A1".into(),
                "Razer Mouse".into(),
                Battery {
                    percent: Some(80.0),
                    charging: false,
                },
            )],
            headset: Some(crate::pairing::Headset {
                name: "Razer Nari".into(),
                battery: Some(Battery {
                    percent: Some(20.0),
                    charging: true,
                }),
            }),
        };
        let view = View::new(&readings, &[], true);
        assert_eq!(view.lowest(), Some((20.0, true)));
        let view = View::new(&readings, &[HEADSET_ID.into()], false);
        assert_eq!(view.lowest(), Some((80.0, false)));
        assert!(view.headset.is_none());
    }

    #[test]
    fn an_updated_app_keeps_its_path() {
        for path in ["/opt/solid-snek", "/opt/solid-snek (deleted)"] {
            assert_eq!(
                installed_path(path.into()),
                PathBuf::from("/opt/solid-snek")
            );
        }
    }

    #[test]
    fn desktop_entry_quotes_exec_specials() {
        assert_eq!(quote_exec_arg("/usr/bin/snake"), "\"/usr/bin/snake\"");
        assert_eq!(
            quote_exec_arg("a\"b`c$d\\e%f"),
            r#""a\\"b\\`c\\$d\\\\e%%f""#
        );
        let entry = desktop_entry("/opt/Solid Snek");
        assert!(entry.contains("Exec=\"/opt/Solid Snek\" background\n"));
        assert!(entry.contains("NoDisplay=true\n"));
    }
}
