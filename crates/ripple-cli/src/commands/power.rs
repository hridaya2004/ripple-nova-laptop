use super::*;

pub(super) fn power(cli: &Cli, cmd: &PowerCmd) -> CmdResult {
    let mut ec = open_ec(cli)?;
    match cmd {
        PowerCmd::Get => {
            println!("PL1 = {} W", ec.read(addr::PL1_SETTING)?);
            println!("PL2 = {} W", ec.read(addr::PL2_SETTING)?);
            match ec.read(addr::PL4_SETTING) {
                Ok(w) => println!("PL4 = {w} W"),
                Err(_) => println!("PL4 = n/a"),
            }
            Ok(())
        }
        PowerCmd::Pl1 { watts } | PowerCmd::Pl2 { watts } => {
            let w = u8::try_from(*watts).map_err(|_| format!("{watts} W is out of range"))?;
            let (n, reg, other) = if matches!(cmd, PowerCmd::Pl1 { .. }) {
                (1, addr::PL1_SETTING, addr::PL2_SETTING)
            } else {
                (2, addr::PL2_SETTING, addr::PL1_SETTING)
            };
            let other = ec.read(other)?;
            let (pl1, pl2) = if n == 1 { (w, other) } else { (other, w) };
            // the EC's own PL4 (the ceiling when it will not say or reads 0 (unset)): PL2 may not pass it
            let pl4 = ec
                .read(addr::PL4_SETTING)
                .ok()
                .filter(|&w| w > 0)
                .unwrap_or(control::PL4_CEILING_W);
            Preset {
                pl1,
                pl2,
                pl4,
                ctgp: 0,
            }
            .validate()?; // 5..=ceiling, PL1 <= PL2 <= PL4
            ec.write_verified(reg, w)?;
            println!("PL{n} → {w} W (readback {} W)", ec.read(reg)?);
            Ok(())
        }
    }
}
