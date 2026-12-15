use super::*;

/// The profile a `rcc fan custom` command means: `--profile` (a stock mode or one of yours), else what is
/// running now, else Gaming.
pub(super) fn fan_profile(
    cli: &Cli,
    cfg: &Config,
    name: &Option<String>,
) -> Result<Profile, String> {
    if let Some(n) = name {
        return resolve_profile(cfg, n);
    }
    let running = open_ec(cli).ok().and_then(|mut ec| {
        let stock = control::stock(Some(ec.as_mut()));
        control::running(ec.as_mut(), &stock, &cfg.profiles)
            .ok()
            .flatten()
    });
    Ok(running.unwrap_or(Profile::Stock(OperatingMode::Gaming)))
}

/// A stock name (or its Windows-app alias) first, else one of the user's profiles.
fn resolve_profile(cfg: &Config, name: &str) -> Result<Profile, String> {
    use clap::ValueEnum;
    Ok(match ModeChoice::from_str(name, true) {
        Ok(m) => Profile::Stock(m.into()),
        Err(_) => Profile::Custom(find_profile(cfg, name)?),
    })
}

pub(super) fn find_profile(cfg: &Config, name: &str) -> Result<usize, String> {
    cfg.profiles
        .iter()
        .position(|p| p.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| {
            let names: Vec<_> = cfg.profiles.iter().map(|p| p.name.as_str()).collect();
            format!(
                "no profile named '{name}' (yours: {})",
                if names.is_empty() {
                    "none".into()
                } else {
                    names.join(", ")
                }
            )
        })
}

/// Apply a profile; prints what was written.
pub(super) fn apply_profile(
    ec: &mut dyn EcAccess,
    stock: &[Preset; 3],
    cfg: &Config,
    p: Profile,
) -> CmdResult {
    let sysfs = uniwill().ok();
    let (pr, pl4_refused) = control::switch_profile(ec, sysfs.as_ref(), stock, &cfg.profiles, p)?;
    println!(
        "mode → {} (PL1 {} W, PL2 {} W, PL4 {} W, GPU cTGP +{} W)",
        cfg.profile_label(p),
        pr.pl1,
        pr.pl2,
        pr.pl4,
        pr.ctgp
    );
    if let Some(why) = pl4_refused {
        eprintln!("warning: PL4 was not applied ({why}); PL1 and PL2 were");
    }
    if sysfs.is_none() && pr.ctgp > 0 {
        println!("note: uniwill kernel driver not available, GPU cTGP not applied");
    }
    Ok(())
}

pub(super) fn limits(pr: &Preset) -> String {
    format!(
        "PL1 {} W, PL2 {} W, PL4 {} W, cTGP +{} W",
        pr.pl1, pr.pl2, pr.pl4, pr.ctgp
    )
}

pub(super) fn mode(cli: &Cli, cmd: &ModeCmd) -> CmdResult {
    use clap::ValueEnum;
    let mut ec = open_ec(cli)?;
    let stock = control::stock(Some(ec.as_mut()));
    let cfg = Config::load();
    match cmd {
        ModeCmd::Get => {
            // PL4 is best effort everywhere else too (an EC may refuse it)
            let (pl1, pl2) = control::pl_setting(ec.as_mut())?;
            let pl4 = ec
                .read(addr::PL4_SETTING)
                .map_or("n/a".to_string(), |w| format!("{w} W"));
            match control::running(ec.as_mut(), &stock, &cfg.profiles)? {
                Some(p) => println!(
                    "mode: {} (PL1 {pl1} W, PL2 {pl2} W, PL4 {pl4})",
                    cfg.profile_label(p)
                ),
                None => println!("mode: unknown (PL1 {pl1} W, PL2 {pl2} W matches no profile)"),
            }
            Ok(())
        }
        ModeCmd::Set { mode } => {
            // a stock name (or its Windows-app alias) first, else one of the user's profiles
            apply_profile(ec.as_mut(), &stock, &cfg, resolve_profile(&cfg, mode)?)
        }
        ModeCmd::Next => {
            let cur = control::running(ec.as_mut(), &stock, &cfg.profiles)?;
            apply_profile(ec.as_mut(), &stock, &cfg, Profile::after_button(cur))
        }
        ModeCmd::List => {
            println!("stock (read-only):");
            for (m, pr) in control::STOCK_MODES.into_iter().zip(&stock) {
                println!("  {:<10} {}", m.as_str(), limits(pr));
            }
            println!("yours:");
            if cfg.profiles.is_empty() {
                println!("  none (make one with `rcc mode custom <name> <pl1> <pl2>`)");
            }
            for c in &cfg.profiles {
                println!(
                    "  {:<10} {} (from {})",
                    c.name,
                    limits(&c.preset),
                    c.base.as_str()
                );
            }
            Ok(())
        }
        ModeCmd::Custom {
            name,
            pl1,
            pl2,
            pl4,
            ctgp,
            base,
        } => {
            let name = name.trim();
            if name.is_empty() || ModeChoice::from_str(name, true).is_ok() {
                return Err(format!(
                    "'{name}' cannot be a profile name (empty, or a stock mode)"
                ));
            }
            let pr = Preset {
                pl1: *pl1,
                pl2: *pl2,
                pl4: *pl4,
                ctgp: *ctgp,
            };
            pr.validate()?;
            Config::update(|cfg| {
                match find_profile(cfg, name) {
                    Ok(i) => cfg.profiles[i].preset = pr,
                    Err(_) => cfg.profiles.push(control::CustomProfile {
                        name: name.to_string(),
                        base: (*base).into(),
                        preset: pr,
                    }),
                }
                Ok(())
            })?;
            println!(
                "profile '{name}' saved: {} (apply with `rcc mode set \"{name}\"`)",
                limits(&pr)
            );
            Ok(())
        }
        ModeCmd::ResetCustom { name } => {
            let (name, base) = Config::update(|cfg| {
                let i = find_profile(cfg, name)?;
                let base = cfg.profiles[i].base;
                cfg.profiles[i].preset = stock[base as usize];
                Ok((cfg.profiles[i].name.clone(), base))
            })?;
            println!(
                "profile '{name}' back to {}: {} (apply with `rcc mode set \"{name}\"`)",
                base.as_str(),
                limits(&stock[base as usize]),
            );
            Ok(())
        }
        ModeCmd::Delete { name } => {
            let gone = Config::update(|cfg| {
                let i = find_profile(cfg, name)?;
                Ok(cfg
                    .remove_profile(i)
                    .expect("find_profile returned a valid index"))
            })?;
            println!("profile '{}' deleted", gone.name);
            Ok(())
        }
    }
}
