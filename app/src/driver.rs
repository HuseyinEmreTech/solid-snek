//! Sürücü durumu, kullanıcı grubu ve onarım komutları.

use std::ffi::{CStr, OsStr};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// OpenRazer D-Bus servisinin istediği kullanıcı grubu.
pub const GROUP: &str = "plugdev";
pub const DOWNLOAD_PAGE: &str = "https://openrazer.github.io/#download";
pub const SIGNING_PAGE: &str = "https://github.com/dkms-project/dkms#module-signing";

/// Kullanıcının sürücüyü kullanmaya izinli olup olmadığı.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupState {
    Fine,
    /// /etc/group kullanıcıyı içeriyor ama bu oturumda henüz etkin değil.
    NeedsLogin,
    NotInGroup,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriverState {
    Ready,
    NotBuilt { kernel: String },
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Distro {
    Fedora,
    Debian,
    Ubuntu,
    Arch,
    OpenSuse,
    Alpine,
    Gentoo,
    Mageia,
    NixOs,
    Solus,
    Slackware,
    SteamOs,
    Void,
    Other,
}

impl Distro {
    pub fn download_link(self) -> &'static str {
        match self {
            Self::Fedora => "https://openrazer.github.io/#fedora",
            Self::Debian => "https://openrazer.github.io/#debian",
            Self::Ubuntu => "https://openrazer.github.io/#ubuntu",
            Self::Arch => "https://openrazer.github.io/#arch",
            Self::OpenSuse => "https://openrazer.github.io/#opensuse",
            Self::Alpine => "https://openrazer.github.io/#alpine",
            Self::Gentoo => "https://openrazer.github.io/#gentoo",
            Self::Mageia => "https://openrazer.github.io/#mageia",
            Self::NixOs => "https://openrazer.github.io/#nixos",
            Self::Solus => "https://openrazer.github.io/#solus",
            Self::Slackware => "https://openrazer.github.io/#slackware",
            Self::SteamOs => "https://openrazer.github.io/#steamos",
            Self::Void => "https://openrazer.github.io/#voidlinux",
            Self::Other => DOWNLOAD_PAGE,
        }
    }

    pub fn headers_command(self) -> Option<&'static str> {
        Some(match self {
            Self::Fedora => "sudo dnf install kernel-devel-$(uname -r)",
            Self::Debian | Self::Ubuntu => "sudo apt install linux-headers-$(uname -r)",
            Self::Arch => "sudo pacman -S linux-headers",
            Self::OpenSuse => "sudo zypper install kernel-default-devel",
            Self::Alpine
            | Self::Gentoo
            | Self::Mageia
            | Self::NixOs
            | Self::Solus
            | Self::Slackware
            | Self::SteamOs
            | Self::Void
            | Self::Other => return None,
        })
    }
}

/// İş parçacığındaki son okumanın sonucu; kurulum sayfası buna göre seçilir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    pub driver: DriverState,
    pub group: GroupState,
    pub pkexec: bool,
    pub distro: Distro,
}

pub fn check() -> Setup {
    let kernel = kernel_release();
    Setup {
        driver: driver_state(Path::new("/"), &kernel),
        group: current_group_state(),
        pkexec: pkexec_installed(),
        distro: distro(&fs::read_to_string("/etc/os-release").unwrap_or_default()),
    }
}

fn kernel_release() -> String {
    fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|text| text.trim().to_owned())
        .unwrap_or_default()
}

/// Sürücü bu çekirdek için hazır mı, yoksa DKMS kaynağı var mı?
pub fn driver_state(root: &Path, kernel: &str) -> DriverState {
    if modules_loaded(root) || modules_built(root, kernel) {
        return DriverState::Ready;
    }
    if dkms_source(root) {
        DriverState::NotBuilt {
            kernel: kernel.to_owned(),
        }
    } else {
        DriverState::Missing
    }
}

