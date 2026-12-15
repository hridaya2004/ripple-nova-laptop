use super::*;

/// Backlight back on, at the level it had.
fn backlight_on(ec: &mut dyn EcAccess) -> CmdResult {
    control::keyboard_on(ec, Config::load().keyboard_level)?;
    println!("keyboard backlight on");
    Ok(())
}

/// Backlight off; the level it had is remembered.
fn backlight_off(ec: &mut dyn EcAccess) -> CmdResult {
    control::keyboard_off_remembered(ec)?;
    println!("keyboard backlight off");
    Ok(())
}

/// The EC, once it says this machine has an RGB keyboard.
fn open_keyboard_ec(cli: &Cli) -> Result<Box<dyn EcAccess>, String> {
    let mut ec = open_ec(cli)?;
    if !control::has_keyboard_rgb(ec.as_mut()) {
        return Err("the EC reports no RGB keyboard on this machine".into());
    }
    Ok(ec)
}

pub(super) fn rgb(cli: &Cli, cmd: &RgbCmd) -> CmdResult {
    match cmd {
        RgbCmd::State => {
            let oem = oem_dir(cli).ok_or("OEM package dir not found (use --oem-dir)")?;
            let reg = oem.join("RGBKeyboard.reg");
            if !reg.is_file() {
                return Err(format!("{} not found", reg.display()));
            }
            let state = RgbRegState::load(&reg)?;
            println!("globals:");
            for (k, v) in &state.globals {
                println!("  {k:24} = {v}");
            }
            for (zone, effects) in &state.zones {
                println!("zone {zone}:");
                for (name, v) in effects {
                    let e = match v {
                        ripple_core::rgb::ZoneValue::Effect(e) => e,
                        ripple_core::rgb::ZoneValue::Raw(_) => {
                            println!("  {name:24} (raw JSON, not an effect)");
                            continue;
                        }
                    };
                    let fx = ripple_core::rgb::Effect::from_id(e.save_effect)
                        .map(|f| f.name())
                        .unwrap_or("?");
                    let cols = e.save_layout_color.as_ref().map(|c| {
                        c.ColorBuffer
                            .iter()
                            .map(|b| format!("{:02x}{:02x}{:02x}", b.R, b.G, b.B))
                            .collect::<Vec<_>>()
                            .join(" ")
                    });
                    println!(
                        "  {name:24} effect={fx} speed={} dir={} colors={}",
                        e.save_speed,
                        e.save_direction,
                        cols.as_deref().unwrap_or("-")
                    );
                }
            }
            Ok(())
        }
        RgbCmd::Effects => {
            use ripple_core::rgb::Effect;
            const ALL: [Effect; 25] = [
                Effect::Single,
                Effect::Breathing,
                Effect::Wave,
                Effect::Reactive,
                Effect::Rainbow,
                Effect::Ripple,
                Effect::Raindrop,
                Effect::Neon,
                Effect::Marquee,
                Effect::Stack,
                Effect::Impact,
                Effect::Spark,
                Effect::Aurora,
                Effect::Music,
                Effect::UserMode,
                Effect::Gaming,
                Effect::Flash,
                Effect::Mix,
                Effect::RippleO,
                Effect::Alphabet,
                Effect::StarHitting,
                Effect::StarSpark,
                Effect::Thinking,
                Effect::Manual,
                Effect::BatteryPercent,
            ];
            for e in ALL.iter() {
                println!("{:>2}  {}", *e as u8, e.name());
            }
            Ok(())
        }
        RgbCmd::Color { color } => {
            let mut ec = open_keyboard_ec(cli)?;
            if color.eq_ignore_ascii_case("off") {
                return backlight_off(ec.as_mut());
            }
            let hsv = Hsv::from_levels(control::kb_from_8bit(parse_hex_color(color)?));
            control::keyboard_on(ec.as_mut(), Config::load().keyboard_level)?;
            set_keyboard(ec.as_mut(), hsv)
        }
        RgbCmd::Brightness { percent } => {
            let mut ec = open_keyboard_ec(cli)?;
            if *percent > 100 {
                return Err("brightness is 0..=100 (percent)".into());
            }
            let base = match Config::load().keyboard {
                Some(h) => h,
                None => Hsv::from_levels(control::keyboard_rgb(ec.as_mut())?),
            };
            set_keyboard(
                ec.as_mut(),
                Hsv {
                    v: *percent,
                    ..base
                },
            )
        }
        RgbCmd::Backlight { state } => {
            let mut ec = open_keyboard_ec(cli)?;
            if state.as_bool() {
                backlight_on(ec.as_mut())
            } else {
                backlight_off(ec.as_mut())
            }
        }
        RgbCmd::Rainbow { state } => {
            let mut ec = open_keyboard_ec(cli)?;
            control::keyboard_on(ec.as_mut(), Config::load().keyboard_level)?;
            control::set_keyboard_rainbow(ec.as_mut(), state.as_bool())?;
            println!(
                "keyboard: {}",
                if state.as_bool() { "rainbow" } else { "colour" }
            );
            Ok(())
        }
        RgbCmd::Lightbar { color } => {
            let u = uniwill()?;
            if open_ec(cli).is_ok_and(|mut ec| !control::has_lightbar(ec.as_mut())) {
                eprintln!("note: the EC reports no lightbar on this machine (the kernel exposes the LED anyway), so nothing will light up");
            }
            if color.eq_ignore_ascii_case("off") {
                u.set_lightbar(None)?;
                println!("lightbar off (brightness 0)");
            } else {
                let rgb = if color.eq_ignore_ascii_case("on") {
                    (255, 255, 255)
                } else {
                    parse_hex_color(color)?
                };
                u.set_lightbar(Some(rgb))?;
                let (r, g, b, bri) = u.lightbar()?;
                println!("lightbar → #{r:02x}{g:02x}{b:02x} (brightness {bri})");
            }
            Ok(())
        }
    }
}

/// Apply a keyboard colour and remember it (the EC cannot hold hue and brightness separately).
pub(super) fn set_keyboard(ec: &mut dyn EcAccess, hsv: Hsv) -> CmdResult {
    control::set_keyboard_remembered(ec, hsv)?;
    let l = hsv.to_levels();
    println!(
        "keyboard colour → hue {} sat {} % brightness {} % (EC levels {},{},{} of {})",
        hsv.h,
        hsv.s,
        hsv.v,
        l.0,
        l.1,
        l.2,
        control::KB_LEVEL_MAX
    );
    Ok(())
}

/// `ff8800` / `#ff8800` → (r, g, b) with a clap-friendly error message.
pub(super) fn parse_hex_color(color: &str) -> Result<(u8, u8, u8), String> {
    let hex = color.trim_start_matches('#');
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!(
            "expected 6 hex digits (e.g. ff8800) or 'off', got '{color}'"
        ));
    }
    Ok((
        u8::from_str_radix(&hex[0..2], 16).unwrap(),
        u8::from_str_radix(&hex[2..4], 16).unwrap(),
        u8::from_str_radix(&hex[4..6], 16).unwrap(),
    ))
}
