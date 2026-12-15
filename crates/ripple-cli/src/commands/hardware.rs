use super::*;

pub(super) fn touchpad(choice: crate::TouchpadChoice) -> CmdResult {
    use crate::TouchpadChoice::*;
    let powered = ripple_hw::touchpad::is_on().ok_or("no Uniwill touchpad (i2c-UNIW*) found")?;
    // powered but silent: the corner double tap switched it off; that is "off" here and in the window too
    let surface = ripple_hw::touchpad::surface_on();
    let silent = powered && surface == Some(false);
    let now =
        control::touchpad_state(Some(powered), ripple_hw::touchpad::surface_on()).unwrap_or(false);
    let want = match choice {
        On => true,
        Off => false,
        Toggle => !now,
        Status => {
            println!(
                "touchpad: {}",
                if silent {
                    "off (silenced by the double tap, LED on)"
                } else if powered {
                    "on"
                } else {
                    "off (powered down, LED on)"
                }
            );
            return Ok(());
        }
    };
    control::set_touchpad(want)?;
    println!(
        "touchpad: {}",
        if want {
            "on"
        } else {
            "off (powered down, LED on)"
        }
    );
    Ok(())
}

/// `rcc gpu`: the NVIDIA GPU's state and clock offsets.
pub(super) fn gpu(cmd: &GpuCmd) -> CmdResult {
    let g = ripple_hw::gpu::Gpu::open().map_err(|e| {
        format!("{e}: the GPU settings need the NVIDIA driver (README, \"The NVIDIA driver\")")
    })?;
    match cmd {
        GpuCmd::Show => {}
        GpuCmd::Set { core, mem } => {
            let t = Config::update_gpu(|t| {
                t.core_mhz = core.unwrap_or(t.core_mhz);
                t.mem_mhz = mem.unwrap_or(t.mem_mhz);
            })?;
            if t.enabled {
                g.apply(&t)?;
            } else {
                println!("saved; `rcc gpu on` applies it");
            }
        }
        GpuCmd::On | GpuCmd::Off => {
            let on = matches!(cmd, GpuCmd::On);
            let t = Config::update_gpu(|t| t.enabled = on)?;
            g.apply(&t)?;
        }
    }
    let (s, t) = (g.status(), Config::load().gpu);
    let w = |v: Option<f64>| v.map_or("n/a".to_string(), |v| format!("{v:.0} W"));
    println!("{}", s.name);
    println!(
        "  power         : {} now, limit {} (default {}, at most {})",
        w(s.power_w),
        w(s.limit_w),
        w(s.default_limit_w),
        w(s.max_limit_w)
    );
    println!(
        "  clocks        : core {} MHz, memory {} MHz, {} °C, P{}",
        s.core_mhz.map_or("n/a".into(), |v| v.to_string()),
        s.mem_mhz.map_or("n/a".into(), |v| v.to_string()),
        s.temp_c.map_or("n/a".into(), |v| v.to_string()),
        s.pstate.map_or("?".into(), |v| v.to_string())
    );
    println!(
        "  offsets now   : core {:+} MHz, memory {:+} MHz",
        s.core_offset, s.mem_offset
    );
    println!(
        "  offsets saved : core {:+} MHz, memory {:+} MHz, {}",
        t.core_mhz,
        t.mem_mhz,
        if t.enabled { "on" } else { "off" }
    );
    Ok(())
}

pub(super) fn popups(state: Option<crate::OnOff>) -> CmdResult {
    if let Some(s) = state {
        ripple_hw::notify::set_popups(s.as_bool())
            .map_err(|e| format!("could not save the popup setting: {e} (run with sudo)"))?;
    }
    let on = ripple_hw::notify::popups_enabled();
    println!("popups: {}", if on { "on" } else { "off" });
    Ok(())
}
