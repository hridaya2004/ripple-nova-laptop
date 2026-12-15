use super::*;

pub(super) fn doctor(cli: &Cli) -> CmdResult {
    println!("ripple-nova / rcc doctor\n");

    let kernel_rel = std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "unknown".into());
    let kernel_ver = parse_version(&kernel_rel);

    println!("system:");
    println!("  kernel      : {kernel_rel}");
    if let Some((id, pretty)) = os_release() {
        println!("  distro      : {pretty} ({id})");
    }
    match dmi_product() {
        Some(p) => println!("  dmi product : {p}"),
        None => println!("  dmi product : (unreadable)"),
    }
    if let Ok(s) = std::fs::read_to_string("/sys/class/dmi/id/sys_vendor") {
        println!("  dmi vendor  : {}", s.trim());
    }

    // what a failed probe says: the module's absence is the usual reason, and the more useful one
    let probe_error = |e: HwError| {
        if std::path::Path::new("/proc/acpi/call").exists() {
            e.to_string()
        } else {
            "/proc/acpi/call not present (acpi_call module not loaded)".to_string()
        }
    };
    let acpi_res = ripple_hw::linux::AcpiCallEc::probe()
        .map(|ec| format!("available ({}.ECRR/.ECRW)", ec.device()))
        .map_err(probe_error);
    let wmi_res = ripple_hw::linux::WmiEc::probe()
        .map(|ec| format!("available ({})", ec.wmbc()))
        .map_err(probe_error);
    let sysfs_res = ripple_hw::linux::SysfsEc::probe()
        .map(|ec| format!("available ({})", ec.summary()))
        .map_err(err);
    // The ITE HID keyboard is only a question when the EC does not drive the backlight itself.
    let ec_rgb = open_ec(cli).is_ok_and(|mut ec| control::has_keyboard_rgb(ec.as_mut()));
    let hid_res = match probe_hid() {
        Err(_) if ec_rgb => {
            Ok("not needed: the EC drives the keyboard backlight (EC 1897-1899)".to_string())
        }
        r => r,
    };

    println!("\nbackends:");
    for (name, res) in [
        ("acpi_call (ECRR/ECRW)", &acpi_res),
        ("wmi GetSetULong (WMBC)", &wmi_res),
        ("sysfs uniwill (>=6.19)", &sysfs_res),
        ("hidraw RGB keyboard", &hid_res),
    ] {
        match res {
            Ok(v) => println!("  {name:28}: {v}"),
            Err(e) => println!("  {name:28}: no — {e}"),
        }
    }

    // Actionable fix block: concrete install/load commands + URLs.
    let mut fixes: Vec<String> = Vec::new();
    if let Err(e) = &acpi_res {
        fixes.push("acpi_call kernel module (backs BOTH the acpi_call and WMI EC paths):".into());
        fixes.push(format!("  error: {e}"));
        if e.contains("sudo") || e.contains("permission") {
            fixes.push("  → run rcc with sudo (writing /proc/acpi/call requires root)".into());
        } else if e.contains("ECRR") {
            fixes.push(
                "  → method discovery failed: no device on this DSDT answered to <path>.ECRR"
                    .into(),
            );
            fixes.push("    (the paths actually tried are listed in the error above)".into());
        }
        match module_path("acpi_call") {
            Some(p) if !std::path::Path::new("/proc/acpi/call").exists() => {
                fixes.push(format!(
                    "  installed ({p}) but not loaded → run: sudo modprobe acpi_call"
                ));
            }
            Some(_) => {}
            None => {
                match distro_family().as_deref() {
                    Some("arch") => fixes.push("  install:  sudo pacman -S acpi_call        # Arch (extra repo)".into()),
                    Some("debian") => fixes.push("  install:  sudo apt install acpi-call-dkms # Debian/Ubuntu".into()),
                    _ => fixes.push(
                        "  install:  git clone https://github.com/mkottman/acpi_call && cd acpi_call && make".into(),
                    ),
                }
                fixes.push(
                    "  load:     sudo modprobe acpi_call          # creates /proc/acpi/call".into(),
                );
            }
        }
        fixes.push("  source:   https://github.com/mkottman/acpi_call".into());
        fixes.push(String::new());
    }
    if sysfs_res.is_err() {
        fixes.push(
            "uniwill-laptop kernel driver (hwmon temps/fans, charge limit, lightbar, hotkeys):"
                .into(),
        );
        if module_loaded("uniwill-laptop") {
            fixes.push(
                "  loaded, but no hwmon device → this copy of the driver may not list this machine:".into(),
            );
            fixes.push(
                "  try:     ./install.sh    # builds the driver with the Ripple Nova entry".into(),
            );
        } else if let Some(p) = module_path("uniwill-laptop") {
            fixes.push(format!(
                "  present ({p}) → run: sudo modprobe uniwill-laptop"
            ));
            fixes.push(
                "  no hwmon after load? → ./install.sh (the kernel's own copy may not list this machine)"
                    .into(),
            );
        } else if kernel_ver.is_some_and(|v| v < (6, 19)) {
            fixes.push(format!(
                "  kernel {kernel_rel} < 6.19 → driver is mainline since 6.19; upgrade the kernel"
            ));
            fixes.push("  or build out-of-tree: https://github.com/Wer-Wolf/uniwill-laptop".into());
        } else {
            fixes.push(
                "  module missing on a ≥6.19 kernel → CONFIG_X86_PLATFORM_DRIVERS_UNIWILL not set?"
                    .into(),
            );
            fixes.push("  check:   grep UNIWILL /boot/config-$(uname -r)   # or: zgrep UNIWILL /proc/config.gz".into());
        }
        fixes.push(
            "  docs:    https://docs.kernel.org/admin-guide/laptops/uniwill-laptop.html".into(),
        );
        fixes.push(String::new());
    }
    if let Err(e) = &hid_res {
        fixes.push("RGB keyboard: neither the EC nor an ITE (048D) controller reports one:".into());
        fixes.push(format!("  {e}"));
        fixes.push(
            "  ITE protocol: https://github.com/rodgomesc/avell-unofficial-control-center".into(),
        );
        fixes.push(String::new());
    }
    let had_fixes = !fixes.is_empty();
    if had_fixes {
        println!("\nfix:");
        for line in fixes {
            println!("{line}");
        }
    }

    if had_fixes {
        println!("EC:");
    } else {
        println!("\nEC:");
    }
    match open_ec(cli) {
        Ok(mut ec) => {
            println!("  backend     : {}", ec.name());
            println!(
                "  model       : {}",
                ripple_hw::linux::detect_model(Some(ec.as_mut()))
            );
            if let Ok(s1) = ec.read(addr::SUPPORT_BYTE1) {
                println!("  support[1]  : {s1:#010b}");
            }
        }
        Err(e) => {
            println!("  backend     : none ({e})");
            println!("  model       : {}", ripple_hw::linux::detect_model(None));
        }
    }

    println!("\nOEM package:");
    match oem_dir(cli) {
        Some(d) => {
            println!("  root        : {}", d.display());
            match model_dir(cli, None) {
                Ok(dir) => match list_profiles(&dir) {
                    Ok(p) => println!(
                        "  fan tables  : {} profiles: {}",
                        dir.file_name().unwrap_or_default().to_string_lossy(),
                        p.join(", ")
                    ),
                    Err(e) => println!("  fan tables  : error {e}"),
                },
                Err(e) => println!("  fan tables  : {e}"),
            }
        }
        None => println!("  root        : not found (pass --oem-dir)"),
    }

    println!("\nRGB solution:");
    match &hid_res {
        Ok(v) if v.starts_with("not needed") => println!("  {v}"),
        Ok(v) => println!("  {v} → a HID RGB device (only the EC solution is supported)"),
        Err(e) => println!("  {e} → EC-solution RGB likely (registers 1897-1902)"),
    }

    Ok(())
}

