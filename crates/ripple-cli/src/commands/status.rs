use super::fan::fan_mode_name;
use super::*;

pub(super) fn status(cli: &Cli) -> CmdResult {
    let mut ec = open_ec(cli)?;

    println!("mode:");
    let stock = control::stock(Some(ec.as_mut()));
    let cfg = Config::load();
    match control::running(ec.as_mut(), &stock, &cfg.profiles) {
        Ok(Some(p)) => println!("  profile         : {}", cfg.profile_label(p)),
        Ok(None) => println!("  profile         : unknown (matches no profile)"),
        Err(e) => println!("  profile         : unreadable ({e})"),
    }
    if let Ok((pl1, pl2)) = control::pl_setting(ec.as_mut()) {
        println!("  power limits    : PL1 {pl1} W / PL2 {pl2} W");
    }
    // Raw control bytes only in debug builds.
    if cfg!(debug_assertions) {
        if let Ok(b) = ec.read(addr::MAFAN_CONTROL_BYTE) {
            println!(
                "  [debug] fan control byte: {b:#04x} ({})",
                fan_mode_name(b)
            );
        }
    }

    // Sensors: kernel uniwill hwmon first (real hardware), EC fallback.
    let sysfs = uniwill().ok();
    match sysfs.as_ref().and_then(|u| u.sensors().ok()) {
        Some(s) => {
            println!("sensors (uniwill hwmon):");
            for (l, mv) in &s.temps {
                println!("  temp {l:8}: {:5.1} °C", *mv as f64 / 1000.0);
            }
            for (i, (l, rpm)) in s.fans.iter().enumerate() {
                let pwm = match s.pwms.get(i) {
                    Some(p) => format!("pwm {p:>3} ({:2.0} %)", *p as f64 * 100.0 / 255.0),
                    None => String::new(),
                };
                println!("  {l:13}: {rpm:>5} rpm  {pwm}");
            }
        }
        None => {
            println!("fans (EC):");
            let l = ec.read(addr::MAIN_FAN_L_DUTY).unwrap_or(0);
            let r = ec.read(addr::MAIN_FAN_R_DUTY).unwrap_or(0);
            println!(
                "  duty L/R        : {} % / {} %",
                duty_from_ec(l),
                duty_from_ec(r)
            );
            let rpm1 = read_tach(&mut ec, addr::MAIN_FAN_RPM1, addr::MAIN_FAN_RPM2);
            let rpm2 = read_tach(&mut ec, addr::SECOND_FAN_RPM1, addr::SECOND_FAN_RPM2);
            println!("  rpm main/second : {rpm1} / {rpm2}");
        }
    }

    println!("battery:");
    if let Some(u) = &sysfs {
        if let Ok((sel, all)) = u.charge_types() {
            println!("  charge mode     : {sel} (available: {})", all.join(", "));
        }
        if let Ok(b) = u.battery() {
            println!("  status          : {}", b.status.trim());
            println!("  health          : {}", b.health.trim());
        }
    }

    let lightbar = control::has_lightbar(ec.as_mut());
    if let Some(u) = sysfs.as_ref().filter(|_| lightbar) {
        if let Ok((r, g, b, bri)) = u.lightbar() {
            println!("lightbar:");
            println!("  color           : #{r:02x}{g:02x}{b:02x}  brightness {bri}");
        }
    }

    // Fan table summary (read-only, from OEM files)
    if let Ok(dir) = model_dir(cli, None) {
        println!("fan tables ({}):", dir.display());
        if let Ok(profiles) = list_profiles(&dir) {
            for p in profiles {
                if let Ok(t) = FanTable::load(dir.join(format!("{p}.json"))) {
                    println!(
                        "  {:5} PL1={:>4} PL2={:>4} TCC={:>3} activated={}",
                        t.Name,
                        t.pl1()
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "NA".into()),
                        t.pl2()
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "NA".into()),
                        t.TCC.as_deref().unwrap_or("-"),
                        t.Activated
                    );
                }
            }
        }
    }

    if let Some(oem) = oem_dir(cli) {
        let reg = oem.join("RGBKeyboard.reg");
        if reg.is_file() {
            if let Ok(state) = RgbRegState::load(&reg) {
                println!("rgb (saved state):");
                for (k, v) in &state.globals {
                    println!("  {k:22} = {v}");
                }
                for (zone, effects) in &state.zones {
                    println!("  zone {zone}: {} saved effects", effects.len());
                }
            }
        }
    }

    Ok(())
}

/// EC tach registers are big-endian as listed in the OEM map:
/// main = (BYTE1@1124 << 8) | BYTE2@1125, second = (BYTE1@1132 << 8) | BYTE2@1131.
/// Verified against hwmon: 0x07E2 = 2018 rpm = fan1_input (2026-11-12).
pub(super) fn read_tach(ec: &mut Box<dyn EcAccess>, hi_reg: u16, lo_reg: u16) -> u16 {
    let hi = ec.read(hi_reg).unwrap_or(0) as u16;
    let lo = ec.read(lo_reg).unwrap_or(0) as u16;
    (hi << 8) | lo
}

pub(super) fn monitor(cli: &Cli, interval: f64) -> CmdResult {
    let sleep = std::time::Duration::from_secs_f64(interval.max(0.2));

    // Preferred: kernel hwmon (real temps + fans, no sudo needed).
    if let Ok(u) = uniwill() {
        println!(
            "{:<8} {:>8} {:>8} {:>8} {:>8} {:>6}",
            "t(s)", "cpu°C", "gpu°C", "rpm1", "rpm2", "pwm1"
        );
        let mut t = 0.0f64;
        loop {
            if let Ok(s) = u.sensors() {
                let (cpu, gpu) = control::cpu_gpu_temps(&s);
                let f1 = s.fans.first().map(|(_, v)| *v).unwrap_or(0);
                let f2 = s.fans.get(1).map(|(_, v)| *v).unwrap_or(0);
                let pwm = s.pwms.first().copied().unwrap_or(0);
                println!(
                    "{t:<8.1} {:>8} {:>8} {:>8} {:>8} {:>6}",
                    cpu.map(|v| format!("{v:.1}")).unwrap_or_else(|| "-".into()),
                    gpu.map(|v| format!("{v:.1}")).unwrap_or_else(|| "-".into()),
                    f1,
                    f2,
                    pwm
                );
            }
            std::thread::sleep(sleep);
            t += sleep.as_secs_f64();
        }
    }

    // Fallback: EC registers (acpi/wmi).
    let mut ec = open_ec(cli)?;
    println!("{:<8} {:>8} {:>8} {:>8}", "t(s)", "dutyL%", "rpm1", "rpm2");
    let mut t = 0.0f64;
    loop {
        let l = ec.read(addr::MAIN_FAN_L_DUTY).unwrap_or(0);
        let rpm1 = read_tach(&mut ec, addr::MAIN_FAN_RPM1, addr::MAIN_FAN_RPM2);
        let rpm2 = read_tach(&mut ec, addr::SECOND_FAN_RPM1, addr::SECOND_FAN_RPM2);
        println!("{t:<8.1} {:>8} {:>8} {:>8}", duty_from_ec(l), rpm1, rpm2);
        std::thread::sleep(sleep);
        t += sleep.as_secs_f64();
    }
}
