<p align="center"><img src="app/assets/solid-snek.svg" width="128" alt=""></p>

<h1 align="center">Solid Snek</h1>

<p align="center">One Linux app for Razer lights, battery, DPI and keys.<br>No account, no cloud.</p>

<p align="center"><b>English</b> · <a href="README.tr.md">Türkçe</a></p>

![The keyboard and mouse side by side, with one rainbow wave running across both](app/assets/screenshots/desk-wave.png)

> **Early version.** It is tested on a BlackWidow V4, a Cobra Pro, a Nari Essential and a Seiren V3 Mini, on Fedora with GNOME. There are no packages yet, so you build it from source.

## What it does

- **Light across devices.** Drag the keyboard and mouse to where they sit on your desk. The light then flows from one to the other.
- **Effect speed.** Five steps, from very slow to very fast.
- **See it first.** The screen shows your own keyboard in the colors it is about to get.
- **Device pictures.** The side bar and each device page show the device's picture. Pictures are downloaded from Razer's site once and kept; turn them off in Settings.
- **Per-key colors.** Paint keys with a brush.
- **Mouse and keyboard settings.** DPI stages, polling rate, sleep time, low battery warning and game mode.
- **More lights.** Charging states, ARGB controllers with per-channel brightness and LED counts, three-color breathing, blinking, plain on and pulsate effects, charging color and the logo switch.
- **More device controls.** Macro light, scroll wheel mode, acceleration and smart reel, typing/gaming key response, profile LEDs, HyperPolling receiver lights and mouse pairing, and mug holder status.
- **Service settings.** Turn lights off with the screensaver, restore them at startup, turn them off on shutdown, and restart the service from Settings. Device details show serial, firmware, USB id and driver version.
- **Battery in the tray.** Each device has its own icon and percentage. You choose which ones it shows.
- **Nari headsets.** Battery level, microphone and volume, and pairing with the USB receiver.
- **Seiren microphones.** Mute and level for the USB microphone.
- **Key remapping and macros.** From the command line for now: `solid-snek remap --help`.
- **Eleven languages.** English, Chinese, Hindi, Spanish, Arabic, French, Bengali, Portuguese, Russian, Indonesian and Turkish. Native speakers have not reviewed all of them yet, so corrections are welcome.

| Per-key colors | Mouse settings |
|---|---|
| ![Painting single keys](app/assets/screenshots/keyboard-per-key.png) | ![DPI stages, polling rate and sleep time](app/assets/screenshots/mouse-performance.png) |
| **Headset** | **Settings** |
| ![Headset page with microphone and sound controls](app/assets/screenshots/headset.png) | ![Language, background, device picture and service settings](app/assets/screenshots/settings.png) |

## Install

### Easy way: OpenRazer from your distribution

Install OpenRazer from your distribution's packages by following the steps on [openrazer.github.io](https://openrazer.github.io). Add your user to the `plugdev` group (`sudo gpasswd -a "$USER" plugdev`), then build the app. You need a current stable [Rust](https://rustup.rs).

```sh
git clone https://github.com/HuseyinEmreTech/solid-snek
cd solid-snek
./app/install.sh
```

Restart the computer, then open **Solid Snek** from the app menu.

On GNOME, the tray icon needs the AppIndicator extension. The Settings page offers to install it.

### This repository's driver and service

This second way installs the driver and service of this fork. It adds the fixes of this fork, for example a mouse charging on its cable while the wireless receiver is plugged in, brightness synced as a percentage, and per-key frames for the Cobra Pro.

You need DKMS, the headers of your kernel, a current stable [Rust](https://rustup.rs), and Python 3 with setuptools, dbus, gobject, pyudev, daemonize, setproctitle and numpy. On Fedora:

```sh
sudo dnf install dkms kernel-devel python3-setuptools python3-dbus python3-gobject python3-pyudev python3-daemonize python3-setproctitle python3-numpy
```

Then:

```sh
git clone https://github.com/HuseyinEmreTech/solid-snek
cd solid-snek

# Driver, rebuilt by DKMS after every kernel update
sudo make setup_dkms udev_install
sudo dkms install openrazer-driver/3.12.1

# Service that talks to the devices
sudo make daemon_install python_library_install
sudo groupadd -f plugdev
sudo gpasswd -a "$USER" plugdev

# The app, for your user only
./app/install.sh
```

Restart the computer, then open **Solid Snek** from the app menu.

On GNOME, the tray icon needs the AppIndicator extension. The Settings page offers to install it.

## Devices

Lights, DPI and battery work through the OpenRazer driver, which knows [a long list of Razer devices](OPENRAZER.md#device-support). Only the four devices named above have been tried with this app. Light that flows between devices needs a keyboard and a mouse with individually addressable lights.

## How much it uses

| | CPU | RAM | Graphics memory |
|---|---|---|---|
| Window open, light moving | about 14% of one core | 139 MB | 68 MB |
| Window closed, light moving in the background | about 1% of one core | 11 MB | none |
| OpenRazer service, light moving | about 2.5% of one core | 41 MB | none |

Measured in December 2026 on a Ryzen 7 250 with its built-in Radeon 780M, Fedora 45 and GNOME, with a BlackWidow V4 and a Cobra Pro. The built-in graphics take that memory from normal RAM. The numbers will differ on other computers.

## Built on OpenRazer

The driver, the service and the device list come from [OpenRazer](https://github.com/openrazer/openrazer), and this repository is a fork of it. If Solid Snek is useful to you, please support them too. Their original README is kept in [OPENRAZER.md](OPENRAZER.md).

## Who made it

Solid Snek is made by [HuseyinEmreTech](https://github.com/HuseyinEmreTech).

## License

GPL-2.0-or-later. The fonts in `app/assets/fonts` are under the SIL Open Font License.

Solid Snek is independent software. It is not affiliated with or endorsed by Razer Inc.