fn modules_loaded(root: &Path) -> bool {
    fs::read_dir(root.join("sys/module"))
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .any(|entry| entry.file_name().to_string_lossy().starts_with("razer"))
        })
        .unwrap_or(false)
}

fn modules_built(root: &Path, kernel: &str) -> bool {
    let path = root.join("lib/modules").join(kernel).join("modules.dep");
    fs::read_to_string(path)
        .map(|text| text.lines().any(|line| line.contains("razermouse.ko")))
        .unwrap_or(false)
}

fn dkms_source(root: &Path) -> bool {
    let source = fs::read_dir(root.join("usr/src"))
        .map(|entries| {
            entries.filter_map(|entry| entry.ok()).any(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("openrazer-driver-")
            })
        })
        .unwrap_or(false);
    source || root.join("var/lib/dkms/openrazer-driver").exists()
}

/// Kullanıcı `plugdev` grubunda mı, yoksa yeniden giriş mi gerekiyor?
pub fn group_state(root: &Path, user: &str, groups: &[libc::gid_t]) -> GroupState {
    let text = fs::read_to_string(root.join("etc/group")).unwrap_or_default();
    group_state_from(&text, user, groups)
}

fn group_state_from(text: &str, user: &str, groups: &[libc::gid_t]) -> GroupState {
    let Some(line) = text
        .lines()
        .find(|line| line.split(':').next() == Some(GROUP))
    else {
        return GroupState::NotInGroup;
    };
    let mut fields = line.split(':');
    let _name = fields.next();
    let _password = fields.next();
    let gid = fields
        .next()
        .and_then(|gid| gid.parse::<libc::gid_t>().ok());
    let members = fields.next().unwrap_or("");
    if gid.is_some_and(|gid| groups.contains(&gid)) {
        return GroupState::Fine;
    }
    if !user.is_empty() && members.split(',').any(|member| member.trim() == user) {
        return GroupState::NeedsLogin;
    }
    GroupState::NotInGroup
}

fn current_group_state() -> GroupState {
    let user = current_user().unwrap_or_default();
    group_state(Path::new("/"), &user, &active_groups())
}

fn current_user() -> Option<String> {
    // SAFETY: getpwuid geçerli bir kullanıcı kimliği ya da boş işaretçi döner.
    let entry = unsafe { libc::getpwuid(libc::getuid()) };
    if entry.is_null() {
        return None;
    }
    // SAFETY: getpwuid başarılı olduğunda pw_name boş sonlu bir dizgeye işaret eder.
    let name = unsafe { CStr::from_ptr((*entry).pw_name) }.to_str().ok()?;
    Some(name.to_owned())
}

fn active_groups() -> Vec<libc::gid_t> {
    // SAFETY: getgid ve getegid argüman almaz ve her zaman başarılıdır.
    let mut groups = vec![unsafe { libc::getegid() }, unsafe { libc::getgid() }];
    // SAFETY: sorgu 0 boyutla yalnızca sayıyı ister; işaretçi kullanılmaz.
    let count = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
    if count > 0 {
        let mut list = vec![0; count as usize];
        // SAFETY: liste `count` öğelik ve getgroups en çok o kadarını yazar.
        let filled = unsafe { libc::getgroups(count, list.as_mut_ptr()) };
        if filled > 0 {
            groups.extend(&list[..filled as usize]);
        }
    }
    groups.sort_unstable();
    groups.dedup();
    groups
}

/// `PATH` içinde çalıştırılabilir bir `pkexec` var mı?
pub fn has_pkexec(path: Option<&OsStr>) -> bool {
    let Some(path) = path else {
        return false;
    };
    std::env::split_paths(path).any(|dir| is_executable(&dir.join("pkexec")))
}

