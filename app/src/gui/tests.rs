use egui_kittest::{Harness, kittest::Queryable};

use super::*;
use crate::daemon::{
    ChannelState, Channels, Dpi, DpiStages, HyperPolling, PollRate, ProfileLed, ProfileLeds,
    Setting, Settings,
};
use crate::driver::{Distro, DriverState, GroupState, RepairOutcome, Setup};
use crate::images::{Picture, Source};
use crate::lang::Language;

const BLUE: Rgb = Rgb([0, 0, 255]);

fn zone(zone: Zone, effects: &[Effect], current: Effect) -> ZoneState {
    ZoneState {
        zone,
        effects: effects.to_vec(),
        current: Some(current),
        args: EffectArgs {
            color: BLUE,
            ..EffectArgs::default()
        },
        brightness: Some(80.0),
    }
}

fn cobra() -> Device {
    let effects = [Effect::None, Effect::Static, Effect::Spectrum, Effect::Wave];
    Device {
        serial: "PM1".into(),
        name: "Razer Cobra Pro (Wireless)".into(),
        kind: "mouse".into(),
        firmware: Some("v1.0".into()),
        battery: Some(Battery {
            percent: Some(48.0),
            charging: false,
        }),
        dpi: Some(Dpi {
            x: 1600,
            y: 1600,
            max: 30000,
            single_axis: false,
        }),
        settings: Settings {
            poll_rate: Some(PollRate {
                hz: 1000,
                supported: vec![125, 500, 1000],
            }),
            game_mode: None,
            dpi_stages: Some(DpiStages {
                active: 2,
                values: vec![(800, 800), (1600, 1600)],
            }),
            idle_minutes: Some(5),
            low_battery: Some(15),
        },
        zones: vec![
            zone(Zone::Main, &effects, Effect::Wave),
            zone(Zone::Logo, &effects, Effect::Static),
            zone(Zone::Scroll, &effects, Effect::Static),
        ],
        layout: None,
        keys: None,
        frames: true,
        image_url: Some("https://example.test/mouse.png".into()),
        vid_pid: None,
        driver_version: None,
        logo_active: None,
        charge_effect: false,
        charge_colour: false,
        channels: None,
        profile_leds: None,
        macro_mode: None,
        macro_effect: None,
        scroll_mode: None,
        scroll_acceleration: None,
        scroll_smart_reel: None,
        keyswitch_optimization: None,
        hyper_polling: None,
        mug: None,
    }
}

fn blackwidow() -> Device {
    Device {
        serial: "KB1".into(),
        name: "Razer BlackWidow V4".into(),
        kind: "keyboard".into(),
        firmware: Some("v1.0".into()),
        battery: None,
        dpi: None,
        settings: Settings {
            poll_rate: Some(PollRate {
                hz: 1000,
                supported: vec![1000, 8000],
            }),
            game_mode: Some(false),
            ..Settings::default()
        },
        zones: vec![zone(Zone::Main, &Effect::ALL, Effect::Static)],
        layout: Some("tr_TR".into()),
        keys: Some(KeyColors::rainbow((8, 23))),
        frames: true,
        image_url: Some("https://example.test/keyboard.png".into()),
        vid_pid: None,
        driver_version: None,
        logo_active: None,
        charge_effect: false,
        charge_colour: false,
        channels: None,
        profile_leds: None,
        macro_mode: None,
        macro_effect: None,
        scroll_mode: None,
        scroll_acceleration: None,
        scroll_smart_reel: None,
        keyswitch_optimization: None,
        hyper_polling: None,
        mug: None,
    }
}

/// Arka plandaki iş bundan önce bitmez; yavaş bir makinede dönen simgenin görünmesini taklit eder.
const SLOW: Duration = Duration::from_millis(50);

struct Bench {
    harness: Harness<'static, App>,
    commands: Receiver<Command>,
    updates: Sender<Update>,
    shows: Receiver<Show>,
}

impl Bench {
    fn new(state: Result<Snapshot, Trouble>) -> Self {
        Self::sized(state, [1180.0, 782.0])
    }

    fn sized(state: Result<Snapshot, Trouble>, size: [f32; 2]) -> Self {
        Self::from_update(update(state, 0), size)
    }

    fn with_setup(state: Result<Snapshot, Trouble>, setup: Setup) -> Self {
        let mut update = update(state, 0);
        update.setup = Some(setup);
        Self::from_update(update, [1180.0, 760.0])
    }

    fn from_update(update: Update, size: [f32; 2]) -> Self {
        Self::from_update_with(
            update,
            size,
            Preferences::default(),
            default_picture_loader(),
        )
    }

    fn from_update_with(
        update: Update,
        size: [f32; 2],
        preferences: Preferences,
        load_picture: pictures::Loader,
    ) -> Self {
        let (command_tx, commands) = channel();
        let (updates, update_rx) = channel();
        let (stream, shows) = channel();
        updates.send(update).unwrap();
        let mut harness = Harness::builder().with_size(size).build_eframe(move |cc| {
            let mut app = App::new(
                &cc.egui_ctx,
                command_tx,
                update_rx,
                stream,
                false,
                preferences,
            );
            app.load_picture = load_picture;
            app
        });
        harness.run();
        Self {
            harness,
            commands,
            updates,
            shows,
        }
    }

    fn click(&mut self, label: &str) {
        self.harness.get_by_label(label).click();
        self.harness.run();
    }

    fn sent(&self) -> Vec<Command> {
        self.commands.try_iter().collect()
    }

