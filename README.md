<p align="center"><img src="app/assets/solid-snek.svg" width="128" alt=""></p>

<h1 align="center">Solid Snek</h1>

<p align="center">One Linux app for Razer lights, battery, DPI and keys.<br>No account, no cloud.</p>

<p align="center"><b>English</b> · <a href="README.tr.md">Türkçe</a></p>

![The keyboard and mouse side by side, with one rainbow wave running across both](app/assets/screenshots/desk-wave.png)

> **Early version.** It is tested on a BlackWidow V4, a Cobra Pro and a Nari Essential, on Fedora with GNOME. There are no packages yet, so you build it from source.

## What it does

- **Light across devices.** Drag the keyboard and mouse to where they sit on your desk. The light then flows from one to the other.
- **See it first.** The screen shows your own keyboard in the colors it is about to get.
- **Per-key colors.** Paint keys with a brush.
- **Mouse and keyboard settings.** DPI stages, polling rate, sleep time, low battery warning and game mode.
- **Battery in the tray.** You choose which devices it shows.
- **Nari headsets.** Battery level, and pairing with the USB receiver.
- **Key remapping and macros.** From the command line for now: `solid-snek remap --help`.
- **Eleven languages.** English, Chinese, Hindi, Spanish, Arabic, French, Bengali, Portuguese, Russian, Indonesian and Turkish. Native speakers have not reviewed all of them yet, so corrections are welcome.

| Per-key colors | Mouse settings |
|---|---|
| ![Painting single keys](app/assets/screenshots/keyboard-per-key.png) | ![DPI stages, polling rate and sleep time](app/assets/screenshots/mouse-performance.png) |

## Install

Solid Snek needs the driver and the service from **this** repository. The OpenRazer packages of your distribution use another service name and will not work with it, so remove them first.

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

Lights, DPI and battery work through the OpenRazer driver, which knows [a long list of Razer devices](OPENRAZER.md#device-support). Only the three devices named above have been tried with this app. Light that flows between devices needs a keyboard and a mouse with individually addressable lights.

## Built on OpenRazer

The driver, the service and the device list come from [OpenRazer](https://github.com/openrazer/openrazer), and this repository is a fork of it. If Solid Snek is useful to you, please support them too. Their original README is kept in [OPENRAZER.md](OPENRAZER.md).

## License

GPL-2.0-or-later. The fonts in `app/assets/fonts` are under the SIL Open Font License.

Solid Snek is independent software. It is not affiliated with or endorsed by Razer Inc.
