use super::mode::fan_profile;
use super::*;

pub(super) fn fan_mode_name(b: u8) -> &'static str {
    // the high nibble is the mode; the low one carries flags the EC sets itself (0x47, 0xA7, ...)
    match b {
        0x81..=0x85 => "user-level",
        _ => match b & 0xF0 {
            0x00 => "normal",
            0x10 => "turbo",
            0x40 => "fan-boost",
            0x80 => "user",
            0xA0 => "user-himode",
            _ => "unknown",
        },
    }
}

pub(super) fn fan(cli: &Cli, cmd: &FanCmd) -> CmdResult {
    match cmd {
        FanCmd::Curve { cmd } => match cmd {
            CurveCmd::List { model } => {
                let dir = model_dir(cli, model.clone())?;
                let profiles = list_profiles(&dir)?;
                println!("profiles in {}:", dir.display());
                for p in profiles {
                    if let Ok(t) = FanTable::load(dir.join(format!("{p}.json"))) {
                        println!(
                            "  {:5} activated={} cpu[0..3]={:?}",
                            t.Name,
                            t.Activated,
                            t.CPU.iter()
                                .take(4)
                                .map(|c| (c.up_t, c.down_t, c.duty))
                                .collect::<Vec<_>>()
                        );
                    } else {
                        println!("  {p} (unparseable)");
                    }
                }
                Ok(())
            }
            CurveCmd::Show { profile, model } => {
                let dir = model_dir(cli, model.clone())?;
                let t = FanTable::load(dir.join(format!("{profile}.json")))?;
                println!("{}", serde_json::to_string_pretty(&t).map_err(|e| e.to_string())?);
                Ok(())
            }
            CurveCmd::File { path } => {
                let t = FanTable::load(path)?;
                println!("{}", serde_json::to_string_pretty(&t).map_err(|e| e.to_string())?);
                Ok(())
            }
        },
        FanCmd::Boost { state } => {
            if state.as_bool() && Config::load().fan.enabled {
                return Err("the custom fan profile is on and would undo the boost: `rcc fan custom off` first".into());
            }
            let mut ec = open_ec(cli)?;
            let (old, new) = control::set_boost(ec.as_mut(), state.as_bool())?;
            if old == new {
                println!("fan boost already {}", if state.as_bool() { "on" } else { "off" });
            } else {
                println!("fan control byte {old:#04x} → {new:#04x} ({})", fan_mode_name(new));
            }
            Ok(())
        }
        FanCmd::Custom { cmd } => fan_custom(cli, cmd),
        FanCmd::Release { force } => {
            // the service runs this whenever it stops; without the custom profile the fans are not
            // ours (a user's Boost, say), so leave them alone
            if !*force && !Config::load().fan.enabled {
                println!("the custom fan profile is off, the fans are not under its control (--force hands them back anyway)");
                return Ok(());
            }
            let mut ec = open_ec(cli)?;
            control::fan_release(ec.as_mut())?;
            println!("fans handed back to the firmware");
            Ok(())
        }
        FanCmd::Level { level } => Err(format!(
            "fan level {level} refused: user fan levels (0x81..0x85) read their PWM from tables that are \
             empty on this EC (curve RAM 3840..4095 is all zero; regs 1859..1862 are GPU cTGP/Dynamic \
             Boost here), so the fans could be told to stop. Use `fan custom` or `fan boost on|off`."
        )),
    }
}

pub(super) fn fan_custom(cli: &Cli, cmd: &CustomFanCmd) -> CmdResult {
    let cfg = Config::load();
    match cmd {
        CustomFanCmd::Show { profile } => {
            let p = fan_profile(cli, &cfg, profile)?;
            let set = cfg.fan_set(p);
            let anchors: Vec<String> = control::FAN_ANCHORS
                .iter()
                .map(|t| format!("{t:>4}"))
                .collect();
            let row = |d: &[u8; 5]| d.iter().map(|d| format!("{d:>4}")).collect::<String>();
            println!(
                "custom fan profile: {} (curves of {}, {})",
                if cfg.fan.enabled { "on" } else { "off" },
                cfg.profile_label(p),
                if cfg.fan_sets.contains_key(&cfg.profile_key(p)) {
                    "yours"
                } else {
                    "the default"
                }
            );
            println!("  °C            {}", anchors.concat());
            println!("  fan 1 (CPU) % {}", row(&set.cpu));
            println!("  fan 2 (GPU) % {}", row(&set.gpu));
            println!(
                "  (linear between the points; at {} °C or with no sensor both fans run at 100 %)",
                control::FAN_PANIC_C
            );
        }
        CustomFanCmd::On => {
            Config::update(|c| {
                c.fan.enabled = true;
                Ok(())
            })?;
            // the engine leaves a boost alone, so end it first or the profile would never take over
            if let Ok(mut ec) = open_ec(cli) {
                if ec
                    .read(addr::MAFAN_CONTROL_BYTE)
                    .is_ok_and(control::is_boosted)
                {
                    control::fan_release(ec.as_mut())?;
                }
            }
            println!(
                "custom fan profile on: the ripple-nova service applies it within a few seconds"
            );
        }
        CustomFanCmd::Off => {
            Config::update(|c| {
                c.fan.enabled = false;
                Ok(())
            })?;
            control::fan_release(open_ec(cli)?.as_mut())?;
            println!("custom fan profile off, fans handed back to the firmware");
        }
        CustomFanCmd::Set { cpu, gpu, profile } => {
            let arr = |v: &Vec<u8>| {
                <[u8; 5]>::try_from(v.as_slice())
                    .map_err(|_| "need exactly five values".to_string())
            };
            let label = Config::update(|cfg| {
                let p = fan_profile(cli, cfg, profile)?;
                let mut set = cfg.fan_set(p);
                if let Some(v) = cpu {
                    set.cpu = arr(v)?;
                }
                if let Some(v) = gpu {
                    set.gpu = arr(v)?;
                }
                set.validate()?;
                cfg.set_fan_set(p, set);
                Ok(cfg.profile_label(p))
            })?;
            println!(
                "curves of {label} saved (on at {:?} °C)",
                control::FAN_ANCHORS
            );
        }
        CustomFanCmd::Reset { profile } => {
            let label = Config::update(|cfg| {
                let p = fan_profile(cli, cfg, profile)?;
                let default = cfg.fan_default(p);
                cfg.set_fan_set(p, default);
                Ok(cfg.profile_label(p))
            })?;
            println!("curves of {label} back to the default preset");
        }
        CustomFanCmd::Run { seconds } => {
            static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if let Some(s) = *seconds {
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(s));
                    STOP.store(true, std::sync::atomic::Ordering::Relaxed);
                });
            }
            if !cfg.fan.enabled {
                return Err("the custom profile is off: `rcc fan custom on` first".into());
            }
            control::fan_loop(&STOP);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fan_modes_are_named_by_their_high_nibble() {
        // the EC keeps flag bits in the low nibble of a live control byte
        assert_eq!(fan_mode_name(0x47), "fan-boost");
        assert_eq!(fan_mode_name(0xA7), "user-himode");
        assert_eq!(fan_mode_name(0x00), "normal");
        assert_eq!(fan_mode_name(0x83), "user-level");
        assert_eq!(fan_mode_name(0x60), "unknown");
    }
}
