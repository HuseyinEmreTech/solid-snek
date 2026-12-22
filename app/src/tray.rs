//! Sistem tepsisinde cihazların pil durumunu gösteren arka plan süreci.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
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
use crate::tray_icon::{Entry, IconFiles, Kind};

const TRAY_BUS: &str = "io.github.HuseyinEmreTech.SolidSnek.Tray";
const WINDOW_BUS: &str = "io.github.HuseyinEmreTech.SolidSnek";
const WATCHER_BUS: &str = "org.kde.StatusNotifierWatcher";
const TITLE: &str = "Solid Snek";
const TICK: Duration = Duration::from_secs(2);
const FAST_TICK: Duration = Duration::from_millis(500);
const READ_INTERVAL: Duration = Duration::from_secs(60);
const LIGHT_INTERVAL: Duration = Duration::from_secs(30);
const EXTENSION_UUID: &str = "appindicatorsupport@rgcjonas.gmail.com";
const USB_ROOT: &str = "/sys/bus/usb/devices";
const REREAD_DELAY: Duration = Duration::from_secs(4);
const ANIM_INTERVAL: Duration = Duration::from_millis(500);
const WIDE_SIZE: usize = 22;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    Present,
    ExtensionMissing,
    ExtensionOff,
    Missing,
}

#[derive(Debug, Clone, Default)]
struct Readings {
    devices: Vec<(String, String, String, Battery)>,
    headset: Option<Headset>,
}

#[derive(Debug, Clone, PartialEq)]
struct View {
    devices: Vec<(String, String, String, Battery)>,
    headset: Option<Headset>,
    window_open: bool,
}

