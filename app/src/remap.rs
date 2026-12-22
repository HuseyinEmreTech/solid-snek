//! Tuş yeniden eşleme ve makrolar. `rustyrazer remap` alt komutu burada yaşar.
//!
//! Gerçek aygıtlara dokunan tek yer `run_loop`'tur; tüm kararlar I/O'suz `Engine`'de
//! alınır, böylece davranışın tamamı birim testlerle sınanabilir.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use evdev::uinput::VirtualDevice;
use evdev::{
    AttributeSet, BusType, Device, EventType, InputEvent, InputId, KeyCode, RelativeAxisCode,
    UinputAbsSetup,
};
use serde::Deserialize;
use signal_hook::consts::{SIGINT, SIGTERM};

/// Sanal aygıtın adı; kendimizi eşleştirmemek için BUS_VIRTUAL da elenir.
const VIRTUAL_NAME: &[u8] = b"rustyrazer remap";

// Yapılandırma

#[derive(Debug, Deserialize)]
struct Config {
    #[serde(default)]
    device: Vec<DeviceConfig>,
}

#[derive(Debug, Deserialize)]
struct DeviceConfig {
    name: String,
    #[serde(default)]
    rule: Vec<RuleConfig>,
}

#[derive(Debug, Deserialize)]
struct RuleConfig {
    from: String,
    #[serde(default)]
    keys: Option<Vec<String>>,
    #[serde(default, rename = "macro")]
    macro_steps: Option<Vec<MacroStepConfig>>,
    #[serde(default)]
    repeat: Option<Repeat>,
    #[serde(default)]
    disabled: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum MacroStepConfig {
    Press { press: String },
    Release { release: String },
    Tap { tap: String },
    Wait { wait_ms: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Repeat {
    Once,
    Hold,
    Toggle,
}

impl Repeat {
    fn label(self) -> &'static str {
        match self {
            Repeat::Once => "once",
            Repeat::Hold => "hold",
            Repeat::Toggle => "toggle",
        }
    }
}

// İç model

#[derive(Debug, Clone)]
enum Action {
    Disabled,
    Chord { keys: Vec<KeyCode> },
    Macro { steps: Vec<Step>, repeat: Repeat },
}

impl Action {
    fn summary(&self) -> String {
        match self {
            Action::Disabled => "devre dışı".to_owned(),
            Action::Chord { keys } => {
                let names = keys
                    .iter()
                    .map(|key| format!("{key:?}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("tuşlar: {names}")
            }
            Action::Macro { steps, repeat } => {
                format!("makro ({} adım, {})", steps.len(), repeat.label())
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Step {
    Press(KeyCode),
    Release(KeyCode),
    Tap(KeyCode),
    Wait(Duration),
}

#[derive(Debug)]
struct Rule {
    from: KeyCode,
    action: Action,
}

#[derive(Debug)]
struct DeviceEngine {
    name: String,
    rules: Vec<Rule>,
    by_key: HashMap<KeyCode, usize>,
    states: Vec<RuleState>,
}

#[derive(Debug)]
struct RuleState {
    kind: StateKind,
    /// Bu kuralın şu an basılı tuttuğu tuşlar, basılma sırasıyla.
    held: Vec<KeyCode>,
}

impl RuleState {
    fn idle() -> Self {
        Self {
            kind: StateKind::Idle,
            held: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StateKind {
    Idle,
    Chord,
    Macro { step: usize, next_due: Instant },
}

#[derive(Debug)]
struct Engine {
    devices: Vec<DeviceEngine>,
}

// Ayrıştırma ve doğrulama

fn parse_key(name: &str) -> Result<KeyCode> {
    name.parse::<KeyCode>()
        .map_err(|_| anyhow::anyhow!("bilinmeyen tuş adı: {name}"))
}

fn resolve_step(step: MacroStepConfig) -> Result<Step> {
    Ok(match step {
        MacroStepConfig::Press { press } => Step::Press(parse_key(&press)?),
        MacroStepConfig::Release { release } => Step::Release(parse_key(&release)?),
        MacroStepConfig::Tap { tap } => Step::Tap(parse_key(&tap)?),
        MacroStepConfig::Wait { wait_ms } => Step::Wait(Duration::from_millis(wait_ms)),
    })
}

fn total_wait_ms(steps: &[Step]) -> u64 {
    steps
        .iter()
        .map(|step| match step {
            Step::Wait(duration) => duration.as_millis() as u64,
            _ => 0,
        })
        .sum()
}

fn resolve_action(device: &str, rule: RuleConfig) -> Result<Action> {
    let RuleConfig {
        from,
        keys,
        macro_steps,
        repeat,
        disabled,
    } = rule;
    let repeat = repeat.unwrap_or(Repeat::Once);
    match (keys, macro_steps, disabled == Some(true)) {
        (Some(keys), None, false) => {
            let keys = keys
                .iter()
                .map(|key| parse_key(key))
                .collect::<Result<Vec<_>>>()?;
            Ok(Action::Chord { keys })
        }
        (None, Some(steps), false) => {
            ensure!(
                !steps.is_empty(),
                "cihaz \"{device}\": \"{from}\" makrosu boş olamaz"
            );
            let steps = steps
                .into_iter()
                .map(resolve_step)
                .collect::<Result<Vec<_>>>()?;
            if matches!(repeat, Repeat::Hold | Repeat::Toggle) {
                ensure!(
                    total_wait_ms(&steps) > 0,
                    "cihaz \"{device}\": \"{from}\" hold/toggle makrosunun toplam bekleme süresi 0 ms olamaz (döngü sonsuz döner)"
                );
            }
            Ok(Action::Macro { steps, repeat })
        }
        (None, None, true) => Ok(Action::Disabled),
        _ => bail!(
            "cihaz \"{device}\": \"{from}\" kuralında keys, macro ve disabled'dan tam olarak biri bulunmalı"
        ),
    }
}

impl DeviceEngine {
    fn new(config: DeviceConfig) -> Result<Self> {
        let DeviceConfig { name, rule } = config;
        let mut rules = Vec::new();
        let mut by_key = HashMap::new();
        for rule in rule {
            let from = parse_key(&rule.from)?;
            ensure!(
                by_key.insert(from, rules.len()).is_none(),
                "cihaz \"{name}\": \"{}\" kuralı iki kez tanımlı",
                rule.from
            );
            let action = resolve_action(&name, rule)?;
            rules.push(Rule { from, action });
        }
        let states = (0..rules.len()).map(|_| RuleState::idle()).collect();
        Ok(Self {
            name,
            rules,
            by_key,
            states,
        })
    }
}

impl Engine {
    fn new(config: Config) -> Result<Self> {
        let devices = config
            .device
            .into_iter()
            .map(DeviceEngine::new)
            .collect::<Result<Vec<_>>>()?;
        Ok(Self { devices })
    }

    /// Bir aygıttan gelen olayı işler; eşlenmemiş olaylar aynen geçer.
    fn process(&mut self, device: usize, event: InputEvent, now: Instant) -> Vec<InputEvent> {
        if event.event_type() != EventType::KEY {
            return vec![event];
        }
        self.devices[device].process(event, now)
    }

    /// Makro zamanlayıcılarını ilerletir; bekleyen adımların süresi dolduysa olay üretir.
    fn poll(&mut self, now: Instant) -> Vec<InputEvent> {
        let mut out = Vec::new();
        for device in &mut self.devices {
            out.extend(device.poll(now));
        }
        out
    }

    fn is_macro_running(&self) -> bool {
        self.devices
            .iter()
            .flat_map(|device| &device.states)
            .any(|state| matches!(state.kind, StateKind::Macro { .. }))
    }

    /// Motorun basılı tuttuğu tüm tuşları bırakır (çıkışta).
    fn shutdown(&mut self) -> Vec<InputEvent> {
        let mut out = Vec::new();
        for device in &mut self.devices {
            for index in 0..device.states.len() {
                out.extend(device.cancel_rule(index));
            }
        }
        out
    }

    /// Sanal aygıtın bildirmesi gereken tüm çıktı tuşlarını sete ekler.
    fn collect_output_keys(&self, keys: &mut AttributeSet<KeyCode>) {
        for device in &self.devices {
            for rule in &device.rules {
                match &rule.action {
                    Action::Chord { keys: chord } => {
                        for &key in chord {
                            keys.insert(key);
                        }
                    }
                    Action::Macro { steps, .. } => {
                        for step in steps {
                            if let Step::Press(key) | Step::Release(key) | Step::Tap(key) = step {
                                keys.insert(*key);
                            }
                        }
                    }
                    Action::Disabled => {}
                }
            }
        }
    }

    fn summary(&self) -> String {
        let mut out = String::new();
        for device in &self.devices {
            out.push_str(&format!("Cihaz: {}\n", device.name));
            for rule in &device.rules {
                out.push_str(&format!("  {:?} -> {}\n", rule.from, rule.action.summary()));
            }
        }
        out
    }
}

// Motor davranışı

impl DeviceEngine {
    fn process(&mut self, event: InputEvent, now: Instant) -> Vec<InputEvent> {
        let code = KeyCode::new(event.code());
        let Some(&index) = self.by_key.get(&code) else {
            return vec![event];
        };
        match self.rules[index].action.clone() {
            Action::Disabled => Vec::new(),
            Action::Chord { keys } => self.chord(index, &keys, event.value()),
            Action::Macro { steps, repeat } => {
                self.macro_key(index, &steps, repeat, event.value(), now)
            }
        }
    }

    fn chord(&mut self, index: usize, keys: &[KeyCode], value: i32) -> Vec<InputEvent> {
        let state = &mut self.states[index];
        match value {
            0 => {
                state.kind = StateKind::Idle;
                std::mem::take(&mut state.held)
                    .into_iter()
                    .rev()
                    .map(|key| key_event(key, 0))
                    .collect()
            }
            1 => {
                if state.kind == StateKind::Idle {
                    state.held = keys.to_vec();
                    state.kind = StateKind::Chord;
                    keys.iter().map(|&key| key_event(key, 1)).collect()
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }

    fn macro_key(
        &mut self,
        index: usize,
        steps: &[Step],
        repeat: Repeat,
        value: i32,
        now: Instant,
    ) -> Vec<InputEvent> {
        match value {
            1 => {
                if self.states[index].kind == StateKind::Idle {
                    self.start_macro(index, now);
                    self.tick_macro(index, steps, repeat, now)
                } else if repeat == Repeat::Toggle {
                    self.cancel_rule(index)
                } else {
                    Vec::new()
                }
            }
            0 if repeat == Repeat::Hold => self.cancel_rule(index),
            _ => Vec::new(),
        }
    }

    fn start_macro(&mut self, index: usize, now: Instant) {
        self.states[index].kind = StateKind::Macro {
            step: 0,
            next_due: now,
        };
    }

    /// Makroyu zaman elverdiği kadar ilerletir; döngü bittiğinde once'ı bitirir,
    /// hold/toggle'ı baştan başlatır.
    fn tick_macro(
        &mut self,
        index: usize,
        steps: &[Step],
        repeat: Repeat,
        now: Instant,
    ) -> Vec<InputEvent> {
        let mut out = self.advance(index, steps, now);
        while let StateKind::Macro { step, next_due } = self.states[index].kind {
            // Döngü tamamlandıysa ve bekleyen süre kalmadıysa yeniden başla/bitir.
            if step < steps.len() || now < next_due {
                break;
            }
            match repeat {
                Repeat::Once => {
                    self.states[index].kind = StateKind::Idle;
                    break;
                }
                Repeat::Hold | Repeat::Toggle => {
                    self.states[index].kind = StateKind::Macro {
                        step: 0,
                        next_due: now,
                    };
                    out.extend(self.advance(index, steps, now));
                }
            }
        }
        out
    }

    /// İlk `wait` adımına kadar olan adımları çalıştırır ve olayları döndürür.
    fn advance(&mut self, index: usize, steps: &[Step], now: Instant) -> Vec<InputEvent> {
        let mut out = Vec::new();
        while let StateKind::Macro { step, next_due } = self.states[index].kind {
            if now < next_due || step >= steps.len() {
                break;
            }
            match &steps[step] {
                Step::Press(key) => {
                    self.states[index].held.push(*key);
                    out.push(key_event(*key, 1));
                    self.states[index].kind = StateKind::Macro {
                        step: step + 1,
                        next_due,
                    };
                }
                Step::Release(key) => {
                    self.release_key(index, *key);
                    out.push(key_event(*key, 0));
                    self.states[index].kind = StateKind::Macro {
                        step: step + 1,
                        next_due,
                    };
                }
                Step::Tap(key) => {
                    out.push(key_event(*key, 1));
                    out.push(key_event(*key, 0));
                    self.states[index].kind = StateKind::Macro {
                        step: step + 1,
                        next_due,
                    };
                }
                Step::Wait(duration) => {
                    self.states[index].kind = StateKind::Macro {
                        step: step + 1,
                        next_due: now + *duration,
                    };
                    break;
                }
            }
        }
        out
    }

    fn release_key(&mut self, index: usize, key: KeyCode) {
        if let Some(position) = self.states[index].held.iter().position(|&held| held == key) {
            self.states[index].held.remove(position);
        }
    }

    /// Kuralı iptal eder ve basılı tuşları ters sırada bırakır.
    fn cancel_rule(&mut self, index: usize) -> Vec<InputEvent> {
        let state = &mut self.states[index];
        state.kind = StateKind::Idle;
        std::mem::take(&mut state.held)
            .into_iter()
            .rev()
            .map(|key| key_event(key, 0))
            .collect()
    }

    fn poll(&mut self, now: Instant) -> Vec<InputEvent> {
        let mut out = Vec::new();
        for index in 0..self.rules.len() {
            if !matches!(self.states[index].kind, StateKind::Macro { .. }) {
                continue;
            }
            let (steps, repeat) = match &self.rules[index].action {
                Action::Macro { steps, repeat } => (steps.clone(), *repeat),
                _ => continue,
            };
            out.extend(self.tick_macro(index, &steps, repeat, now));
        }
        out
    }
}

fn key_event(code: KeyCode, value: i32) -> InputEvent {
    InputEvent::new(EventType::KEY.0, code.0, value)
}

// Yapılandırma yükleme

fn config_path() -> Result<PathBuf> {
    let dir = match std::env::var_os("XDG_CONFIG_HOME").filter(|dir| !dir.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => {
            let home = std::env::var_os("HOME").context("HOME ortam değişkeni tanımlı değil")?;
            PathBuf::from(home).join(".config")
        }
    };
    Ok(dir.join("rustyrazer").join("remap.toml"))
}

fn load_engine() -> Result<Engine> {
    let path = config_path()?;
    let text = fs::read_to_string(&path)
        .with_context(|| format!("yapılandırma okunamadı: {}", path.display()))?;
    let config: Config = toml::from_str(&text)
        .with_context(|| format!("yapılandırma ayrıştırılamadı: {}", path.display()))?;
    Engine::new(config)
}

// Komut satırı

/// `rustyrazer remap` alt komutunun seçenekleri.
#[derive(Args)]
pub struct RemapArgs {
    /// Yalnızca yapılandırmayı denetleyip özet yazdırır.
    #[arg(long)]
    pub check: bool,
    /// Okunabilen giriş aygıtlarının adlarını listeler.
    #[arg(long)]
    pub devices: bool,
}

pub fn run(args: RemapArgs) -> Result<()> {
    if args.devices {
        return list_devices();
    }
    let engine = load_engine()?;
    if args.check {
        print!("{}", engine.summary());
        println!("yapılandırma geçerli.");
        return Ok(());
    }
    run_loop(engine)
}

fn list_devices() -> Result<()> {
    let mut found = false;
    for (path, device) in evdev::enumerate() {
        if let Some(name) = device.name() {
            println!("{name} [{}]", path.display());
            found = true;
        }
    }
    ensure!(
        found,
        "/dev/input altında okunabilir aygıt yok; input grubuna üye misin ya da /dev/input erişimin var mı?"
    );
    Ok(())
}

// Çalışma döngüsü

fn run_loop(mut engine: Engine) -> Result<()> {
    let mut opened = open_devices(&engine);
    ensure!(
        !opened.is_empty(),
        "yapılandırmayla eşleşen aygıt bulunamadı; /dev/input erişimini ve aygıt adlarını kontrol et"
    );
    let mut virtual_device = build_virtual_device(&opened, &engine)?;

    let term = Arc::new(AtomicBool::new(false));
    signal_hook::flag::register(SIGINT, Arc::clone(&term))?;
    signal_hook::flag::register(SIGTERM, Arc::clone(&term))?;

    for (device, _) in &mut opened {
        let name = device.name().unwrap_or("cihaz").to_owned();
        wait_idle(device, &term)?;
        device
            .grab()
            .with_context(|| format!("{name} yakalanamadı"))?;
    }

    let result = pump(&mut opened, &mut virtual_device, &mut engine, &term);

    // Hangi nedenle çıkarsak çıkalım basılı tuşları bırak.
    let releases = engine.shutdown();
    for frame in frames(&releases) {
        virtual_device.emit(frame).ok();
    }
    result
}

/// Aygıtta hiçbir tuş basılı kalmayana kadar bekler; aksi halde yakalama tuşu asılı bırakır.
fn wait_idle(device: &Device, term: &AtomicBool) -> Result<()> {
    loop {
        if device.get_key_state()?.iter().next().is_none() {
            return Ok(());
        }
        ensure!(!term.load(Ordering::Relaxed), "çıkış isteği alındı");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn open_devices(engine: &Engine) -> Vec<(Device, usize)> {
    let mut opened = Vec::new();
    for (_, device) in evdev::enumerate() {
        // Kendi sanal aygıtımızı (ve diğer uinput aygıtlarını) eşleştirme.
        if device.input_id().bus_type() == BusType::BUS_VIRTUAL {
            continue;
        }
        let Some(name) = device.name() else { continue };
        let needle = name.to_lowercase();
        for (index, configured) in engine.devices.iter().enumerate() {
            if needle.contains(&configured.name.to_lowercase()) {
                opened.push((device, index));
                break;
            }
        }
    }
    opened
}

fn build_virtual_device(opened: &[(Device, usize)], engine: &Engine) -> Result<VirtualDevice> {
    let mut keys = AttributeSet::<KeyCode>::new();
    let mut rel = AttributeSet::<RelativeAxisCode>::new();
    let mut abs: Vec<UinputAbsSetup> = Vec::new();
    let mut seen_abs = HashSet::new();
    for (device, _) in opened {
        if let Some(supported) = device.supported_keys() {
            for key in supported.iter() {
                keys.insert(key);
            }
        }
        if let Some(supported) = device.supported_relative_axes() {
            for axis in supported.iter() {
                rel.insert(axis);
            }
        }
        if let Ok(axes) = device.get_absinfo() {
            for (axis, info) in axes {
                if seen_abs.insert(axis) {
                    abs.push(UinputAbsSetup::new(axis, info));
                }
            }
        }
    }
    engine.collect_output_keys(&mut keys);

    let mut builder = VirtualDevice::builder().map_err(uinput_error)?;
    builder = builder
        .name(VIRTUAL_NAME)
        // Kütüphanenin varsayılanı USB'dir; open_devices kendi cihazımızı bu etiketten tanır.
        .input_id(InputId::new(BusType::BUS_VIRTUAL, 0, 0, 0))
        .with_keys(&keys)
        .map_err(uinput_error)?;
    if rel.iter().next().is_some() {
        builder = builder.with_relative_axes(&rel).map_err(uinput_error)?;
    }
    for axis in &abs {
        builder = builder.with_absolute_axis(axis).map_err(uinput_error)?;
    }
    builder.build().map_err(uinput_error)
}

fn uinput_error(error: io::Error) -> anyhow::Error {
    let hint = match error.kind() {
        io::ErrorKind::PermissionDenied => {
            " /dev/uinput için yazma izni yok (uinput grubuna üye ol ya da izinleri düzelt)"
        }
        io::ErrorKind::NotFound => " /dev/uinput yok (`sudo modprobe uinput`)",
        _ => "",
    };
    anyhow::anyhow!("sanal aygıt oluşturulamadı{hint}: {error}")
}

fn pump(
    opened: &mut [(Device, usize)],
    virtual_device: &mut VirtualDevice,
    engine: &mut Engine,
    term: &AtomicBool,
) -> Result<()> {
    for (device, _) in opened.iter() {
        device.set_nonblocking(true)?;
    }
    let mut fds: Vec<_> = opened
        .iter()
        .map(|(device, _)| libc::pollfd {
            fd: device.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();

    let mut emergency = HashSet::new();
    while !term.load(Ordering::Relaxed) {
        let now = Instant::now();
        let mut output = Vec::new();
        let mut exit = false;
        for (device, index) in opened.iter_mut() {
            let events = match device.fetch_events() {
                Ok(events) => events,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    return Err(error).with_context(|| "cihaz bağlantısı koptu ya da okunamadı");
                }
            };
            for event in events {
                detect_emergency(event, &mut emergency, &mut exit);
                output.extend(engine.process(*index, event, now));
            }
        }
        output.extend(engine.poll(now));
        for frame in frames(&output) {
            virtual_device.emit(frame)?;
        }
        if exit {
            break;
        }
        wait_input(&mut fds, engine.is_macro_running())?;
    }
    Ok(())
}

/// Her tuş olayı kendi SYN'ini alır: aynı karedeki bas-bırak çifti uygulamalarda kaybolabilir.
fn frames(events: &[InputEvent]) -> impl Iterator<Item = &[InputEvent]> {
    events.chunk_by(|_, next| next.event_type() != EventType::KEY)
}

/// Giriş, sinyal ya da makro zamanı gelene kadar uyur.
fn wait_input(fds: &mut [libc::pollfd], macro_running: bool) -> io::Result<()> {
    // Sinyal tam poll'dan önce gelirse çıkış en çok yarım saniye gecikir.
    let timeout_ms = if macro_running { 1 } else { 500 };
    // SAFETY: işaretçi ve uzunluk aynı dilimden gelir, dilim çağrı boyunca yaşar.
    let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) };
    if ready >= 0 {
        return Ok(());
    }
    match io::Error::last_os_error() {
        error if error.kind() == io::ErrorKind::Interrupted => Ok(()),
        error => Err(error),
    }
}

/// Sol Ctrl + Sol Alt + Backspace aynı anda basılıysa programı bitirir.
fn detect_emergency(event: InputEvent, emergency: &mut HashSet<KeyCode>, exit: &mut bool) {
    if event.event_type() != EventType::KEY {
        return;
    }
    let code = KeyCode::new(event.code());
    if !matches!(
        code,
        KeyCode::KEY_LEFTCTRL | KeyCode::KEY_LEFTALT | KeyCode::KEY_BACKSPACE
    ) {
        return;
    }
    match event.value() {
        0 => {
            emergency.remove(&code);
        }
        1 => {
            emergency.insert(code);
            if emergency.contains(&KeyCode::KEY_LEFTCTRL)
                && emergency.contains(&KeyCode::KEY_LEFTALT)
                && emergency.contains(&KeyCode::KEY_BACKSPACE)
            {
                *exit = true;
            }
        }
        _ => {}
    }
}

// Testler

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(toml_text: &str) -> Engine {
        let config: Config = toml::from_str(toml_text).expect("geçerli TOML");
        Engine::new(config).expect("geçerli yapılandırma")
    }

    fn parse_error(toml_text: &str) -> String {
        let config: Config = toml::from_str(toml_text).expect("geçerli TOML");
        Engine::new(config)
            .expect_err("hata bekleniyordu")
            .to_string()
    }

    const CHORD: &str = r#"[[device]]
name = "Cobra"
[[device.rule]]
from = "BTN_SIDE"
keys = ["KEY_LEFTCTRL", "KEY_C"]
"#;

    #[test]
    fn frames_split_a_tap_but_keep_diagonal_motion_together() {
        let motion = |axis: RelativeAxisCode| InputEvent::new(EventType::RELATIVE.0, axis.0, 5);
        let (x, y) = (
            motion(RelativeAxisCode::REL_X),
            motion(RelativeAxisCode::REL_Y),
        );
        let (press, release) = (
            key_event(KeyCode::BTN_LEFT, 1),
            key_event(KeyCode::BTN_LEFT, 0),
        );
        let events = [x, y, press, release];
        let frames: Vec<_> = frames(&events).collect();
        assert_eq!(frames, [&[x, y][..], &[press], &[release]]);
    }

    #[test]
    fn unmapped_events_pass_through() {
        let mut engine = engine(CHORD);
        let now = Instant::now();

        let key = key_event(KeyCode::KEY_A, 1);
        assert_eq!(engine.process(0, key, now), [key]);

        let motion = InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_X.0, 5);
        assert_eq!(engine.process(0, motion, now), [motion]);
    }

    #[test]
    fn chord_presses_in_order_and_releases_in_reverse() {
        let mut engine = engine(CHORD);
        let now = Instant::now();

        let press = engine.process(0, key_event(KeyCode::BTN_SIDE, 1), now);
        assert_eq!(
            press,
            [
                key_event(KeyCode::KEY_LEFTCTRL, 1),
                key_event(KeyCode::KEY_C, 1)
            ]
        );

        let release = engine.process(0, key_event(KeyCode::BTN_SIDE, 0), now);
        assert_eq!(
            release,
            [
                key_event(KeyCode::KEY_C, 0),
                key_event(KeyCode::KEY_LEFTCTRL, 0)
            ]
        );
    }

    #[test]
    fn disabled_key_is_consumed() {
        let mut engine = engine(
            r#"[[device]]
name = "Cobra"
[[device.rule]]
from = "KEY_CAPSLOCK"
disabled = true
"#,
        );
        assert!(
            engine
                .process(0, key_event(KeyCode::KEY_CAPSLOCK, 1), Instant::now())
                .is_empty()
        );
        assert!(
            engine
                .process(0, key_event(KeyCode::KEY_CAPSLOCK, 0), Instant::now())
                .is_empty()
        );
    }

    #[test]
    fn macro_once_runs_to_completion() {
        let mut engine = engine(
            r#"[[device]]
name = "Cobra"
[[device.rule]]
from = "BTN_EXTRA"
macro = [ { tap = "KEY_H" }, { wait_ms = 50 }, { press = "KEY_I" }, { release = "KEY_I" } ]
"#,
        );
        let now = Instant::now();
        let out = engine.process(0, key_event(KeyCode::BTN_EXTRA, 1), now);
        assert_eq!(
            out,
            [key_event(KeyCode::KEY_H, 1), key_event(KeyCode::KEY_H, 0)]
        );

        let later = now + Duration::from_millis(50);
        let out = engine.poll(later);
        assert_eq!(
            out,
            [key_event(KeyCode::KEY_I, 1), key_event(KeyCode::KEY_I, 0)]
        );

        assert!(engine.poll(later).is_empty());
    }

    #[test]
    fn macro_hold_repeats_and_release_cancels() {
        let mut engine = engine(
            r#"[[device]]
name = "Cobra"
[[device.rule]]
from = "BTN_EXTRA"
macro = [ { tap = "KEY_H" }, { wait_ms = 50 } ]
repeat = "hold"
"#,
        );
        let now = Instant::now();
        let out = engine.process(0, key_event(KeyCode::BTN_EXTRA, 1), now);
        assert_eq!(
            out,
            [key_event(KeyCode::KEY_H, 1), key_event(KeyCode::KEY_H, 0)]
        );

        let later = now + Duration::from_millis(50);
        let out = engine.poll(later);
        assert_eq!(
            out,
            [key_event(KeyCode::KEY_H, 1), key_event(KeyCode::KEY_H, 0)]
        );

        assert!(
            engine
                .process(0, key_event(KeyCode::BTN_EXTRA, 0), later)
                .is_empty()
        );
        assert!(engine.poll(later + Duration::from_millis(50)).is_empty());
    }

    #[test]
    fn macro_toggle_starts_and_stops() {
        let mut engine = engine(
            r#"[[device]]
name = "Cobra"
[[device.rule]]
from = "BTN_EXTRA"
macro = [ { press = "KEY_H" }, { wait_ms = 50 }, { release = "KEY_H" } ]
repeat = "toggle"
"#,
        );
        let now = Instant::now();
        let out = engine.process(0, key_event(KeyCode::BTN_EXTRA, 1), now);
        assert_eq!(out, [key_event(KeyCode::KEY_H, 1)]);

        let out = engine.process(
            0,
            key_event(KeyCode::BTN_EXTRA, 1),
            now + Duration::from_millis(10),
        );
        assert_eq!(out, [key_event(KeyCode::KEY_H, 0)]);
    }

    #[test]
    fn cancel_releases_held_keys() {
        let mut engine = engine(
            r#"[[device]]
name = "Cobra"
[[device.rule]]
from = "BTN_EXTRA"
macro = [ { press = "KEY_H" }, { wait_ms = 1000 } ]
repeat = "hold"
"#,
        );
        let now = Instant::now();
        let out = engine.process(0, key_event(KeyCode::BTN_EXTRA, 1), now);
        assert_eq!(out, [key_event(KeyCode::KEY_H, 1)]);

        let out = engine.process(0, key_event(KeyCode::BTN_EXTRA, 0), now);
        assert_eq!(out, [key_event(KeyCode::KEY_H, 0)]);
    }

    #[test]
    fn shutdown_releases_all_held_keys() {
        let mut engine = engine(CHORD);
        engine.process(0, key_event(KeyCode::BTN_SIDE, 1), Instant::now());
        let out = engine.shutdown();
        assert_eq!(
            out,
            [
                key_event(KeyCode::KEY_C, 0),
                key_event(KeyCode::KEY_LEFTCTRL, 0)
            ]
        );
    }

    #[test]
    fn shutdown_releases_macro_held_key() {
        let mut engine = engine(
            r#"[[device]]
name = "Cobra"
[[device.rule]]
from = "BTN_EXTRA"
macro = [ { press = "KEY_H" }, { wait_ms = 1000 } ]
"#,
        );
        engine.process(0, key_event(KeyCode::BTN_EXTRA, 1), Instant::now());
        assert_eq!(engine.shutdown(), [key_event(KeyCode::KEY_H, 0)]);
    }

    #[test]
    fn config_rejects_unknown_key_name() {
        let message = parse_error(
            r#"[[device]]
name = "Cobra"
[[device.rule]]
from = "KEY_DOES_NOT_EXIST"
disabled = true
"#,
        );
        assert!(message.contains("bilinmeyen tuş"), "{message}");
    }

    #[test]
    fn config_rejects_duplicate_from() {
        let message = parse_error(
            r#"[[device]]
name = "Cobra"
[[device.rule]]
from = "BTN_SIDE"
disabled = true
[[device.rule]]
from = "BTN_SIDE"
disabled = true
"#,
        );
        assert!(message.contains("iki kez"), "{message}");
    }

    #[test]
    fn config_rejects_empty_macro() {
        let message = parse_error(
            r#"[[device]]
name = "Cobra"
[[device.rule]]
from = "BTN_SIDE"
macro = []
"#,
        );
        assert!(message.contains("boş"), "{message}");
    }

    #[test]
    fn config_rejects_spinning_hold_macro() {
        let message = parse_error(
            r#"[[device]]
name = "Cobra"
[[device.rule]]
from = "BTN_SIDE"
macro = [ { tap = "KEY_H" } ]
repeat = "hold"
"#,
        );
        assert!(message.contains("0 ms"), "{message}");
    }

    #[test]
    fn config_rejects_multiple_actions() {
        let message = parse_error(
            r#"[[device]]
name = "Cobra"
[[device.rule]]
from = "BTN_SIDE"
keys = ["KEY_C"]
disabled = true
"#,
        );
        assert!(message.contains("tam olarak biri"), "{message}");
    }

    #[test]
    fn config_rejects_rule_without_action() {
        let message = parse_error(
            r#"[[device]]
name = "Cobra"
[[device.rule]]
from = "BTN_SIDE"
"#,
        );
        assert!(message.contains("tam olarak biri"), "{message}");
    }
}