fn pkexec_installed() -> bool {
    has_pkexec(std::env::var_os("PATH").as_deref()) || is_executable(Path::new("/usr/bin/pkexec"))
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .map(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// `/etc/os-release` içeriğinden dağıtımı seçer.
pub fn distro(os_release: &str) -> Distro {
    let values = |key: &str| {
        os_release.lines().find_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name.trim() == key).then(|| unquote(value.trim()).to_owned())
        })
    };
    let id = values("ID");
    let like = values("ID_LIKE")
        .map(|value| {
            value
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    id.iter()
        .chain(like.iter())
        .find_map(|token| distro_token(token))
        .unwrap_or(Distro::Other)
}

fn unquote(value: &str) -> &str {
    for quote in ['"', '\''] {
        if let Some(inner) = value
            .strip_prefix(quote)
            .and_then(|v| v.strip_suffix(quote))
        {
            return inner;
        }
    }
    value
}

fn distro_token(token: &str) -> Option<Distro> {
    let token = token.to_ascii_lowercase();
    Some(match token.as_str() {
        "fedora" => Distro::Fedora,
        "debian" => Distro::Debian,
        "ubuntu" => Distro::Ubuntu,
        "arch" => Distro::Arch,
        "alpine" => Distro::Alpine,
        "gentoo" => Distro::Gentoo,
        "mageia" => Distro::Mageia,
        "nixos" => Distro::NixOs,
        "solus" => Distro::Solus,
        "slackware" => Distro::Slackware,
        "steamos" => Distro::SteamOs,
        "void" => Distro::Void,
        token if token.starts_with("opensuse") || matches!(token, "suse" | "sles") => {
            Distro::OpenSuse
        }
        _ => return None,
    })
}

/// Bir komutun sonucu; testler komutu çalıştırmadan bunu üretebilir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutput {
    pub code: Option<i32>,
    pub text: String,
}

/// `;` bilerek: başka bir modülün derlenememesi Razer modüllerinin yüklenmesini engellemesin.
pub const REPAIR_COMMAND: [&str; 4] = [
    "pkexec",
    "/usr/bin/sh",
    "-c",
    "dkms autoinstall; modprobe -a razerkbd razermouse razerkraken razeraccessory",
];
const RESTART_COMMAND: [&str; 4] = ["systemctl", "--user", "restart", "openrazer-daemon.service"];
pub const GROUP_COMMAND: [&str; 4] = [
    "pkexec",
    "/usr/bin/sh",
    "-c",
    "groupadd -f plugdev && gpasswd -a \"$(id -nu \"$PKEXEC_UID\")\" plugdev",
];

pub const REPAIR_SUDO: &str =
    "sudo sh -c \"dkms autoinstall; modprobe -a razerkbd razermouse razerkraken razeraccessory\"";
pub const RESTART_TEXT: &str = "systemctl --user restart openrazer-daemon.service";
pub const GROUP_SUDO: &str = "sudo groupadd -f plugdev && sudo gpasswd -a \"$USER\" plugdev";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepairOutcome {
    Fixed,
    NotAuthorised,
    HeadersMissing,
    SecureBoot,
    Failed(String),
}

/// Komutları verilen çalıştırıcıyla dener ve sonucu yorumlar.
pub fn repair_with<F, S>(mut run: F, state_after: S) -> RepairOutcome
where
    F: FnMut(&[&str]) -> RunOutput,
    S: FnOnce() -> DriverState,
{
    let repair = run(&REPAIR_COMMAND);
    if matches!(repair.code, Some(126 | 127)) {
        return RepairOutcome::NotAuthorised;
    }
    if repair.text.contains("Key was rejected") {
        return RepairOutcome::SecureBoot;
    }
    if state_after() != DriverState::Ready {
        return if repair.text.to_lowercase().contains("headers") {
            RepairOutcome::HeadersMissing
        } else {
            RepairOutcome::Failed(failure_text(&repair))
        };
    }
    let restart = run(&RESTART_COMMAND);
    if repair.code != Some(0) || restart.code != Some(0) {
        let mut output = String::new();
        if repair.code != Some(0) {
            output.push_str(&repair.text);
        }
        if restart.code != Some(0) {
            if !output.is_empty() && !restart.text.is_empty() {
                output.push('\n');
            }
            output.push_str(&restart.text);
        }
        return RepairOutcome::Failed(failure_text(&RunOutput {
            code: None,
            text: output,
        }));
    }
    RepairOutcome::Fixed
}