impl View {
    fn new(readings: &Readings, hidden: &[String], window_open: bool) -> Self {
        let devices = readings
            .devices
            .iter()
            .filter(|(serial, _, _, _)| !hidden.contains(serial))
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
            .map(|(_, name, _, battery)| {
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

    fn entries(&self) -> Vec<Entry> {
        let mut entries: Vec<Entry> = self
            .devices
            .iter()
            .map(|(_, _, kind, battery)| Entry {
                kind: Kind::parse(kind),
                battery: Some(*battery),
            })
            .collect();
        if let Some(headset) = &self.headset {
            entries.push(Entry {
                kind: Kind::Headset,
                battery: headset.battery,
            });
        }
        entries
    }

    fn lowest_entry(&self) -> Option<Entry> {
        let entries = self.entries();
        let mut lowest: Option<(f64, Entry)> = None;
        for &entry in &entries {
            if let Some(percent) = entry.percent()
                && lowest.as_ref().is_none_or(|(low, _)| percent < *low)
            {
                lowest = Some((percent, entry));
            }
        }
        lowest
            .map(|(_, entry)| entry)
            .or_else(|| entries.first().copied())
    }

    fn lowest(&self) -> Option<(f64, bool)> {
        let mut lowest: Option<(f64, bool)> = None;
        for entry in self.entries() {
            if let Some(percent) = entry.percent() {
                let charging = entry.charging();
                if lowest.is_none_or(|(low, _)| percent < low) {
                    lowest = Some((percent, charging));
                }
            }
        }
        lowest
    }
}

fn read() -> (Readings, bool) {
    let client = Client::connect().ok();
    let devices = client
        .as_ref()
        .and_then(|client| client.batteries().ok())
        .unwrap_or_default();
    let animations = client
        .as_ref()
        .is_none_or(|client| client.animations_enabled());
    let headset = pairing::headset_status();
    (Readings { devices, headset }, animations)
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

fn shows_wide_icon(connection: &Connection) -> bool {
    let gnome = std::env::var("XDG_CURRENT_DESKTOP")
        .is_ok_and(|desktop| desktop.to_ascii_lowercase().contains("gnome"))
        || has_owner(connection, "org.gnome.Shell");
    gnome && matches!(extension_info(connection), ExtensionInfo::State(1.0))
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
    wide: bool,
    animations: bool,
    frame: usize,
    files: IconFiles,
    icon_file: Option<PathBuf>,
}

impl StatusTray {
    fn new(view: View, connection: Connection, wide: bool, animations: bool, frame: usize) -> Self {
        let mut tray = Self {
            view,
            connection,
            wide,
            animations,
            frame,
            files: IconFiles::new(icon_dir()),
            icon_file: None,
        };
        tray.refresh_icon();
        tray
    }

    fn refresh_icon(&mut self) {
        if !self.wide {
            self.icon_file = None;
            self.files.clear();
            return;
        }
        let entries = self.view.entries();
        if entries.is_empty() {
            self.icon_file = None;
            self.files.clear();
            return;
        }
        let image = crate::tray_icon::render_wide(&entries, WIDE_SIZE, self.frame, self.animations);
        let written = crate::tray_icon::encode_png(&image)
            .map_err(anyhow::Error::from)
            .and_then(|png| self.files.show(&png).map_err(anyhow::Error::from));
        match written {
            Ok(path) => self.icon_file = Some(path),
            Err(error) => {
                eprintln!("{error:#}");
                self.icon_file = None;
                self.files.clear();
            }
        }
    }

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

    fn icon_name(&self) -> String {
        self.icon_file
            .as_ref()
            .map_or_else(String::new, |path| path.to_string_lossy().into_owned())
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        if self.wide && self.icon_file.is_some() {
            return Vec::new();
        }
        let entry = self.view.lowest_entry();
        [22usize, 44]
            .into_iter()
            .map(|size| {
                let image = crate::tray_icon::render_square(
                    entry.as_ref(),
                    size,
                    self.frame,
                    self.animations,
                );
                to_icon(&image)
            })
            .collect()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: TITLE.into(),
            description: self.view.lines().join("\n"),
            ..Default::default()
        }
    }

    fn x_ayatana_label(&self) -> String {
        if self.wide && self.icon_file.is_some() {
            return String::new();
        }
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
    let mut animations = true;
    let mut next_read = Instant::now();
    let mut usb = razer_usb(Path::new(USB_ROOT));
    let mut reread_at: Option<Instant> = None;
    let mut wide = false;
    let mut frame = 0usize;
    let mut next_frame = Instant::now();
    let mut animating = false;
    let mut handle: Option<ksni::blocking::Handle<StatusTray>> = None;
    let mut shown: Option<(View, usize, bool, bool)> = None;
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
            let current_usb = razer_usb(Path::new(USB_ROOT));
            if current_usb != usb {
                usb = current_usb;
                reread_at = Some(now + REREAD_DELAY);
            }
            let usb_due = reread_at.is_some_and(|at| now >= at);
            if now >= next_read || usb_due {
                if usb_due {
                    reread_at = None;
                }
                (readings, animations) = read();
                // Oturum açılırken eklenti bu süreçten sonra yüklenebilir.
                wide = shows_wide_icon(&connection);
                next_read = now + READ_INTERVAL;
            }
            let view = View::new(&readings, &preferences.hidden, window_open);
            let entries = view.entries();
            let visible_charging = if wide {
                crate::tray_icon::any_charging(&entries)
            } else {
                view.lowest().is_some_and(|(_, charging)| charging)
            };
            let animate = animations && visible_charging;
            if animate {
                if !animating {
                    frame = 0;
                    next_frame = now + ANIM_INTERVAL;
                }
                if now >= next_frame {
                    frame = (frame + 1) % crate::tray_icon::FRAMES;
                    next_frame = now + ANIM_INTERVAL;
                }
            } else {
                frame = 0;
            }
            animating = animate;
            let key = (view.clone(), frame, animations, wide);
            if shown.as_ref() != Some(&key) {
                if let Some(handle) = &handle {
                    let next_view = view.clone();
                    handle.update(move |tray| {
                        tray.view = next_view;
                        tray.frame = frame;
                        tray.animations = animations;
                        tray.wide = wide;
                        tray.refresh_icon();
                    });
                } else {
                    let tray =
                        StatusTray::new(view.clone(), connection.clone(), wide, animations, frame);
                    let spawned = tray.assume_sni_available(true).spawn().context(t(
                        "tepsi simgesi başlatılamadı",
                        "could not start the tray icon",
                    ))?;
                    handle = Some(spawned);
                }
                shown = Some(key);
            }
        } else {
            animating = false;
            if let Some(handle) = handle.take() {
                handle.shutdown().wait();
                shown = None;
            }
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
        sleep(if preferences.background || animating {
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

fn razer_usb(root: &Path) -> Vec<(String, String)> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut devices = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(vendor) = fs::read_to_string(dir.join("idVendor")) else {
            continue;
        };
        if !vendor.trim().eq_ignore_ascii_case("1532") {
            continue;
        }
        let product = fs::read_to_string(dir.join("idProduct")).unwrap_or_default();
        devices.push((
            entry.file_name().to_string_lossy().into_owned(),
            product.trim().to_ascii_lowercase(),
        ));
    }
    devices.sort();
    devices
}

fn icon_dir() -> PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute());
    runtime.map_or_else(
        || std::env::temp_dir().join(format!("solid-snek-{}", std::process::id())),
        |dir| dir.join("solid-snek"),
    )
}

fn to_icon(image: &crate::tray_icon::Image) -> ksni::Icon {
    let mut data = Vec::with_capacity(image.data.len());
    for pixel in image.data.as_chunks::<4>().0 {
        data.extend_from_slice(&[pixel[3], pixel[0], pixel[1], pixel[2]]);
    }
    ksni::Icon {
        width: image.width as i32,
        height: image.height as i32,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_icon_converts_to_argb_pixmap() {
        let entry = Entry {
            kind: Kind::Mouse,
            battery: Some(Battery {
                percent: Some(50.0),
                charging: false,
            }),
        };
        let image = crate::tray_icon::render_square(Some(&entry), 22, 0, false);
        let icon = to_icon(&image);
        assert_eq!((icon.width, icon.height), (22, 22));
        assert_eq!(icon.data.len(), 22 * 22 * 4);
        assert!(
            icon.data
                .as_chunks::<4>()
                .0
                .contains(&[0xFF, 0x44, 0xD6, 0x2C])
        );
    }

    #[test]
    fn view_filters_hidden_devices_and_finds_the_lowest_battery() {
        let readings = Readings {
            devices: vec![(
                "A1".into(),
                "Razer Mouse".into(),
                "mouse".into(),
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
                product: None,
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
    fn usb_detection_notices_razer_changes() {
        let root = std::env::temp_dir().join(format!("solid-snek-usb-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let device = |name: &str, vendor: &str, product: &str| {
            let dir = root.join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("idVendor"), vendor).unwrap();
            fs::write(dir.join("idProduct"), product).unwrap();
        };
        device("1-1", "1532\n", "0084\n");
        device("1-2", "1234\n", "0001\n");
        let first = razer_usb(&root);
        assert_eq!(first, vec![("1-1".to_owned(), "0084".to_owned())]);
        device("1-3", "1532\n", "0537\n");
        let changed = razer_usb(&root);
        assert_ne!(changed, first);
        assert_eq!(changed.len(), 2);
        fs::remove_dir_all(root.join("1-1")).unwrap();
        assert_ne!(razer_usb(&root), changed);
        let _ = fs::remove_dir_all(&root);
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
