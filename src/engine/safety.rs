use crate::engine::models::{BackendKind, RiskInfo, RiskLevel};

/// Validates a single package identifier to prevent empty names, flag injection,
/// path traversal, control characters, or argument hazards.
pub fn is_valid_package_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 255 {
        return false;
    }
    if id.starts_with('-') || id == "." || id == ".." {
        return false;
    }
    id.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-' | '_' | ':' | '@'))
}

pub fn validate_package_ids(ids: &[String]) -> Result<(), Vec<String>> {
    let invalid: Vec<String> = ids
        .iter()
        .filter(|id| !is_valid_package_id(id))
        .cloned()
        .collect();
    if invalid.is_empty() {
        Ok(())
    } else {
        Err(invalid)
    }
}

/// Classifies a package by how dangerous removing it is to system bootability/stability.
pub fn classify_risk(pkg_name: &str, backend: BackendKind) -> RiskInfo {
    if backend == BackendKind::Flatpak {
        return RiskInfo::default();
    }

    let name = pkg_name.to_ascii_lowercase();
    let base = name.split(':').next().unwrap_or(&name);

    let critical_exact: &[(&str, &str)] = &[
        ("linux", "Linux kernel"),
        ("linux-lts", "Linux LTS kernel"),
        ("linux-zen", "Linux Zen kernel"),
        ("linux-hardened", "Linux Hardened kernel"),
        ("linux-cachyos", "CachyOS Linux kernel"),
        ("linux-image-amd64", "Linux kernel meta-package"),
        ("kernel", "Linux kernel"),
        ("kernel-core", "Linux kernel core"),
        ("systemd", "Init system and service manager"),
        ("systemd-libs", "Core systemd libraries"),
        ("glibc", "C standard library"),
        ("libc6", "C standard library"),
        ("base", "Base system meta-package"),
        ("base-files", "Base system files"),
        ("filesystem", "Base filesystem layout"),
        ("coreutils", "Core GNU utilities"),
        ("util-linux", "Essential Linux utilities"),
        ("bash", "Default system shell"),
        ("sh", "System shell"),
        ("dash", "Default Debian system shell"),
        ("sudo", "Privilege escalation utility"),
        ("shadow", "User/password management"),
        ("pam", "Pluggable authentication modules"),
        ("libpam0g", "Pluggable authentication modules"),
        ("dbus", "System message bus"),
        ("openssl", "Core cryptography library"),
        ("libssl3", "Core cryptography library"),
        ("ca-certificates", "TLS root certificates"),
        ("pacman", "System package manager"),
        ("libalpm", "Pacman backend library"),
        ("apt", "System package manager"),
        ("dpkg", "Debian package manager"),
        ("dnf", "System package manager"),
        ("dnf5", "System package manager"),
        ("rpm", "RPM package manager"),
        ("init", "System init process"),
        ("initscripts", "System init scripts"),
        ("procps-ng", "Process management utilities"),
        ("e2fsprogs", "Ext2/3/4 filesystem utilities"),
        ("btrfs-progs", "Btrfs filesystem utilities"),
    ];

    for &(pat, reason) in critical_exact {
        if base == pat {
            return RiskInfo {
                level: RiskLevel::Critical,
                reason: Some(reason),
            };
        }
    }

    if base.starts_with("linux-image-")
        || base.starts_with("kernel-core-")
        || (base.starts_with("linux-cachyos") && !base.ends_with("-headers"))
    {
        return RiskInfo {
            level: RiskLevel::Critical,
            reason: Some("Linux kernel image"),
        };
    }

    let caution_exact: &[(&str, &str)] = &[
        ("grub", "Bootloader"),
        ("grub2", "Bootloader"),
        ("limine", "Bootloader"),
        ("refind", "UEFI Boot Manager"),
        ("efibootmgr", "UEFI boot manager"),
        ("mkinitcpio", "Initramfs generator"),
        ("dracut", "Initramfs generator"),
        ("linux-firmware", "Hardware firmware blobs"),
        ("networkmanager", "Network management service"),
        ("network-manager", "Network management service"),
        ("wpa_supplicant", "Wi-Fi authentication daemon"),
        ("iwd", "Wireless daemon"),
        ("dhcpcd", "DHCP client daemon"),
        ("openssh", "SSH client/server"),
        ("openssh-server", "SSH server"),
        ("polkit", "Authorization framework"),
        ("pipewire", "Audio/video server"),
        ("wireplumber", "PipeWire session manager"),
        ("pulseaudio", "Audio server"),
        ("mesa", "3D graphics drivers"),
        ("xorg-server", "X11 display server"),
        ("xwayland", "Wayland X11 compatibility"),
        ("wayland", "Display server protocol"),
        ("gdm", "Display manager"),
        ("sddm", "Display manager"),
        ("lightdm", "Display manager"),
        ("seatd", "Seat management daemon"),
        ("nvidia", "NVIDIA GPU driver"),
        ("nvidia-dkms", "NVIDIA GPU driver"),
        ("nvidia-open", "NVIDIA GPU driver"),
        ("ufw", "Firewall"),
        ("nftables", "Firewall framework"),
        ("iptables", "Firewall framework"),
        ("cryptsetup", "Disk encryption utilities"),
    ];

    for &(pat, reason) in caution_exact {
        if base == pat {
            return RiskInfo {
                level: RiskLevel::Caution,
                reason: Some(reason),
            };
        }
    }

    if base.starts_with("nvidia-") && !base.contains("settings") {
        return RiskInfo {
            level: RiskLevel::Caution,
            reason: Some("NVIDIA driver component"),
        };
    }

    RiskInfo::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_ids_strictly() {
        assert!(is_valid_package_id("firefox"));
        assert!(is_valid_package_id("org.mozilla.firefox"));
        assert!(is_valid_package_id("g++"));
        assert!(is_valid_package_id("libc6:amd64"));
        assert!(is_valid_package_id("python@3.12"));

        assert!(!is_valid_package_id(""));
        assert!(!is_valid_package_id("-rf"));
        assert!(!is_valid_package_id("--noconfirm"));
        assert!(!is_valid_package_id(".."));
        assert!(!is_valid_package_id("foo bar"));
        assert!(!is_valid_package_id("foo;rm"));
        assert!(!is_valid_package_id("foo\0bar"));
    }

    #[test]
    fn classifies_risk_tiers() {
        assert_eq!(
            classify_risk("systemd", BackendKind::Pacman).level,
            RiskLevel::Critical
        );
        assert_eq!(
            classify_risk("linux-cachyos", BackendKind::Pacman).level,
            RiskLevel::Critical
        );
        assert_eq!(
            classify_risk("networkmanager", BackendKind::Pacman).level,
            RiskLevel::Caution
        );
        assert_eq!(
            classify_risk("firefox", BackendKind::Pacman).level,
            RiskLevel::Normal
        );
        assert_eq!(
            classify_risk("systemd", BackendKind::Flatpak).level,
            RiskLevel::Normal
        );
    }
}
