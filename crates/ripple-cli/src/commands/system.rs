use super::*;

pub(super) fn battery(cmd: &BatteryCmd) -> CmdResult {
    let u = uniwill()
        .map_err(|e| format!("battery charge modes need the uniwill kernel driver: {e}"))?;
    match cmd {
        BatteryCmd::Get => {
            let (sel, all) = u.charge_types()?;
            println!("battery charge mode: {sel} (available: {})", all.join(", "));
            Ok(())
        }
        BatteryCmd::Profile { profile } => {
            // OEM names map onto the kernel charge_types interface.
            let want = match profile {
                ProfileChoice::Performance | ProfileChoice::Standard => "Standard",
                ProfileChoice::Balanced | ProfileChoice::LongLife => "Long_Life",
                ProfileChoice::Healthy | ProfileChoice::Trickle => "Trickle",
            };
            let (_sel, all) = u.charge_types()?;
            u.set_charge_types(want)?;
            println!(
                "battery charge mode → {want} (available: {})",
                all.join(", ")
            );
            Ok(())
        }
    }
}

/// Kernel platform attributes (`rcc system`).
pub(super) fn system(cmd: &Option<SystemCmd>) -> CmdResult {
    let u = uniwill().map_err(|e| format!("platform attrs need the uniwill driver: {e}"))?;

    match cmd {
        None | Some(SystemCmd::Show { name: None }) => {
            println!("platform attributes:");
            let mut shown = 0;
            for (n, v) in u.platform_attrs() {
                match v {
                    Some(v) => {
                        println!("  {n:24} = {v}");
                        shown += 1;
                    }
                    None => println!("  {n:24} - (not exposed by this kernel/device)"),
                }
            }
            if shown > 0 {
                println!("\nset: rcc system set <name> <value>  (e.g. fn-lock on)");
            }
            Ok(())
        }
        Some(SystemCmd::Show { name: Some(name) }) => {
            let n = canonical_attr(name)?;
            println!("{n} = {}", u.get_attr(n)?);
            Ok(())
        }
        Some(SystemCmd::Set { name, value }) => {
            let n = canonical_attr(name)?;
            let new = control::set_attr(&u, n, value).map_err(|e| {
                let allowed = attr_value_hint(n);
                if allowed.is_empty() {
                    e.to_string()
                } else {
                    format!("{e} — {n} accepts: {allowed}")
                }
            })?;
            println!("{n} → {new}");
            Ok(())
        }
    }
}

/// Accept `fn-lock` / `fnlock` / `fn_lock` spellings → ABI name.
pub(super) fn canonical_attr(input: &str) -> Result<&'static str, String> {
    let norm: String = input
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let hit = [
        ("fnlock", "fn_lock"),
        ("superkey", "super_key_enable"),
        ("super", "super_key_enable"),
        ("touchpad", "touchpad_toggle_enable"),
        ("touchpadtoggle", "touchpad_toggle_enable"),
        ("rainbow", "rainbow_animation"),
        ("breathing", "breathing_in_suspend"),
        ("breathingsuspend", "breathing_in_suspend"),
        ("usbc", "usb_c_power_priority"),
        ("usbcpriority", "usb_c_power_priority"),
        ("ctgp", "ctgp_offset"),
        ("tgp", "ctgp_offset"),
        ("acautoboot", "ac_auto_boot"),
        ("powershare", "usb_powershare_high"),
        ("usbpowershare", "usb_powershare_high"),
    ]
    .iter()
    .find(|(k, _)| *k == norm)
    .map(|(_, v)| *v)
    .or_else(|| {
        ripple_hw::linux::PLATFORM_ATTRS
            .iter()
            .find(|a| a.replace('_', "") == norm)
            .copied()
    });
    hit.ok_or_else(|| {
        format!(
            "unknown attribute '{input}' (known: {})",
            ripple_hw::linux::PLATFORM_ATTRS.join(", ")
        )
    })
}

/// Legal values per attribute, for error messages.
pub(super) fn attr_value_hint(name: &str) -> &'static str {
    match name {
        "usb_c_power_priority" => "charging | performance",
        "ctgp_offset" => "integer watts (GPU power, use with care)",
        _ => "on | off",
    }
}