    /// Dönen simge sürekli yeniden çizdirir; iş bitene kadar `run` yerine adım adım ilerlenir.
    fn click_and_wait(&mut self, label: &str, running: fn(&App) -> bool) {
        self.harness.get_by_label(label).click();
        self.harness.run_steps(4);
        for _ in 0..1000 {
            if !running(self.harness.state()) {
                self.harness.run();
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
            self.harness.step();
        }
        panic!("{label} did not finish");
    }

    fn click_settings(&mut self) {
        self.click(t("Ayarlar", "Settings"));
    }

    fn click_headset(&mut self) {
        let label = self
            .harness
            .state()
            .headset
            .as_ref()
            .map(|headset| format!("{}, {}", short_name(&headset.name), headset_hint(headset)))
            .unwrap_or_default();
        self.click(&label);
    }

    fn click_microphone(&mut self) {
        let label = self
            .harness
            .state()
            .microphone
            .as_ref()
            .map(|microphone| {
                format!(
                    "{}, {}",
                    short_name(&microphone.name),
                    microphone_hint(microphone)
                )
            })
            .unwrap_or_default();
        self.click(&label);
    }
}

fn headset_audio() -> Option<HeadsetAudio> {
    Some(HeadsetAudio {
        microphone: Control {
            muted: false,
            volume: 65,
        },
        sound: Control {
            muted: false,
            volume: 52,
        },
    })
}

fn microphone() -> Microphone {
    Microphone {
        name: "Razer Seiren V3 Mini".into(),
        control: Control {
            muted: false,
            volume: 100,
        },
        product: Some(0x056A),
    }
}

fn all_audio() -> Audio {
    Audio {
        headset: headset_audio(),
        microphone: Some(microphone()),
    }
}

fn fine_setup() -> Setup {
    setup_state(DriverState::Ready, GroupState::Fine)
}

fn setup_state(driver: DriverState, group: GroupState) -> Setup {
    Setup {
        driver,
        group,
        pkexec: true,
        distro: Distro::Other,
    }
}

fn not_built() -> DriverState {
    DriverState::NotBuilt {
        kernel: "6.12.1-test".into(),
    }
}

fn update(state: Result<Snapshot, Trouble>, commands: usize) -> Update {
    Update {
        state: Some(state),
        setup: Some(fine_setup()),
        headset: Some(Headset {
            name: "Razer Nari Essential".into(),
            battery: Some(Battery {
                percent: Some(50.0),
                charging: false,
            }),
            product: Some(0x051E),
        }),
        audio: Some(all_audio()),
        host: Host::Present,
        service: Some(service::Status::default()),
        commands,
        error: None,
    }
}

fn with(devices: Vec<Device>) -> Result<Snapshot, Trouble> {
    Ok(Snapshot {
        devices,
        sync_effects: true,
    })
}

fn effect(serial: &str, effect: Effect, args: EffectArgs) -> Command {
    Command::Effect {
        serial: serial.into(),
        zone: Zone::Main,
        effect,
        args,
    }
}

fn blue() -> EffectArgs {
    EffectArgs {
        color: BLUE,
        ..EffectArgs::default()
    }
}

#[test]
fn opening_the_window_sends_no_command() {
    let bench = Bench::new(with(vec![blackwidow(), cobra()]));
    assert_eq!(bench.sent(), []);
}

#[test]
fn a_tile_applies_its_effect_at_once_with_the_current_color() {
    let mut bench = Bench::new(with(vec![blackwidow()]));
    bench.click(t("Nefes", "Breathing"));
    assert_eq!(bench.sent(), [effect("KB1", Effect::BreathSingle, blue())]);
    bench.click(t("İki renk", "Two colors"));
    assert_eq!(bench.sent(), [effect("KB1", Effect::BreathDual, blue())]);
}

#[test]
fn a_swatch_changes_the_color_of_the_current_effect() {
    let mut bench = Bench::new(with(vec![blackwidow()]));
    bench.click("#FF0000");
    let args = EffectArgs {
        color: Rgb([255, 0, 0]),
        ..blue()
    };
    assert_eq!(bench.sent(), [effect("KB1", Effect::Static, args)]);
}

#[test]
fn per_key_mode_paints_only_the_clicked_key() {
    let mut bench = Bench::new(with(vec![blackwidow()]));
    bench.click(t("Tuş tuş", "Per key"));
    let before = KeyColors::rainbow((8, 23));
    match bench.sent().as_slice() {
        [Command::Keys { colors, .. }] => assert_eq!(colors.rows, before.rows),
        other => panic!("{other:?}"),
    }
    bench.click("Q");
    let brush = bench.harness.state().brush;
    let mut expected = before;
    expected.active = true;
    expected.set(2, 3, brush);
    assert_eq!(
        bench.sent(),
        [Command::Keys {
            serial: "KB1".into(),
            colors: expected,
        }]
    );
}

#[test]
fn choosing_an_effect_leaves_per_key_mode() {
    let mut device = blackwidow();
    device.keys.as_mut().unwrap().active = true;
    let mut bench = Bench::new(with(vec![device]));
    // Daemon tuş renklerini unutur, açılışta geri gönderilir.
    assert!(matches!(bench.sent().as_slice(), [Command::Keys { .. }]));
    bench.click(t("Dalga", "Wave"));
    assert_eq!(bench.sent(), [effect("KB1", Effect::Wave, blue())]);
    assert!(
        bench
            .harness
            .query_by_label(t("Hepsini boya", "Paint all"))
            .is_none()
    );
}

/// Oynatılan son sahne; ışık cihazların kendi efektine bırakıldıysa geri veren komutlar.
fn last_show(bench: &Bench) -> Option<Result<Scene, Vec<Command>>> {
    bench.shows.try_iter().last().map(|show| match show {
        Show::Play { scene } => Ok(*scene),
        Show::Stop | Show::Linger(_) => Err(Vec::new()),
        Show::Rest(commands) => Err(commands),
    })
}

#[test]
fn synced_devices_play_one_light_until_a_still_one_is_chosen() {
    let mut bench = Bench::new(with(vec![blackwidow(), cobra()]));
    assert!(last_show(&bench).is_none());
    bench.harness.get_by_label("BlackWidow V4 + Cobra Pro");

    bench.click(t("Sekme", "Bounce"));
    let desk = |bounce| {
        let mut desk = Desk::default();
        desk.bounce = bounce;
        Command::SaveDesk(desk)
    };
    assert_eq!(
        bench.sent(),
        [desk(true), effect("KB1", Effect::Static, blue())]
    );
    let scene = last_show(&bench).unwrap().unwrap();
    assert!(scene.bounces());

    bench.click(t("Dalga", "Wave"));
    assert_eq!(
        bench.sent(),
        [desk(false), effect("KB1", Effect::Wave, blue())]
    );
    let scene = last_show(&bench).unwrap().unwrap();
    assert!(!scene.bounces() && scene.needs_frames());

    // Son kare cihazlarda donup kalmaz.
    bench.click(t("Kapalı", "Off"));
    bench.sent();
    let off = |serial| effect(serial, Effect::None, blue());
    assert_eq!(last_show(&bench), Some(Err(vec![off("PM1"), off("KB1")])));
}

#[test]
#[allow(clippy::field_reassign_with_default)]
fn choosing_a_tempo_saves_it_and_restarts_the_stream() {
    let wave = || {
        let mut keyboard = blackwidow();
        keyboard.zones[0].current = Some(Effect::Wave);
        keyboard
    };
    let mut bench = Bench::new(with(vec![wave(), cobra()]));
    let before = last_show(&bench).unwrap().unwrap();
    bench.click(t("Hızlı", "Fast"));
    let mut fast = Desk::default();
    fast.tempo = Tempo::Fast;
    assert_eq!(bench.sent(), [Command::SaveDesk(fast)]);
    let after = last_show(&bench).unwrap().unwrap();
    assert_ne!(after, before);
    let snapshot = Snapshot {
        devices: vec![wave(), cobra()],
        sync_effects: true,
    };
    assert_eq!(after, Scene::new(&snapshot, fast).unwrap());
    bench.harness.get_by_label(t(
        "Pencere kapanınca cihazlar kendi hızına döner. Sürmesi için Ayarlar'dan \"Arka planda açık tut\"u aç.",
        "When the window closes, the devices return to their own speed. To keep it, turn on \"Keep running in the background\" in Settings.",
    ));
}

#[test]
fn tempo_choice_shows_only_while_the_shared_light_is_streamed() {
    let mut wave = blackwidow();
    wave.zones[0].current = Some(Effect::Wave);
    let alone = Bench::new(with(vec![wave]));
    assert!(
        alone
            .harness
            .query_by_label(t("Normal", "Normal"))
            .is_none()
    );
    let still = Bench::new(with(vec![blackwidow(), cobra()]));
    assert!(
        still
            .harness
            .query_by_label(t("Çok yavaş", "Very slow"))
            .is_none()
    );
    assert!(
        still
            .harness
            .query_by_label(t("Normal", "Normal"))
            .is_none()
    );
    let mut wave = blackwidow();
    wave.zones[0].current = Some(Effect::Wave);
    let shared = Bench::new(with(vec![wave, cobra()]));
    shared.harness.get_by_label(t("Normal", "Normal"));
    shared.harness.get_by_label(t("Çok hızlı", "Very fast"));
}

#[test]
fn synced_brightness_reaches_every_light_of_the_mouse() {
    let mut keyboard = blackwidow();
    keyboard.zones[0].brightness = Some(0.0);
    let mut mouse = cobra();
    mouse.zones[1].brightness = Some(0.0);
    let mut bench = Bench::new(with(vec![keyboard, mouse]));
    bench.click(t("Işığı aç", "Turn on"));
    let full = |serial: &str, zone| Command::Brightness {
        serial: serial.into(),
        zone,
        percent: 100.0,
    };
    assert_eq!(
        bench.sent(),
        [
            full("PM1", Zone::Main),
            full("PM1", Zone::Logo),
            full("PM1", Zone::Scroll),
            full("KB1", Zone::Main),
        ]
    );
}

#[test]
fn closing_the_window_gives_devices_their_own_effect_back() {
    let mut keyboard = blackwidow();
    keyboard.zones[0].current = Some(Effect::Wave);
    let mut bench = Bench::new(with(vec![keyboard, cobra()]));
    bench.shows.try_iter().for_each(drop);
    eframe::App::on_exit(bench.harness.state_mut(), None);
    let wave = |serial| effect(serial, Effect::Wave, blue());
    assert_eq!(last_show(&bench), Some(Err(vec![wave("PM1"), wave("KB1")])));
}

#[test]
fn moving_a_device_changes_the_light_that_is_playing() {
    let mut keyboard = blackwidow();
    keyboard.zones[0].current = Some(Effect::Wave);
    let mut bench = Bench::new(with(vec![keyboard, cobra()]));
    let before = last_show(&bench).unwrap().unwrap();
    let start = bench
        .harness
        .get_by_label(t("Farenin yeri", "Mouse position"))
        .rect()
        .center();
    bench.harness.drag_at(start);
    bench.harness.run();
    bench.harness.hover_at(start + vec2(40.0, 60.0));
    bench.harness.run();
    let after = last_show(&bench).unwrap().unwrap();
    assert_ne!(before, after);
    let end = bench
        .harness
        .get_by_label(t("Farenin yeri", "Mouse position"))
        .rect()
        .center();
    assert!(end.x > start.x + 20.0 && end.y > start.y + 40.0, "{end:?}");
}

#[test]
fn zooming_out_shrinks_the_devices_and_is_remembered() {
    let mut bench = Bench::new(with(vec![blackwidow(), cobra()]));
    let width = |bench: &Bench| {
        let mouse = bench
            .harness
            .get_by_label(t("Farenin yeri", "Mouse position"));
        mouse.rect().width()
    };
    let near = width(&bench);
    bench.click(t("Uzaklaştır", "Zoom out"));
    assert!(width(&bench) < near * 0.9);
    let far = Desk::default().farther().unwrap();
    assert_eq!(bench.sent(), [Command::SaveDesk(far)]);
    bench.click(t("Yakınlaştır", "Zoom in"));
    assert_eq!(width(&bench), near);
}

#[test]
fn devices_keep_their_own_light_when_sync_is_off() {
    let mut keyboard = blackwidow();
    keyboard.zones[0].current = Some(Effect::Wave);
    let bench = Bench::new(Ok(Snapshot {
        devices: vec![keyboard, cobra()],
        sync_effects: false,
    }));
    assert!(last_show(&bench).is_none());
    assert!(
        bench
            .harness
            .query_by_label(t("Farenin yeri", "Mouse position"))
            .is_none()
    );
    assert!(bench.harness.query_by_label(t("Sekme", "Bounce")).is_none());
}

#[test]
fn a_stale_snapshot_does_not_undo_a_click() {
    let mut bench = Bench::new(with(vec![blackwidow()]));
    bench.click(t("Dalga", "Wave"));
    // Komut bitmeden gelen yenileme hâlâ eski efekti taşır.
    bench
        .updates
        .send(update(with(vec![blackwidow()]), 0))
        .unwrap();
    bench.harness.run();
    bench.harness.get_by_label(t("Sağa", "To the right"));
    // Komut bitince cihazın gerçek durumu gösterilir.
    bench
        .updates
        .send(update(with(vec![blackwidow()]), 1))
        .unwrap();
    bench.harness.run();
    assert!(
        bench
            .harness
            .query_by_label(t("Sağa", "To the right"))
            .is_none()
    );
}

#[test]
fn a_state_that_arrives_during_a_press_is_asked_for_again() {
    let mut bench = Bench::new(with(vec![blackwidow()]));
    bench.click(t("Dalga", "Wave"));
    bench.sent();
    // Komutun sonucu, fare boş bir yerde basılıyken gelir.
    bench.harness.drag_at(egui::pos2(600.0, 80.0));
    bench.harness.run();
    let result = update(with(vec![blackwidow()]), 1);
    bench.updates.send(result).unwrap();
    bench.harness.run();
    assert_eq!(bench.sent(), []);
    bench.harness.drop_at(egui::pos2(600.0, 80.0));
    bench.harness.run();
    assert_eq!(bench.sent(), [Command::Refresh]);
}

#[test]
fn only_a_newer_value_of_the_same_setting_replaces_a_waiting_command() {
    let wave = effect("KB1", Effect::Wave, blue());
    assert!(effect("KB1", Effect::Static, blue()).replaces(&wave));
    assert!(!effect("KB2", Effect::Static, blue()).replaces(&wave));
    let setting = |setting| Command::Setting {
        serial: "PM1".into(),
        setting,
    };
    let idle = setting(Setting::IdleMinutes(5));
    assert!(setting(Setting::IdleMinutes(6)).replaces(&idle));
    assert!(!setting(Setting::LowBattery(10)).replaces(&idle));
    assert!(!Command::Refresh.replaces(&idle));
    let volume = Command::AudioVolume {
        channel: Channel::Microphone,
        percent: 50,
    };
    assert!(
        Command::AudioVolume {
            channel: Channel::Microphone,
            percent: 60,
        }
        .replaces(&volume)
    );
    assert!(
        !Command::AudioVolume {
            channel: Channel::Sound,
            percent: 60,
        }
        .replaces(&volume)
    );
    assert!(
        !Command::AudioMute {
            channel: Channel::Microphone,
            muted: true,
        }
        .replaces(&volume)
    );
}

#[test]
fn zones_of_a_mouse_are_set_separately() {
    let mut bench = Bench::new(with(vec![cobra()]));
    bench.click(t("Logo", "Logo"));
    bench.click(t("Spektrum", "Spectrum"));
    assert_eq!(
        bench.sent(),
        [Command::Effect {
            serial: "PM1".into(),
            zone: Zone::Logo,
            effect: Effect::Spectrum,
            args: blue(),
        }]
    );
}

#[test]
fn zero_brightness_offers_to_turn_the_light_on() {
    let mut device = cobra();
    device.zones[0].brightness = Some(0.0);
    let mut bench = Bench::new(with(vec![device]));
    bench.click(t("Işığı aç", "Turn on"));
    assert_eq!(
        bench.sent(),
        [Command::Brightness {
            serial: "PM1".into(),
            zone: Zone::Main,
            percent: 100.0,
        }]
    );
}

#[test]
fn removing_the_last_stage_selects_the_one_before_it() {
    let mut bench = Bench::new(with(vec![cobra()]));
    bench.click(t("Performans", "Performance"));
    bench.click(t("Seçiliyi sil", "Remove selected"));
    assert_eq!(
        bench.sent(),
        [Command::Setting {
            serial: "PM1".into(),
            setting: Setting::DpiStages(DpiStages {
                active: 1,
                values: vec![(800, 800)],
            }),
        }]
    );
}

#[test]
fn a_missing_daemon_can_be_started() {
    let mut bench = Bench::new(Err(Trouble::NoDaemon));
    bench.click(t("Başlat", "Start"));
    assert_eq!(bench.sent(), [Command::StartDaemon]);
}

#[test]
fn a_failed_command_is_shown() {
    let mut bench = Bench::new(with(vec![cobra()]));
    let mut failed = update(with(vec![cobra()]), 1);
    failed.error = Some("cihaz yanıt vermedi".into());
    bench.updates.send(failed).unwrap();
    bench.harness.run();
    bench.harness.get_by_label(&format!(
        "{}: cihaz yanıt vermedi",
        t("Uygulanamadı", "Not applied")
    ));
}

#[test]
fn no_device_explains_what_to_check() {
    let mut bench = Bench::new(with(Vec::new()));
    bench.click(t("Yeniden ara", "Search again"));
    assert_eq!(bench.sent(), [Command::Refresh]);
}

#[test]
fn a_working_computer_never_shows_the_setup_page() {
    let bench = Bench::new(with(vec![cobra()]));
    beat(
        &bench,
        t(
            "Önce Razer sürücüsünü kur",
            "Install the Razer driver first",
        ),
    );
    beat(
        &bench,
        t(
            "Sürücü yeni çekirdek için yeniden derlenmeli",
            "The driver must be rebuilt for the new kernel",
        ),
    );
    let bench = Bench::new(Err(Trouble::NoDaemon));
    bench.harness.get_by_label(t(
        "Işık servisi çalışmıyor",
        "The lighting service is not running",
    ));
    let bench = Bench::new(with(Vec::new()));
    bench
        .harness
        .get_by_label(t("Razer cihazı bulunamadı", "No Razer device found"));
}

fn beat(bench: &Bench, label: &str) {
    assert!(bench.harness.query_by_label(label).is_none(), "{label}");
}

#[test]
fn missing_driver_page_opens_instructions_and_can_retry() {
    let mut bench = Bench::with_setup(
        Err(Trouble::NoDaemon),
        setup_state(DriverState::Missing, GroupState::Fine),
    );
    bench.harness.get_by_label(t(
        "Önce Razer sürücüsünü kur",
        "Install the Razer driver first",
    ));
    bench
        .harness
        .get_by_label(t("Kurulum sayfasını aç", "Open install page"));
    bench.click(t("Yeniden dene", "Try again"));
    assert_eq!(bench.sent(), [Command::Refresh]);
}

#[test]
fn not_built_page_runs_repair_and_shows_its_outcome() {
    let mut bench = Bench::with_setup(
        Err(Trouble::NoDaemon),
        setup_state(not_built(), GroupState::Fine),
    );
    bench.harness.get_by_label(t(
        "Sürücü yeni çekirdek için yeniden derlenmeli",
        "The driver must be rebuilt for the new kernel",
    ));
    bench.harness.get_by_label(t("Onar", "Repair"));
    bench.harness.state_mut().run_repair = || {
        std::thread::sleep(SLOW);
        RepairOutcome::NotAuthorised
    };
    bench.click_and_wait(t("Onar", "Repair"), |app| {
        matches!(app.repair, RepairState::Running(_))
    });
    bench.harness.get_by_label(t(
        "Onarılmadı: parola verilmedi.",
        "Not repaired: the password was not given.",
    ));
    assert!(bench.sent().contains(&Command::Refresh));
}

#[test]
fn not_built_without_pkexec_shows_sudo_commands_to_copy() {
    let mut setup = setup_state(not_built(), GroupState::Fine);
    setup.pkexec = false;
    let bench = Bench::with_setup(Err(Trouble::NoDaemon), setup);
    assert!(bench.harness.query_by_label(t("Onar", "Repair")).is_none());
    bench.harness.get_by_label(driver::REPAIR_SUDO);
    bench.harness.get_by_label(driver::RESTART_TEXT);
    bench.harness.get_by_label(t(
        "Bu komutları uçbirimde çalıştır:",
        "Run these commands in a terminal:",
    ));
}

#[test]
fn headers_missing_shows_the_distribution_command() {
    let mut setup = setup_state(not_built(), GroupState::Fine);
    setup.distro = Distro::Fedora;
    let mut bench = Bench::with_setup(Err(Trouble::NoDaemon), setup);
    bench.harness.state_mut().repair = RepairState::Finished(RepairOutcome::HeadersMissing);
    bench.harness.run();
    bench.harness.get_by_label(t(
        "Çekirdek başlıkları eksik olabilir. Önce şunu kur:",
        "The kernel headers are probably missing. Install them first:",
    ));
    bench
        .harness
        .get_by_label("sudo dnf install kernel-devel-$(uname -r)");
    bench.harness.get_by_label(t("Kopyala", "Copy"));

    let mut setup = setup_state(not_built(), GroupState::Fine);
    setup.distro = Distro::Ubuntu;
    let mut bench = Bench::with_setup(Err(Trouble::NoDaemon), setup);
    bench.harness.state_mut().repair = RepairState::Finished(RepairOutcome::HeadersMissing);
    bench.harness.run();
    bench
        .harness
        .get_by_label("sudo apt install linux-headers-$(uname -r)");
}

#[test]
fn secure_boot_outcome_links_to_signing_and_firmware() {
    let mut bench = Bench::with_setup(
        Err(Trouble::NoDaemon),
        setup_state(not_built(), GroupState::Fine),
    );
    bench.harness.state_mut().repair = RepairState::Finished(RepairOutcome::SecureBoot);
    bench.harness.run();
    bench.harness.get_by_label(t(
        "Secure Boot sürücüyü engelliyor",
        "Secure Boot blocks the driver",
    ));
    bench
        .harness
        .get_by_label(t("Sürücüyü imzala", "Sign the driver"));
    bench.harness.get_by_label(t(
        "Secure Boot'u kapatmak için bilgisayarı yeniden başlatıp bellenim ayarlarına gir.",
        "To turn Secure Boot off, restart into the firmware settings.",
    ));
}

#[test]
fn failed_repair_shows_the_last_error_lines() {
    let mut bench = Bench::with_setup(
        Err(Trouble::NoDaemon),
        setup_state(not_built(), GroupState::Fine),
    );
    bench.harness.state_mut().repair =
        RepairState::Finished(RepairOutcome::Failed("dkms: bir hata".into()));
    bench.harness.run();
    bench.harness.get_by_label("dkms: bir hata");
}

#[test]
fn not_in_group_page_adds_the_user_and_asks_for_a_new_login() {
    let mut bench = Bench::with_setup(
        Err(Trouble::NoDaemon),
        setup_state(DriverState::Ready, GroupState::NotInGroup),
    );
    bench.harness.get_by_label(t(
        "Kullanıcın Razer cihazlarını henüz kullanamaz",
        "Your user may not use Razer devices yet",
    ));
    bench.harness.state_mut().run_join = || {
        std::thread::sleep(SLOW);
        Ok(())
    };
    bench.click_and_wait(t("Gruba ekle", "Add to group"), |app| {
        matches!(app.join, JoinState::Running(_))
    });
    bench.harness.get_by_label(t(
        "Bilgisayarı bir kez yeniden başlat (ya da oturumu kapatıp yeniden aç).",
        "Restart the computer (or log out and in) once.",
    ));
    assert!(bench.sent().contains(&Command::Refresh));
}

#[test]
fn not_in_group_without_pkexec_shows_the_sudo_command() {
    let mut setup = setup_state(DriverState::Ready, GroupState::NotInGroup);
    setup.pkexec = false;
    let bench = Bench::with_setup(Err(Trouble::NoDaemon), setup);
    assert!(
        bench
            .harness
            .query_by_label(t("Gruba ekle", "Add to group"))
            .is_none()
    );
    bench.harness.get_by_label(driver::GROUP_SUDO);
}

#[test]
fn needing_login_only_explains_to_restart() {
    let bench = Bench::with_setup(
        Err(Trouble::NoDaemon),
        setup_state(DriverState::Ready, GroupState::NeedsLogin),
    );
    bench.harness.get_by_label(t(
        "Bilgisayarı bir kez yeniden başlat (ya da oturumu kapatıp yeniden aç).",
        "Restart the computer (or log out and in) once.",
    ));
    assert!(bench.harness.query_by_label(t("Onar", "Repair")).is_none());
}

#[test]
fn pairing_error_is_shown_and_can_be_retried() {
    let mut bench = Bench::new(with(vec![cobra()]));
    bench.click_settings();
    bench
        .harness
        .get_by_label(t("Kulaklık eşleştirme", "Headset pairing"));
    bench.harness.state_mut().pairing = Pairing::Finished(Err("alıcı yok".into()));
    bench.harness.run();
    bench.harness.get_by_label("alıcı yok");
    bench.harness.get_by_label(t("Eşleştir", "Pair"));
}

#[test]
fn headset_pairing_lives_in_settings_only_with_a_receiver() {
    let mut bench = Bench::new(with(vec![cobra()]));
    bench.click_headset();
    assert!(
        bench
            .harness
            .query_by_label(t("Kulaklık eşleştirme", "Headset pairing"))
            .is_none()
    );
    bench.click(t("Ayarlar'ı aç", "Open Settings"));
    bench
        .harness
        .get_by_label(t("Kulaklık eşleştirme", "Headset pairing"));
    bench.harness.get_by_label(t("Eşleştir", "Pair"));

    let mut bench = Bench::new(with(vec![cobra()]));
    let mut missing = update(with(vec![cobra()]), 0);
    missing.headset = None;
    bench.updates.send(missing).unwrap();
    bench.harness.run();
    bench.click_settings();
    assert!(
        bench
            .harness
            .query_by_label(t("Kulaklık eşleştirme", "Headset pairing"))
            .is_none()
    );
}

#[test]
fn settings_about_credits_the_author() {
    let mut bench = Bench::new(with(vec![cobra()]));
    bench.click_settings();
    bench.harness.get_by_label(t(
        "HuseyinEmreTech tarafından yapıldı",
        "Made by HuseyinEmreTech",
    ));
}

#[test]
fn headset_switches_send_mute_commands_and_change_at_once() {
    let mut bench = Bench::new(with(vec![cobra()]));
    bench.click_headset();
    bench.click(t("Mikrofon açık", "Microphone on"));
    assert_eq!(
        bench.sent(),
        [Command::AudioMute {
            channel: Channel::Microphone,
            muted: true,
        }]
    );
    assert!(bench.harness.state().audio.unwrap().microphone.muted);

    let mut bench = Bench::new(with(vec![cobra()]));
    bench.click_headset();
    bench.click(t("Ses açık", "Sound on"));
    assert_eq!(
        bench.sent(),
        [Command::AudioMute {
            channel: Channel::Sound,
            muted: true,
        }]
    );
    assert!(bench.harness.state().audio.unwrap().sound.muted);
}

#[test]
fn headset_sliders_send_volume_commands_and_change_at_once() {
    let mut bench = Bench::new(with(vec![cobra()]));
    bench.click_headset();
    bench
        .harness
        .get_by_label(t("Mikrofon düzeyi", "Microphone level"))
        .set_value_accesskit(70.0);
    bench.harness.run();
    assert_eq!(
        bench.sent(),
        [Command::AudioVolume {
            channel: Channel::Microphone,
            percent: 70,
        }]
    );
    assert_eq!(bench.harness.state().audio.unwrap().microphone.volume, 70);

    let mut bench = Bench::new(with(vec![cobra()]));
    bench.click_headset();
    bench
        .harness
        .get_by_label(t("Ses düzeyi", "Volume"))
        .set_value_accesskit(35.0);
    bench.harness.run();
    assert_eq!(
        bench.sent(),
        [Command::AudioVolume {
            channel: Channel::Sound,
            percent: 35,
        }]
    );
    assert_eq!(bench.harness.state().audio.unwrap().sound.volume, 35);
}

#[test]
fn microphone_rail_mutes_and_changes_the_level() {
    let mut bench = Bench::new(with(vec![cobra()]));
    bench.click_microphone();
    bench
        .harness
        .get_by_label(t("USB mikrofon", "USB microphone"));
    bench.click(t("Mikrofon açık", "Microphone on"));
    assert_eq!(
        bench.sent(),
        [Command::AudioMute {
            channel: Channel::Seiren,
            muted: true,
        }]
    );
    assert!(
        bench
            .harness
            .state()
            .microphone
            .as_ref()
            .unwrap()
            .control
            .muted
    );
    bench
        .harness
        .get_by_label(&format!("Seiren V3 Mini, {}", t("Sessizde", "Muted")));
    bench
        .harness
        .get_by_label(t("Mikrofon düzeyi", "Microphone level"))
        .set_value_accesskit(70.0);
    bench.harness.run();
    assert_eq!(
        bench.sent(),
        [Command::AudioVolume {
            channel: Channel::Seiren,
            percent: 70,
        }]
    );
    assert_eq!(
        bench
            .harness
            .state()
            .microphone
            .as_ref()
            .unwrap()
            .control
            .volume,
        70
    );
}

#[test]
fn microphone_page_closes_when_the_microphone_is_gone() {
    let mut bench = Bench::new(with(vec![cobra()]));
    bench.click_microphone();
    assert!(matches!(bench.harness.state().page, Page::Microphone));
    let mut gone = update(with(vec![cobra()]), 0);
    gone.audio.as_mut().unwrap().microphone = None;
    bench.updates.send(gone).unwrap();
    bench.harness.run();
    assert!(matches!(bench.harness.state().page, Page::Device));
    assert!(
        bench
            .harness
            .query_by_label(t("USB mikrofon", "USB microphone"))
            .is_none()
    );
}

#[test]
fn microphone_stays_when_the_sound_cannot_be_read_once() {
    let mut bench = Bench::new(with(vec![cobra()]));
    bench.click_microphone();
    let mut failed = update(with(vec![cobra()]), 0);
    failed.audio = None;
    bench.updates.send(failed).unwrap();
    bench.harness.run();
    assert!(matches!(bench.harness.state().page, Page::Microphone));
    assert_eq!(bench.harness.state().microphone, Some(microphone()));
}

#[test]
fn microphone_shows_before_the_devices_are_read() {
    let mut first = update(with(vec![cobra()]), 0);
    first.state = None;
    first.setup = None;
    let mut bench = Bench::from_update(first, [1180.0, 782.0]);
    assert!(bench.harness.state().state.is_none());
    bench.click_microphone();
    bench
        .harness
        .get_by_label(t("USB mikrofon", "USB microphone"));
}

#[test]
fn microphone_page_works_without_a_daemon() {
    let mut bench = Bench::new(Err(Trouble::NoDaemon));
    bench.click_microphone();
    bench
        .harness
        .get_by_label(t("USB mikrofon", "USB microphone"));
    bench.click(t("Mikrofon açık", "Microphone on"));
    assert_eq!(
        bench.sent(),
        [Command::AudioMute {
            channel: Channel::Seiren,
            muted: true,
        }]
    );
}

#[test]
fn headset_page_explains_when_the_sound_device_is_missing() {
    let mut bench = Bench::new(with(vec![cobra()]));
    let mut missing = update(with(vec![cobra()]), 0);
    missing.audio.as_mut().unwrap().headset = None;
    bench.updates.send(missing).unwrap();
    bench.harness.run();
    bench.click_headset();
    bench.harness.get_by_label(t(
        "Kulaklığın ses aygıtı yok: alıcıyı yeni taktıysan bekle ya da pactl kur.",
        "The headset's sound device is missing: wait if the receiver was just plugged in, or install pactl.",
    ));
    assert!(
        bench
            .harness
            .query_by_label(t("Mikrofon açık", "Microphone on"))
            .is_none()
    );
    assert!(
        bench
            .harness
            .query_by_label(t("Ses açık", "Sound on"))
            .is_none()
    );
}

#[test]
fn headset_page_stays_usable_when_the_headset_is_off() {
    let mut bench = Bench::new(with(vec![cobra()]));
    let mut off = update(with(vec![cobra()]), 0);
    if let Some(headset) = off.headset.as_mut() {
        headset.battery = None;
    }
    bench.updates.send(off).unwrap();
    bench.harness.run();
    bench.click_headset();
    bench.harness.get_by_label(t(
        "Kulaklık kapalı ya da menzil dışında.",
        "The headset is off or out of range.",
    ));
    bench.click(t("Mikrofon açık", "Microphone on"));
    assert_eq!(
        bench.sent(),
        [Command::AudioMute {
            channel: Channel::Microphone,
            muted: true,
        }]
    );
}

#[test]
fn headset_page_refreshes_while_open_and_other_pages_do_not() {
    let mut bench = Bench::new(with(vec![cobra()]));
    bench.harness.state_mut().audio_check =
        Instant::now() - AUDIO_REFRESH - Duration::from_millis(10);
    bench.harness.run();
    assert_eq!(bench.sent(), []);
    bench.click_headset();
    bench.sent();
    bench.harness.state_mut().audio_check =
        Instant::now() - AUDIO_REFRESH - Duration::from_millis(10);
    bench.harness.run();
    assert_eq!(bench.sent(), [Command::RefreshAudio]);
}

#[test]
fn battery_text_reports_unreadable_level() {
    let battery = Battery {
        percent: None,
        charging: false,
    };
    assert_eq!(battery_text(battery), t("okunamadı", "unknown"));
}

#[test]
fn settings_opens_from_the_rail_without_a_daemon() {
    let mut bench = Bench::new(Err(Trouble::NoDaemon));
    bench.click_settings();
    bench.harness.get_by_label(t("Dil", "Language"));
    let version = fill(t("Sürüm {}", "Version {}"), &[env!("CARGO_PKG_VERSION")]);
    bench.harness.get_by_label(&version);
    assert!(
        bench
            .harness
            .query_by_label(t(
                "Işık servisi çalışmıyor",
                "The lighting service is not running"
            ))
            .is_none()
    );
}

#[test]
fn choosing_a_language_saves_it_and_relabels_the_window() {
    let mut bench = Bench::new(with(vec![cobra()]));
    bench.click_settings();
    bench.click("Español");
    match bench.sent().as_slice() {
        [Command::SavePreferences(preferences)] => {
            assert_eq!(preferences.language, Some(Language::Spanish));
            assert!(!preferences.background);
        }
        other => panic!("{other:?}"),
    }
    bench.harness.get_by_label("Idioma");
    set_lang(None);
}

#[test]
fn settings_controls_save_preferences() {
    let mut bench = Bench::new(with(vec![cobra()]));
    bench.click_settings();
    let saved = |bench: &Bench| match bench.sent().as_slice() {
        [Command::SavePreferences(preferences)] => preferences.clone(),
        other => panic!("{other:?}"),
    };
    let background = t("Arka planda açık tut", "Keep running in the background");
    bench.click(background);
    let preferences = saved(&bench);
    assert!(preferences.background && !preferences.tray);
    bench.click(background);
    assert!(!saved(&bench).background);

    let tray = t("Tepside pil", "Battery in the tray");
    bench.click(tray);
    assert!(saved(&bench).tray);
    bench
        .harness
        .get_by_label(t("Gösterilecek cihazlar", "Devices to show"));
    bench
        .harness
        .get_by_label("Cobra Pro (Wireless)")
        .scroll_to_me();
    bench.harness.run();
    bench.click("Cobra Pro (Wireless)");
    assert_eq!(saved(&bench).hidden, ["PM1"]);
    bench.click("Cobra Pro (Wireless)");
    assert!(saved(&bench).hidden.is_empty());
    bench.click("Nari Essential");
    assert_eq!(saved(&bench).hidden, [crate::pairing::HEADSET_ID]);
    bench.click("Nari Essential");
    assert!(saved(&bench).hidden.is_empty());
}

fn host_bench(host: Host) -> Bench {
    let mut bench = Bench::new(with(vec![cobra()]));
    let mut update = update(with(vec![cobra()]), 0);
    update.host = host;
    bench.updates.send(update).unwrap();
    bench.harness.run();
    bench.click_settings();
    bench
}

#[test]
fn tray_host_messages_explain_and_offer_the_right_action() {
    let bench = host_bench(Host::ExtensionMissing);
    bench.harness.get_by_label(t(
        "GNOME tepsi simgelerini kendisi göstermez, bunun için bir eklenti gerekir.",
        "GNOME does not show tray icons by itself, it needs an extension.",
    ));
    bench
        .harness
        .get_by_label(t("Eklentiyi kur", "Install extension"));

    let bench = host_bench(Host::ExtensionOff);
    bench.harness.get_by_label(t(
        "Tepsi eklentisi kurulu ama kapalı.",
        "The tray extension is installed but turned off.",
    ));
    bench
        .harness
        .get_by_label(t("Eklentiyi aç", "Turn on extension"));

    let bench = host_bench(Host::Missing);
    bench.harness.get_by_label(t(
        "Bu masaüstünde tepsi alanı bulunamadı.",
        "No tray area was found on this desktop.",
    ));
    assert!(
        bench
            .harness
            .query_by_label(t("Eklentiyi kur", "Install extension"))
            .is_none()
    );
    assert!(
        bench
            .harness
            .query_by_label(t("Eklentiyi aç", "Turn on extension"))
            .is_none()
    );
}

#[test]
fn headset_hints_report_battery_charging_off_and_unknown() {
    let headset = |battery| Headset {
        name: "Razer Nari Essential".into(),
        battery,
        product: None,
    };
    let half = Battery {
        percent: Some(50.0),
        charging: false,
    };
    let charging = Battery {
        percent: Some(50.0),
        charging: true,
    };
    let unknown = Battery {
        percent: None,
        charging: false,
    };
    let battery = |battery| fill(t("Pil {}", "Battery {}"), &[&battery_text(battery)]);
    assert_eq!(headset_hint(&headset(Some(half))), battery(half));
    assert_eq!(headset_hint(&headset(Some(charging))), battery(charging));
    assert_eq!(headset_hint(&headset(None)), t("Kapalı", "Off"));
    assert_eq!(
        headset_hint(&headset(Some(unknown))),
        t("okunamadı", "unknown")
    );
    assert_eq!(
        headset_status(&headset(Some(half))),
        fill(
            t("Pil yaklaşık {}", "Battery about {}"),
            &[&battery_text(half)]
        )
    );
    assert_eq!(
        headset_status(&headset(None)),
        t(
            "Kulaklık kapalı ya da menzil dışında.",
            "The headset is off or out of range."
        )
    );
    assert_eq!(
        headset_status(&headset(Some(unknown))),
        t(
            "Kulaklığın durumu okunamadı",
            "Could not read the headset status"
        )
    );
}

#[test]
fn background_is_off_by_default() {
    assert!(!Preferences::default().background);
    let bench = Bench::new(with(vec![cobra()]));
    assert!(!bench.harness.state().preferences.background);
    assert!(!bench.harness.state().preferences.tray);
}

#[test]
fn background_plays_only_when_enabled_unattended_and_moving() {
    let mut keyboard = blackwidow();
    keyboard.zones[0].current = Some(Effect::Wave);
    let moving_snapshot = Snapshot {
        devices: vec![keyboard, cobra()],
        sync_effects: true,
    };
    let moving = Scene::new(&moving_snapshot, Desk::default());
    assert!(moving.is_some());
    assert!(tray::should_play(true, false, moving.as_ref()));
    assert!(!tray::should_play(false, false, moving.as_ref()));
    assert!(!tray::should_play(true, true, moving.as_ref()));
    assert!(!tray::should_play(true, false, None));

    let still_snapshot = Snapshot {
        devices: vec![blackwidow(), cobra()],
        sync_effects: true,
    };
    let still = Scene::new(&still_snapshot, Desk::default());
    assert!(!tray::should_play(true, false, still.as_ref()));
}

fn setup_bench(setup: Setup, repair: RepairState, join: JoinState, size: [f32; 2]) -> Bench {
    let mut update = update(Err(Trouble::NoDaemon), 0);
    update.setup = Some(setup);
    let mut bench = Bench::from_update_with(update, size, Preferences::default(), fake_loader());
    bench.harness.state_mut().repair = repair;
    bench.harness.state_mut().join = join;
    if matches!(bench.harness.state().repair, RepairState::Running(_)) {
        bench.harness.run_steps(2);
    } else {
        bench.harness.run();
    }
    bench
}

fn charging_pad() -> Device {
    let effects = [
        Effect::None,
        Effect::Static,
        Effect::Spectrum,
        Effect::Wave,
        Effect::BreathRandom,
        Effect::BreathSingle,
        Effect::BreathDual,
    ];
    let mut device = blackwidow();
    device.serial = "CP1".into();
    device.name = "Razer Charging Pad Chroma".into();
    device.kind = "accessory".into();
    device.firmware = Some("v1.0".into());
    device.dpi = None;
    device.settings = Settings::default();
    device.keys = None;
    device.layout = None;
    device.zones = vec![
        zone(Zone::Main, &effects, Effect::Static),
        zone(Zone::Charging, &effects, Effect::Static),
        zone(Zone::FastCharging, &effects, Effect::Wave),
        zone(Zone::FullyCharged, &effects, Effect::Spectrum),
    ];
    device
}

fn argb() -> Device {
    let effects = [
        Effect::None,
        Effect::Static,
        Effect::Spectrum,
        Effect::Wave,
        Effect::BreathSingle,
        Effect::BreathDual,
        Effect::BreathRandom,
    ];
    let mut device = blackwidow();
    device.serial = "AR1".into();
    device.name = "Razer Chroma Addressable RGB Controller".into();
    device.kind = "accessory".into();
    device.firmware = Some("v1.0".into());
    device.dpi = None;
    device.settings = Settings::default();
    device.keys = None;
    device.layout = None;
    device.zones = vec![zone(Zone::Main, &effects, Effect::Static)];
    device.image_url = Some("https://example.test/device.png".into());
    device.channels = Some(Channels {
        count: 2,
        entries: vec![
            ChannelState {
                number: 1,
                brightness: Some(60.0),
                size: Some(24),
            },
            ChannelState {
                number: 2,
                brightness: Some(30.0),
                size: Some(16),
            },
        ],
    });
    device
}

fn many_features() -> Device {
    let mut device = blackwidow();
    device.serial = "ALL1".into();
    device.name = "Razer Huntsman V2".into();
    device.firmware = Some("v1.2".into());
    device.dpi = None;
    device.settings = Settings::default();
    device.zones = vec![
        zone(Zone::Main, &Effect::ALL, Effect::Static),
        zone(
            Zone::Logo,
            &[Effect::None, Effect::Static, Effect::Blinking, Effect::On],
            Effect::Static,
        ),
        zone(
            Zone::Scroll,
            &[Effect::None, Effect::Static, Effect::Blinking, Effect::On],
            Effect::Static,
        ),
    ];
    device.macro_mode = Some(false);
    device.macro_effect = Some(0);
    device.keyswitch_optimization = Some(false);
    device.scroll_mode = Some(false);
    device.scroll_acceleration = Some(false);
    device.scroll_smart_reel = Some(false);
    device.profile_leds = Some(ProfileLeds {
        red: Some(true),
        green: Some(false),
        blue: Some(false),
    });
    device.channels = Some(Channels {
        count: 2,
        entries: vec![
            ChannelState {
                number: 1,
                brightness: Some(60.0),
                size: Some(24),
            },
            ChannelState {
                number: 2,
                brightness: Some(30.0),
                size: Some(16),
            },
        ],
    });
    device.hyper_polling = Some(HyperPolling {
        led: Some(1),
        multi: Some([1, 2, 3]),
        pair: true,
        unpair: true,
    });
    device.mug = Some(false);
    device.charge_effect = true;
    device.charge_colour = true;
    device.logo_active = Some(true);
    device.vid_pid = Some((0x1532, 0x026c));
    device.driver_version = Some("1.0.7".into());
    device.image_url = Some("https://example.test/device.png".into());
    device
}

#[test]
fn light_page_sends_the_new_effects_and_keeps_three_colors() {
    let mut device = blackwidow();
    device.keys = None;
    device.zones = vec![zone(
        Zone::Main,
        &[
            Effect::None,
            Effect::Static,
            Effect::BreathTriple,
            Effect::Blinking,
            Effect::On,
            Effect::Pulsate,
        ],
        Effect::Static,
    )];
    let mut bench = Bench::new(with(vec![device]));
    let args = || EffectArgs {
        color: BLUE,
        ..EffectArgs::default()
    };
    bench.click(t("Nefes", "Breathing"));
    assert_eq!(bench.sent(), [effect("KB1", Effect::BreathTriple, args())]);
    bench.harness.get_by_label(t("3. renk", "Color 3"));
    bench.click(t("Yanıp sönen", "Blinking"));
    assert_eq!(bench.sent(), [effect("KB1", Effect::Blinking, args())]);
    bench.click(t("Sürekli açık", "Always on"));
    assert_eq!(bench.sent(), [effect("KB1", Effect::On, args())]);
    bench.click(t("Nabız", "Pulsate"));
    assert_eq!(bench.sent(), [effect("KB1", Effect::Pulsate, args())]);
    bench.click(t("Kapalı", "Off"));
    assert_eq!(bench.sent(), [effect("KB1", Effect::None, args())]);
}

#[test]
fn charging_zone_gets_its_own_effect() {
    let mut bench = Bench::new(with(vec![charging_pad()]));
    bench.click(t("Şarj oluyor", "Charging"));
    bench.click(t("Spektrum", "Spectrum"));
    assert_eq!(
        bench.sent(),
        [Command::Effect {
            serial: "CP1".into(),
            zone: Zone::Charging,
            effect: Effect::Spectrum,
            args: blue(),
        }]
    );
}

#[test]
fn logo_light_and_charge_controls_send_commands() {
    let mut device = many_features();
    device.zones[0].current = Some(Effect::None);
    let mut bench = Bench::new(with(vec![device]));
    bench.click(t("Şarj rengi", "Charge color"));
    assert_eq!(
        bench.sent(),
        [Command::ChargeEffect {
            serial: "ALL1".into(),
            colour: true,
        }]
    );
    bench.click("#FF0000");
    assert_eq!(
        bench.sent(),
        [Command::ChargeColour {
            serial: "ALL1".into(),
            colour: Rgb([255, 0, 0]),
        }]
    );
    bench.click(t("Logo", "Logo"));
    bench.click(t("Logo ışığı", "Logo light"));
    assert_eq!(
        bench.sent(),
        [Command::LogoActive {
            serial: "ALL1".into(),
            active: false,
        }]
    );
}

#[test]
fn performance_page_sends_all_new_device_settings() {
    let mut bench = Bench::new(with(vec![many_features()]));
    bench.click(t("Performans", "Performance"));
    assert!(bench.sent().is_empty(), "opening the page sent commands");

    bench.click(t("Makro ışığı", "Macro light"));
    assert_eq!(
        bench.sent(),
        [Command::Setting {
            serial: "ALL1".into(),
            setting: Setting::MacroMode(true),
        }]
    );
    bench.click(t("Yanıp sönen", "Blinking"));
    assert_eq!(
        bench.sent(),
        [Command::Setting {
            serial: "ALL1".into(),
            setting: Setting::MacroEffect(1),
        }]
    );
    bench.click(t("Oyun", "Gaming"));
    assert_eq!(
        bench.sent(),
        [Command::Setting {
            serial: "ALL1".into(),
            setting: Setting::KeyswitchOptimization(true),
        }]
    );
    bench.click(t("Serbest dönüş", "Free spin"));
    assert_eq!(
        bench.sent(),
        [Command::Setting {
            serial: "ALL1".into(),
            setting: Setting::ScrollMode(true),
        }]
    );
    bench.click(t("Hızlanma", "Acceleration"));
    assert_eq!(
        bench.sent(),
        [Command::Setting {
            serial: "ALL1".into(),
            setting: Setting::ScrollAcceleration(true),
        }]
    );
    bench.click(t("Akıllı kaydırma", "Smart reel"));
    assert_eq!(
        bench.sent(),
        [Command::Setting {
            serial: "ALL1".into(),
            setting: Setting::ScrollSmartReel(true),
        }]
    );
    bench
        .harness
        .get_by_label(t("Yeşil", "Green"))
        .click_accesskit();
    bench.harness.run_steps(1);
    assert_eq!(
        bench.sent(),
        [Command::ProfileLed {
            serial: "ALL1".into(),
            led: ProfileLed::Green,
            on: true,
        }]
    );

    bench
        .harness
        .get_by_label(t("Pil", "Battery"))
        .click_accesskit();
    bench.harness.run_steps(1);
    assert_eq!(
        bench.sent(),
        [Command::HyperPollingLed {
            serial: "ALL1".into(),
            mode: 2,
        }]
    );
    let light1 = t("Işık 1", "Light 1");
    bench
        .harness
        .get_by_label(&format!("{light1}: {}", t("Hız", "Rate")))
        .click_accesskit();
    bench.harness.run_steps(1);
    assert_eq!(
        bench.sent(),
        [Command::HyperPollingMultiLed {
            serial: "ALL1".into(),
            modes: [3, 2, 3],
        }]
    );

    assert!(bench.sent().is_empty());
    bench
        .harness
        .get_by_label(t("Eşleştir", "Pair"))
        .click_accesskit();
    bench.harness.run_steps(1);
    assert_eq!(
        bench.sent(),
        [Command::HyperPollingPair {
            serial: "ALL1".into(),
            pid: 0x00A6,
        }]
    );
    bench
        .harness
        .get_by_label("DeathAdder V3 Pro")
        .click_accesskit();
    bench.harness.run_steps(1);
    assert!(bench.sent().is_empty(), "choosing a mouse sent a command");
    bench
        .harness
        .get_by_label(t("Eşleştir", "Pair"))
        .click_accesskit();
    bench.harness.run_steps(1);
    assert_eq!(
        bench.sent(),
        [Command::HyperPollingPair {
            serial: "ALL1".into(),
            pid: 0x00B7,
        }]
    );
    bench
        .harness
        .get_by_label(t("Eşleşmeyi kaldır", "Unpair"))
        .click_accesskit();
    bench.harness.run_steps(1);
    assert_eq!(
        bench.sent(),
        [Command::HyperPollingUnpair {
            serial: "ALL1".into(),
            pid: 0x00B7,
        }]
    );

    let brightness = fill(t("Kanal {} parlaklığı", "Channel {} brightness"), &["1"]);
    bench
        .harness
        .get_by_label(&brightness)
        .set_value_accesskit(70.0);
    bench.harness.run();
    match bench.sent().as_slice() {
        [
            Command::ChannelBrightness {
                serial,
                channel,
                percent,
            },
        ] => {
            assert_eq!(serial, "ALL1");
            assert_eq!(*channel, 1);
            assert!((*percent - 70.0).abs() < 0.01, "{percent}");
        }
        other => panic!("{other:?}"),
    }
    let size = fill(t("Kanal {} LED sayısı", "Channel {} LED count"), &["2"]);
    bench.harness.get_by_label(&size).set_value_accesskit(42.0);
    bench.harness.run();
    assert_eq!(
        bench.sent(),
        [Command::ChannelSize {
            serial: "ALL1".into(),
            channel: 2,
            size: 42,
        }]
    );
}

#[test]
fn logo_light_is_available_without_a_logo_zone() {
    let mut device = cobra();
    device.zones.truncate(1);
    device.logo_active = Some(true);
    let mut bench = Bench::new(with(vec![device]));
    bench.click(t("Logo ışığı", "Logo light"));
    assert_eq!(
        bench.sent(),
        [Command::LogoActive {
            serial: "PM1".into(),
            active: false,
        }]
    );
}

#[test]
fn controls_are_absent_when_the_device_lacks_them() {
    let mut bench = Bench::new(with(vec![cobra()]));
    bench.click(t("Performans", "Performance"));
    for label in [
        t("Makro ışığı", "Macro light"),
        t("Tekerlek", "Scroll wheel"),
        t("Alıcı ışığı", "Receiver light"),
        t("Işık kanalları", "Light channels"),
        t("Profil ışıkları", "Profile lights"),
        t("Kupa", "Mug"),
    ] {
        assert!(bench.harness.query_by_label(label).is_none(), "{label}");
    }
    bench
        .harness
        .get_by_label(t("Bu cihaz", "About this device"));
}

fn service_bench() -> Bench {
    let mut update = update(with(vec![cobra()]), 0);
    update.service = Some(service::Status {
        screensaver: Some(true),
        version: Some("3.12.0".into()),
        startup: service::Startup {
            restore_persistence: true,
            devices_off_on_shutdown: false,
        },
    });
    Bench::from_update(update, [1180.0, 782.0])
}

#[test]
fn service_settings_send_commands_and_show_the_daemon_version() {
    let mut bench = service_bench();
    bench.click_settings();
    bench.harness.get_by_label(t("Servis", "Service"));
    bench.harness.get_by_label(&fill(
        t("Servis sürümü {}", "Service version {}"),
        &["3.12.0"],
    ));

    bench.click(t(
        "Ekran koruyucu açılınca ışıkları kapat",
        "Turn lights off with the screensaver",
    ));
    assert_eq!(bench.sent(), [Command::Screensaver(false)]);
    bench.click(t(
        "Açılışta ışıkları geri getir",
        "Restore lights at startup",
    ));
    assert_eq!(
        bench.sent(),
        [Command::SaveService {
            key: service::StartupKey::RestorePersistence,
            value: false,
        }]
    );
    bench.click(t("Kapanışta ışıkları kapat", "Turn lights off on shutdown"));
    assert_eq!(
        bench.sent(),
        [Command::SaveService {
            key: service::StartupKey::DevicesOffOnShutdown,
            value: true,
        }]
    );
}

#[test]
fn restarting_the_service_is_explicit_and_shows_a_spinner() {
    let mut bench = service_bench();
    bench.click_settings();
    bench.harness.state_mut().service.run_restart = || {
        std::thread::sleep(SLOW);
        Ok(())
    };
    let button = t("Servisi yeniden başlat", "Restart service");
    bench.harness.get_by_label(button).click();
    bench.harness.run_steps(2);
    assert!(matches!(
        bench.harness.state().service.action,
        service::Action::Running(_)
    ));
    bench
        .harness
        .get_by_label(t("Servis yeniden başlatılıyor", "Restarting the service"));
    for _ in 0..1000 {
        if !matches!(
            bench.harness.state().service.action,
            service::Action::Running(_)
        ) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        bench.harness.step();
    }
    bench.harness.run_steps(2);
    assert!(!matches!(
        bench.harness.state().service.action,
        service::Action::Running(_)
    ));
    bench
        .harness
        .get_by_label(t("Servis yeniden başlatıldı.", "The service restarted."));
    assert!(bench.sent().contains(&Command::Refresh));
}

fn fake_picture(width: usize, height: usize, tint: [u8; 3]) -> Picture {
    let mut rgba = vec![0; width * height * 4];
    let radius = (width.min(height) as f32 * 0.18).max(4.0);
    let margin = (width.min(height) as f32 * 0.06).max(2.0);
    let (w, h) = (width as f32, height as f32);
    for y in 0..height {
        for x in 0..width {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let qx = (px - w / 2.0).abs() - (w / 2.0 - margin - radius);
            let qy = (py - h / 2.0).abs() - (h / 2.0 - margin - radius);
            let distance = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            if distance > 0.0 {
                continue;
            }
            let shade = 0.7 + 0.3 * (px / w);
            let index = (y * width + x) * 4;
            rgba[index] = (f32::from(tint[0]) * shade) as u8;
            rgba[index + 1] = (f32::from(tint[1]) * shade) as u8;
            rgba[index + 2] = (f32::from(tint[2]) * shade) as u8;
            rgba[index + 3] = 255;
        }
    }
    Picture {
        width,
        height,
        rgba,
    }
}

fn fake_loader() -> pictures::Loader {
    Arc::new(|source| match source {
        Source::Url(url) if url.contains("keyboard") => Some(fake_picture(300, 100, [220, 60, 90])),
        Source::Url(url) if url.contains("mouse") => Some(fake_picture(90, 210, [60, 130, 220])),
        Source::Url(_) => Some(fake_picture(210, 140, [70, 180, 110])),
        Source::Nari(_) => Some(fake_picture(190, 190, [240, 150, 50])),
        Source::Seiren(_) => Some(fake_picture(190, 190, [50, 180, 190])),
    })
}

fn wait_for_pictures(bench: &mut Bench) {
    for _ in 0..2000 {
        bench.harness.step();
        if !bench.harness.state().pictures.loading() {
            bench.harness.run_steps(2);
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("pictures did not finish loading");
}

fn picture_bench(state: Result<Snapshot, Trouble>) -> Bench {
    picture_bench_sized(state, [1180.0, 782.0])
}

fn picture_bench_sized(state: Result<Snapshot, Trouble>, size: [f32; 2]) -> Bench {
    Bench::from_update_with(
        update(state, 0),
        size,
        Preferences::default(),
        fake_loader(),
    )
}

#[test]
fn each_picture_is_requested_once_and_shown_after_loading() {
    let requested = Arc::new(std::sync::Mutex::new(Vec::<Source>::new()));
    let seen = Arc::clone(&requested);
    let loader: pictures::Loader = Arc::new(move |source| {
        seen.lock().unwrap().push(source.clone());
        Some(fake_picture(40, 30, [200, 80, 60]))
    });
    let mut bench = Bench::from_update_with(
        update(with(vec![blackwidow(), cobra()]), 0),
        [1180.0, 782.0],
        Preferences::default(),
        loader,
    );
    wait_for_pictures(&mut bench);
    bench.harness.run_steps(3);
    let sources = [
        Source::Url("https://example.test/keyboard.png".into()),
        Source::Url("https://example.test/mouse.png".into()),
        Source::Nari(0x051E),
        Source::Seiren(0x056A),
    ];
    let calls = requested.lock().unwrap();
    for source in &sources {
        assert_eq!(
            calls.iter().filter(|call| *call == source).count(),
            1,
            "{source:?}"
        );
        assert!(bench.harness.state().pictures.texture(source).is_some());
    }
    assert_eq!(calls.len(), sources.len());
}

#[test]
fn a_picture_texture_appears_only_after_the_loader_answers() {
    let (release_tx, release_rx) = channel();
    let release_rx = std::sync::Mutex::new(release_rx);
    let loader: pictures::Loader = Arc::new(move |_| {
        let _ = release_rx.lock().unwrap().recv();
        Some(fake_picture(40, 30, [80, 160, 200]))
    });
    let mut state = update(with(vec![blackwidow()]), 0);
    state.headset = None;
    state.audio = Some(Audio::default());
    let mut bench = Bench::from_update_with(state, [1180.0, 782.0], Preferences::default(), loader);
    bench.harness.step();
    let source = Source::Url("https://example.test/keyboard.png".into());
    assert!(bench.harness.state().pictures.texture(&source).is_none());
    assert!(bench.harness.state().pictures.loading());
    release_tx.send(()).unwrap();
    for _ in 0..2000 {
        bench.harness.step();
        if bench.harness.state().pictures.texture(&source).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(bench.harness.state().pictures.texture(&source).is_some());
}

#[test]
fn pictures_are_neither_requested_nor_shown_when_turned_off() {
    let requested = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = Arc::clone(&requested);
    let loader: pictures::Loader = Arc::new(move |_| {
        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some(fake_picture(40, 30, [120, 120, 200]))
    });
    let preferences = Preferences {
        pictures: false,
        ..Preferences::default()
    };
    let mut bench = Bench::from_update_with(
        update(with(vec![blackwidow(), cobra()]), 0),
        [1180.0, 782.0],
        preferences,
        loader,
    );
    bench.harness.run_steps(3);
    std::thread::sleep(Duration::from_millis(20));
    bench.harness.run_steps(3);
    assert_eq!(requested.load(std::sync::atomic::Ordering::Relaxed), 0);
    let source = Source::Url("https://example.test/keyboard.png".into());
    assert!(bench.harness.state().pictures.texture(&source).is_none());
    assert!(!bench.harness.state().pictures.loading());
    assert!(bench.harness.state().picture(Some(source)).is_none());
}

#[test]
fn rail_labels_do_not_change_when_pictures_are_shown() {
    let mut bench = Bench::from_update_with(
        update(with(vec![blackwidow(), cobra()]), 0),
        [1180.0, 782.0],
        Preferences::default(),
        fake_loader(),
    );
    wait_for_pictures(&mut bench);
    bench
        .harness
        .get_by_label(&format!("BlackWidow V4, {}", t("Sabit", "Static")));
    let mouse = format!(
        "Cobra Pro (Wireless), {}",
        fill(t("Pil {}", "Battery {}"), &[&percent_text(48.0)])
    );
    bench.harness.get_by_label(&mouse);
    let headset = format!(
        "Nari Essential, {}",
        fill(t("Pil {}", "Battery {}"), &[&percent_text(50.0)])
    );
    bench.harness.get_by_label(&headset);
    bench
        .harness
        .get_by_label(&format!("Seiren V3 Mini, {}", t("Açık", "On")));
    bench.harness.get_by_label(t("Ayarlar", "Settings"));
}

/// Görünümü elle kontrol etmek için: `cargo test screenshots -- --ignored`
/// Başka dil için başına `SNEK_TEST_LANG=ar` (ya da `hi`, `bn`, `zh`, `ru` …) eklenir.
#[test]
#[ignore = "GPU gerektirir, .impeccable/review altına yazar"]
fn screenshots() {
    let code = std::env::var("SNEK_TEST_LANG").unwrap_or_else(|_| {
        if std::env::var_os("SNEK_TEST_ENGLISH").is_some() {
            "en".into()
        } else {
            "tr".into()
        }
    });
    let dir = std::path::Path::new(".impeccable/review").join(code);
    std::fs::create_dir_all(&dir).unwrap();
    let shot = |bench: &mut Bench, name: &str| {
        wait_for_pictures(bench);
        let image = bench.harness.render().unwrap();
        image.save(dir.join(name).with_extension("png")).unwrap();
    };
    let shot_running = |bench: &mut Bench, name: &str| {
        bench.harness.run_steps(2);
        let image = bench.harness.render().unwrap();
        image.save(dir.join(name).with_extension("png")).unwrap();
    };
    let wave = || {
        let mut device = blackwidow();
        device.zones[0].current = Some(Effect::Wave);
        device
    };
    let mut bench = picture_bench(with(vec![wave(), cobra()]));
    shot(&mut bench, "desk-wave");
    bench.click(t("Sekme", "Bounce"));
    shot(&mut bench, "desk-bounce");
    bench.click(t("Uzaklaştır", "Zoom out"));
    bench.click(t("Uzaklaştır", "Zoom out"));
    shot(&mut bench, "desk-far");
    let mut bench = picture_bench(with(vec![wave()]));
    shot(&mut bench, "keyboard-alone");
    bench.click(t("Yıldız", "Starlight"));
    bench.click(t("İki renk", "Two colors"));
    shot(&mut bench, "keyboard-starlight-two-colors");
    bench.click(t("Tuş tuş", "Per key"));
    bench.click("Q");
    shot(&mut bench, "keyboard-per-key");
    bench.click(t("Performans", "Performance"));
    shot(&mut bench, "keyboard-performance");

    let mut bench = picture_bench(with(vec![cobra()]));
    shot(&mut bench, "mouse-light");
    bench.click(t("Performans", "Performance"));
    shot(&mut bench, "mouse-performance");
    bench.click_headset();
    shot(&mut bench, "headset");
    bench.click(t("Mikrofon açık", "Microphone on"));
    shot(&mut bench, "headset-muted-microphone");
    let mut no_audio = update(with(vec![cobra()]), 0);
    no_audio.audio.as_mut().unwrap().headset = None;
    bench.updates.send(no_audio).unwrap();
    bench.harness.run();
    shot(&mut bench, "headset-no-sound-device");
    let mut bench = picture_bench(with(vec![cobra()]));
    bench.click_microphone();
    shot(&mut bench, "microphone");
    bench.click_settings();
    shot(&mut bench, "settings");

    let mut dark = cobra();
    dark.zones[0].brightness = Some(0.0);
    let mut bench = picture_bench(with(vec![dark]));
    shot(&mut bench, "mouse-brightness-zero");

    for (suffix, size) in [("", [1180.0, 782.0]), ("-small-window", [900.0, 642.0])] {
        let mut bench = picture_bench_sized(with(vec![many_features()]), size);
        shot(&mut bench, &format!("many-controls-light{suffix}"));
        bench.click(t("Performans", "Performance"));
        shot(&mut bench, &format!("many-controls{suffix}"));
        bench
            .harness
            .get_by_label(t("Bu cihaz", "About this device"))
            .scroll_to_me();
        bench.harness.run();
        shot(&mut bench, &format!("many-controls-bottom{suffix}"));

        let mut bench = picture_bench_sized(with(vec![charging_pad()]), size);
        bench.click(t("Şarj oluyor", "Charging"));
        shot(&mut bench, &format!("charging-dock{suffix}"));

        let mut bench = picture_bench_sized(with(vec![argb()]), size);
        bench.click(t("Performans", "Performance"));
        shot(&mut bench, &format!("argb-controller{suffix}"));

        // Boyutu değiştirmek için aynı içerikle yeniden kur.
        let mut update = update(with(vec![cobra()]), 0);
        update.service = Some(service::Status {
            screensaver: Some(true),
            version: Some("3.12.0".into()),
            startup: service::Startup {
                restore_persistence: true,
                devices_off_on_shutdown: false,
            },
        });
        let mut bench =
            Bench::from_update_with(update, size, Preferences::default(), fake_loader());
        bench.click_settings();
        shot(&mut bench, &format!("settings-service{suffix}"));
    }

    let mut bench = picture_bench_sized(with(vec![wave(), cobra()]), [900.0, 642.0]);
    shot(&mut bench, "desk-small-window");
    bench.click_headset();
    shot(&mut bench, "headset-small-window");
    bench.click_microphone();
    shot(&mut bench, "microphone-small-window");
    bench.click_settings();
    shot(&mut bench, "settings-small-window");
    let mut bench = picture_bench_sized(with(vec![wave(), cobra()]), [1720.0, 1000.0]);
    shot(&mut bench, "desk-large-window");
    let mut bench = picture_bench(Err(Trouble::NoDaemon));
    shot(&mut bench, "no-daemon");
    let mut bench = picture_bench(with(Vec::new()));
    shot(&mut bench, "no-device");

    for (suffix, size) in [("", [1180.0, 760.0]), ("-small-window", [900.0, 620.0])] {
        let mut bench = setup_bench(
            setup_state(DriverState::Missing, GroupState::Fine),
            RepairState::Idle,
            JoinState::Idle,
            size,
        );
        shot(&mut bench, &format!("setup-missing{suffix}"));

        let built = || setup_state(not_built(), GroupState::Fine);
        let mut bench = setup_bench(built(), RepairState::Idle, JoinState::Idle, size);
        shot(&mut bench, &format!("setup-not-built{suffix}"));

        let (tx, rx) = channel();
        let mut bench = setup_bench(built(), RepairState::Running(rx), JoinState::Idle, size);
        std::mem::forget(tx);
        shot_running(&mut bench, &format!("setup-repairing{suffix}"));

        let mut headers = built();
        headers.distro = Distro::Fedora;
        let mut bench = setup_bench(
            headers,
            RepairState::Finished(RepairOutcome::HeadersMissing),
            JoinState::Idle,
            size,
        );
        shot(&mut bench, &format!("setup-headers{suffix}"));

        let mut bench = setup_bench(
            built(),
            RepairState::Finished(RepairOutcome::SecureBoot),
            JoinState::Idle,
            size,
        );
        shot(&mut bench, &format!("setup-secure-boot{suffix}"));

        let mut bench = setup_bench(
            setup_state(DriverState::Ready, GroupState::NotInGroup),
            RepairState::Idle,
            JoinState::Idle,
            size,
        );
        shot(&mut bench, &format!("setup-not-in-group{suffix}"));

        let mut bench = setup_bench(
            setup_state(DriverState::Ready, GroupState::NeedsLogin),
            RepairState::Idle,
            JoinState::Idle,
            size,
        );
        shot(&mut bench, &format!("setup-needs-login{suffix}"));
    }
}