pub fn repair() -> RepairOutcome {
    let kernel = kernel_release();
    repair_with(run_command, || driver_state(Path::new("/"), &kernel))
}

pub fn add_to_group_with<F>(mut run: F) -> Result<(), String>
where
    F: FnMut(&[&str]) -> RunOutput,
{
    let result = run(&GROUP_COMMAND);
    if result.code == Some(0) {
        Ok(())
    } else {
        Err(failure_text(&result))
    }
}

pub fn add_to_group() -> Result<(), String> {
    add_to_group_with(run_command)
}

fn failure_text(result: &RunOutput) -> String {
    let lines = last_lines(&result.text, 6);
    if !lines.is_empty() {
        return lines;
    }
    match result.code {
        Some(code) => format!("exit {code}"),
        None => String::new(),
    }
}

fn last_lines(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .collect();
    let start = lines.len().saturating_sub(count);
    lines[start..].join("\n")
}

/// Komutu kabuk olmadan çalıştırır; argümanlar sabit listelerden gelir.
pub fn run_command(args: &[&str]) -> RunOutput {
    let Some((program, rest)) = args.split_first() else {
        return RunOutput {
            code: None,
            text: String::new(),
        };
    };
    match std::process::Command::new(program).args(rest).output() {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let text = match (stdout.trim(), stderr.trim()) {
                ("", "") => String::new(),
                ("", stderr) => stderr.to_owned(),
                (stdout, "") => stdout.to_owned(),
                (stdout, stderr) => format!("{stdout}\n{stderr}"),
            };
            RunOutput {
                code: output.status.code(),
                text,
            }
        }
        Err(error) => RunOutput {
            code: None,
            text: format!("{program}: {error}"),
        },
    }
}

/// Testlerin kullanacağı geçici kök dizin; sonunda silinir.
#[cfg(test)]
struct TempRoot(std::path::PathBuf);

#[cfg(test)]
impl TempRoot {
    fn new(name: &str) -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "solid-snek-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, relative: &str, text: &str) {
        let path = self.0.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, text).unwrap();
    }

    fn mkdir(&self, relative: &str) {
        fs::create_dir_all(self.0.join(relative)).unwrap();
    }
}

