use super::*;

/// `1873` / `0x751` → u16.
pub(super) fn parse_addr(s: &str) -> Result<u16, String> {
    let t = s.trim();
    let v = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u16::from_str_radix(h, 16).map_err(|e| format!("bad address '{s}': {e}"))?
    } else {
        t.parse::<u16>()
            .map_err(|e| format!("bad address '{s}': {e}"))?
    };
    Ok(v)
}

pub(super) fn ec_cmd(cli: &Cli, cmd: &EcCmd) -> CmdResult {
    match cmd {
        EcCmd::Read { addr } => {
            let a = parse_addr(addr)?;
            let mut ec = open_ec(cli)?;
            let v = ec.read(a)?;
            println!("{a} (0x{:03x}) = 0x{v:02x} ({v})", a);
            Ok(())
        }
        EcCmd::Dump { start, end } => {
            let (a, b) = (parse_addr(start)?, parse_addr(end)?);
            if a > b || b > 0xFFF {
                return Err("range must satisfy start <= end <= 0xFFF".into());
            }
            let mut ec = open_ec(cli)?;
            for addr in a..=b {
                println!("{addr} 0x{:02x}", ec.read(addr)?);
            }
            Ok(())
        }
        EcCmd::Write { addr, value, force } => {
            let a = parse_addr(addr)?;
            let v = if let Some(h) = value
                .trim()
                .strip_prefix("0x")
                .or_else(|| value.trim().strip_prefix("0X"))
            {
                u8::from_str_radix(h, 16).map_err(|e| format!("bad value '{value}': {e}"))?
            } else {
                value
                    .trim()
                    .parse::<u8>()
                    .map_err(|e| format!("bad value '{value}': {e}"))?
            };
            if !ripple_core::regs::is_known(a) && !*force {
                return Err(format!(
                    "address {a} (0x{a:03x}) is outside the known register map \
                     — re-run with --force if you mean it"
                ));
            }
            let mut ec = open_ec(cli)?;
            let old = ec.read(a)?; // read-before-write (safety rule 1)
            ec.write_verified(a, v)?;
            let back = ec.read(a)?;
            println!(
                "{a} (0x{a:03x}): 0x{old:02x} → 0x{v:02x} (readback 0x{back:02x}, {})",
                ec.name()
            );
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_addr;

    #[test]
    fn addresses_parse_in_decimal_and_hex() {
        assert_eq!(parse_addr("1873").unwrap(), 1873);
        assert_eq!(parse_addr(" 0x751 ").unwrap(), 0x751);
        assert_eq!(parse_addr("0X751").unwrap(), 0x751);
    }

    #[test]
    fn bad_addresses_are_errors() {
        for s in ["", "0x", "zz", "65536", "-1", "0x10000"] {
            assert!(parse_addr(s).is_err(), "{s}");
        }
    }
}