/// Sysfs HID device dirs look like `0003:048D:8291.0003`
/// (bus:vendor:product.instance, optionally `hid:`-prefixed).
pub(super) fn probe_hid() -> Result<String, String> {
    let mut total = 0usize;
    let mut found: Option<String> = None;
    if let Ok(rd) = std::fs::read_dir("/sys/bus/hid/devices") {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            total += 1;
            let id = name.rsplit("hid:").next().unwrap_or("");
            let core = id.split('.').next().unwrap_or("");
            let mut parts = core.split(':');
            let _bus = parts.next();
            let vendor = parts.next().unwrap_or("");
            if vendor.eq_ignore_ascii_case("048D") {
                found = Some(name);
                break;
            }
        }
    }
    match found {
        Some(n) => Ok(format!("ITE (048D) controller present: {n}")),
        None if total > 0 => Err(format!("no ITE (048D) device among {total} HID device(s)")),
        None => Err("no HID devices found".into()),
    }
}

/// `"7.2.15-arch1-1"` → `Some((7, 2))`.
pub(super) fn parse_version(s: &str) -> Option<(u32, u32)> {
    let mut it = s.split(|c: char| !c.is_ascii_digit());
    let major = it.next()?.parse().ok()?;
    let minor = it.next()?.parse().ok()?;
    Some((major, minor))
}

/// Read `/etc/os-release` → `(ID, PRETTY_NAME)`.
pub(super) fn os_release() -> Option<(String, String)> {
    let text = std::fs::read_to_string("/etc/os-release").ok()?;
    let mut id = String::new();
    let mut pretty = String::new();
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("ID=") {
            id = v.trim_matches('"').to_string();
        }
        if let Some(v) = line.strip_prefix("PRETTY_NAME=") {
            pretty = v.trim_matches('"').to_string();
        }
    }
    (!id.is_empty()).then_some((id, pretty))
}

/// Map the distro to a package-manager family for install hints.
pub(super) fn distro_family() -> Option<String> {
    let text = std::fs::read_to_string("/etc/os-release").ok()?;
    let mut id = String::new();
    let mut like = String::new();
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("ID=") {
            id = v.trim_matches('"').to_string();
        }
        if let Some(v) = line.strip_prefix("ID_LIKE=") {
            like = v.trim_matches('"').to_string();
        }
    }
    let all = format!("{id} {like}").to_lowercase();
    let toks: Vec<&str> = all.split_whitespace().collect();
    if toks.iter().any(|t| {
        matches!(
            *t,
            "arch" | "archlinux" | "manjaro" | "endeavouros" | "cachyos"
        )
    }) {
        return Some("arch".into());
    }
    if toks.iter().any(|t| {
        matches!(
            *t,
            "debian" | "ubuntu" | "linuxmint" | "pop" | "raspbian" | "elementary"
        )
    }) {
        return Some("debian".into());
    }
    Some(id)
}

/// `modinfo -n <name>` → module file path (works for builtin modules too).
pub(super) fn module_path(name: &str) -> Option<String> {
    let out = std::process::Command::new("modinfo")
        .arg("-n")
        .arg(name)
        .output()
        .ok()?;
    if out.status.success() {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

/// Whether a module is currently loaded (checks `/sys/module`, dash/underscore agnostic).
pub(super) fn module_loaded(name: &str) -> bool {
    let target = name.replace('-', "_");
    std::fs::read_dir("/sys/module")
        .map(|rd| {
            rd.flatten()
                .any(|e| e.file_name().to_string_lossy().replace('-', "_") == target)
        })
        .unwrap_or(false)
}