#[cfg(test)]
impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const KERNEL: &str = "6.12.1-test";

    #[test]
    fn a_module_in_modules_dep_for_this_kernel_is_ready() {
        for suffix in [".ko", ".ko.xz", ".ko.zst"] {
            let root = TempRoot::new("modules");
            root.write(
                &format!("lib/modules/{KERNEL}/modules.dep"),
                &format!("kernel/drivers/hid/razermouse{suffix}: kernel/drivers/hid/hid.ko\n"),
            );
            assert_eq!(
                driver_state(&root.0, KERNEL),
                DriverState::Ready,
                "{suffix}"
            );
        }
    }

    #[test]
    fn a_loaded_razer_module_is_ready() {
        let root = TempRoot::new("loaded");
        root.mkdir("sys/module/razerkbd");
        assert_eq!(driver_state(&root.0, KERNEL), DriverState::Ready);
    }

    #[test]
    fn a_module_only_for_an_old_kernel_needs_a_rebuild() {
        let root = TempRoot::new("old-kernel");
        root.write(
            "lib/modules/6.0-old/modules.dep",
            "kernel/drivers/hid/razermouse.ko:\n",
        );
        assert_eq!(driver_state(&root.0, KERNEL), DriverState::Missing);
        root.mkdir("usr/src/openrazer-driver-3.12.1");
        assert_eq!(
            driver_state(&root.0, KERNEL),
            DriverState::NotBuilt {
                kernel: KERNEL.into()
            }
        );
    }

    #[test]
    fn dkms_state_directory_also_means_not_built() {
        let root = TempRoot::new("dkms");
        root.mkdir("var/lib/dkms/openrazer-driver");
        assert_eq!(
            driver_state(&root.0, KERNEL),
            DriverState::NotBuilt {
                kernel: KERNEL.into()
            }
        );
    }

    #[test]
    fn a_computer_without_the_driver_is_missing_it() {
        let root = TempRoot::new("missing");
        assert_eq!(driver_state(&root.0, KERNEL), DriverState::Missing);
    }

    #[test]
    fn group_membership_is_read_from_etc_group_and_active_groups() {
        let root = TempRoot::new("group");
        root.write("etc/group", "root:x:0:root\nplugdev:x:46:alice,bob\n");
        assert_eq!(group_state(&root.0, "alice", &[44, 46]), GroupState::Fine);
        assert_eq!(group_state(&root.0, "alice", &[44]), GroupState::NeedsLogin);
        assert_eq!(group_state(&root.0, "carol", &[44]), GroupState::NotInGroup);
        assert_eq!(group_state(&root.0, "alice", &[46]), GroupState::Fine);
        assert_eq!(group_state(&root.0, "", &[46]), GroupState::Fine);
        root.write("etc/group", "root:x:0:root\n");
        assert_eq!(group_state(&root.0, "alice", &[44]), GroupState::NotInGroup);
        assert_eq!(group_state(&root.0, "alice", &[46]), GroupState::NotInGroup);
    }

    #[test]
    fn distro_links_and_header_commands_follow_os_release() {
        let cases = [
            (
                "ID=fedora\nVERSION_ID=45\n",
                "https://openrazer.github.io/#fedora",
                Some("sudo dnf install kernel-devel-$(uname -r)"),
            ),
            (
                "ID=ubuntu\nID_LIKE=debian\n",
                "https://openrazer.github.io/#ubuntu",
                Some("sudo apt install linux-headers-$(uname -r)"),
            ),
            (
                "ID=debian\n",
                "https://openrazer.github.io/#debian",
                Some("sudo apt install linux-headers-$(uname -r)"),
            ),
            (
                "ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n",
                "https://openrazer.github.io/#ubuntu",
                Some("sudo apt install linux-headers-$(uname -r)"),
            ),
            (
                "ID=arch\n",
                "https://openrazer.github.io/#arch",
                Some("sudo pacman -S linux-headers"),
            ),
            (
                "ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n",
                "https://openrazer.github.io/#opensuse",
                Some("sudo zypper install kernel-default-devel"),
            ),
            (
                "ID=unknown\n",
                "https://openrazer.github.io/#download",
                None,
            ),
            ("", "https://openrazer.github.io/#download", None),
        ];
        for (text, link, headers) in cases {
            let distro = distro(text);
            assert_eq!(distro.download_link(), link, "{text:?}");
            assert_eq!(distro.headers_command(), headers, "{text:?}");
        }
    }

    fn runner(
        outputs: Vec<RunOutput>,
        seen: &RefCell<Vec<Vec<String>>>,
    ) -> impl FnMut(&[&str]) -> RunOutput + '_ {
        let mut outputs = outputs.into_iter();
        move |args| {
            seen.borrow_mut()
                .push(args.iter().map(|arg| (*arg).to_owned()).collect());
            outputs.next().unwrap_or(RunOutput {
                code: Some(0),
                text: String::new(),
            })
        }
    }

    fn succeeded() -> RunOutput {
        RunOutput {
            code: Some(0),
            text: String::new(),
        }
    }

    #[test]
    fn repair_runs_the_fixed_commands_and_reports_success() {
        let seen = RefCell::new(Vec::new());
        let outcome = repair_with(runner(vec![succeeded(), succeeded()], &seen), || {
            DriverState::Ready
        });
        assert_eq!(outcome, RepairOutcome::Fixed);
        let seen = seen.into_inner();
        assert_eq!(seen.len(), 2);
        assert_eq!(
            seen[0],
            [
                "pkexec",
                "/usr/bin/sh",
                "-c",
                "dkms autoinstall; modprobe -a razerkbd razermouse razerkraken razeraccessory"
            ]
        );
        assert_eq!(
            seen[1],
            ["systemctl", "--user", "restart", "openrazer-daemon.service"]
        );
    }

    #[test]
    fn repair_reports_a_closed_password_window() {
        for code in [126, 127] {
            let outcome = repair_with(
                |_| RunOutput {
                    code: Some(code),
                    text: "cancelled".into(),
                },
                || DriverState::NotBuilt {
                    kernel: KERNEL.into(),
                },
            );
            assert_eq!(outcome, RepairOutcome::NotAuthorised, "{code}");
        }
    }

    #[test]
    fn repair_reports_missing_kernel_headers() {
        let outcome = repair_with(
            |_| RunOutput {
                code: Some(1),
                text: "Error! Your kernel headers cannot be found".into(),
            },
            || DriverState::NotBuilt {
                kernel: KERNEL.into(),
            },
        );
        assert_eq!(outcome, RepairOutcome::HeadersMissing);
    }

    #[test]
    fn repair_shows_a_build_error_instead_of_blaming_the_headers() {
        let outcome = repair_with(
            |_| RunOutput {
                code: Some(1),
                text: "Error! Bad return status for module build".into(),
            },
            || DriverState::NotBuilt {
                kernel: KERNEL.into(),
            },
        );
        assert_eq!(
            outcome,
            RepairOutcome::Failed("Error! Bad return status for module build".into())
        );
    }

    #[test]
    fn repair_recognises_secure_boot_even_when_the_module_was_built() {
        let outcome = repair_with(
            |_| RunOutput {
                code: Some(1),
                text: "modprobe: ERROR: could not insert 'razerkbd': Key was rejected by service"
                    .into(),
            },
            || DriverState::Ready,
        );
        assert_eq!(outcome, RepairOutcome::SecureBoot);
    }

    #[test]
    fn repair_shows_the_last_lines_of_another_error() {
        let text = (1..=10)
            .map(|line| format!("error line {line}"))
            .collect::<Vec<_>>()
            .join("\n");
        let outcome = repair_with(
            |args| {
                if args[0] == "systemctl" {
                    RunOutput {
                        code: Some(1),
                        text: text.clone(),
                    }
                } else {
                    succeeded()
                }
            },
            || DriverState::Ready,
        );
        match outcome {
            RepairOutcome::Failed(output) => {
                assert!(output.contains("error line 10"));
                assert!(output.contains("error line 5"));
                assert!(!output.contains("error line 4"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn adding_to_the_group_runs_the_fixed_command() {
        let seen = RefCell::new(Vec::new());
        let result = add_to_group_with(runner(vec![succeeded()], &seen));
        assert_eq!(result, Ok(()));
        assert_eq!(
            seen.into_inner()[0],
            [
                "pkexec",
                "/usr/bin/sh",
                "-c",
                "groupadd -f plugdev && gpasswd -a \"$(id -nu \"$PKEXEC_UID\")\" plugdev"
            ]
        );

        let seen = RefCell::new(Vec::new());
        let failed = add_to_group_with(runner(
            vec![RunOutput {
                code: Some(1),
                text: "gpasswd: permission denied".into(),
            }],
            &seen,
        ));
        assert_eq!(failed, Err("gpasswd: permission denied".into()));
    }

    #[test]
    fn pkexec_is_found_only_when_executable_in_path() {
        let root = TempRoot::new("pkexec");
        let bin = root.0.join("bin");
        fs::create_dir_all(&bin).unwrap();
        assert!(!has_pkexec(Some(root.0.as_os_str())));
        let path = root.0.join("bin").join("pkexec");
        fs::write(&path, b"").unwrap();
        assert!(!has_pkexec(Some(root.0.as_os_str())));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        let dirs = [bin];
        let joined = std::env::join_paths(&dirs).unwrap();
        assert!(has_pkexec(Some(&joined)));
        assert!(!has_pkexec(None));
    }
}
