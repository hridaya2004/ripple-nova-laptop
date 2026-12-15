//! Command implementations.

use std::path::PathBuf;

use ripple_core::fan::{list_profiles, FanTable};
use ripple_core::modes::OperatingMode;
use ripple_core::regs::{addr, duty_from_ec};
use ripple_core::rgb::RgbRegState;
use ripple_hw::control::{self, Config, Hsv, Preset, Profile};
use ripple_hw::{EcAccess, HwError, HwResult};

use crate::{
    Backend, BatteryCmd, Cli, CurveCmd, CustomFanCmd, EcCmd, FanCmd, GpuCmd, ModeChoice, ModeCmd,
    PowerCmd, ProfileChoice, RgbCmd, SystemCmd,
};

pub type CmdResult = Result<(), String>;

pub fn run(cli: &Cli) -> CmdResult {
    match &cli.command {
        crate::Command::Doctor => doctor(cli),
        crate::Command::Status => status(cli),
        crate::Command::Monitor { interval } => monitor(cli, *interval),
        crate::Command::Mode { cmd } => mode(cli, cmd),
        crate::Command::Watch => watch(cli),
        crate::Command::Fan { cmd } => fan(cli, cmd),
        crate::Command::Power { cmd } => power(cli, cmd),
        crate::Command::Rgb { cmd } => rgb(cli, cmd),
        crate::Command::Battery { cmd } => battery(cmd),
        crate::Command::System { cmd } => system(cmd),
        crate::Command::Touchpad { state } => touchpad(*state),
        crate::Command::Popups { state } => popups(*state),
        crate::Command::Gpu { cmd } => gpu(cmd.as_ref().unwrap_or(&crate::GpuCmd::Show)),
        crate::Command::Ec { cmd } => ec_cmd(cli, cmd),
    }
}

fn open_ec(cli: &Cli) -> Result<Box<dyn EcAccess>, String> {
    match cli.backend {
        Backend::Acpi => Ok(Box::new(
            ripple_hw::linux::AcpiCallEc::probe().map_err(err)?,
        )),
        Backend::Wmi => Ok(Box::new(ripple_hw::linux::WmiEc::probe().map_err(err)?)),
        Backend::Auto => ripple_hw::linux::open_auto().map_err(err),
    }
}

/// The kernel `uniwill-laptop` sysfs interface (sensors/lightbar/charge/attrs).
/// Independent of the EC backend.
fn uniwill() -> Result<ripple_hw::linux::SysfsEc, String> {
    ripple_hw::linux::SysfsEc::probe().map_err(err)
}

fn err(e: HwError) -> String {
    e.to_string()
}

/// Locate the OEM package root (UserFanTables/ + RGBKeyboard.reg).
fn oem_dir(cli: &Cli) -> Option<PathBuf> {
    if let Some(d) = &cli.oem_dir {
        return Some(d.clone());
    }
    let candidates = [
        Some(PathBuf::from("ControlCenter_4.9.47.13")),
        // when running from target/debug
        Some(PathBuf::from("../../ControlCenter_4.9.47.13")),
        Some(PathBuf::from("../../../ControlCenter_4.9.47.13")),
    ];
    candidates
        .into_iter()
        .flatten()
        .find(|p| p.join("UserFanTables").is_dir() || p.join("RGBKeyboard.reg").is_file())
}

fn dmi_product() -> Option<String> {
    std::fs::read_to_string("/sys/class/dmi/id/product_name")
        .ok()
        .map(|s| s.trim().to_string())
}

fn detected_model(cli: &Cli) -> ripple_core::model::Model {
    let mut ec = open_ec(cli).ok();
    ripple_hw::linux::detect_model(ec.as_deref_mut())
}

fn model_dir(cli: &Cli, explicit: Option<String>) -> Result<PathBuf, String> {
    let oem = oem_dir(cli).ok_or("OEM package dir not found (use --oem-dir)")?;
    let model = match explicit {
        Some(m) => m,
        None => {
            let m = detected_model(cli);
            m.name
                .ok_or_else(|| format!("model not recognised ({m}) — pass --model <PH4ARxx|...>"))?
                .to_string()
        }
    };
    let dir = oem.join("UserFanTables").join(&model);
    if !dir.is_dir() {
        return Err(format!(
            "no OEM fan tables for model '{model}' at {}",
            dir.display()
        ));
    }
    Ok(dir)
}

mod daemon;
mod doctor;
mod ec;
mod fan;
mod hardware;
mod mode;
mod power;
mod rgb;
mod status;
mod system;

use daemon::watch;
use doctor::doctor;
use ec::ec_cmd;
use fan::fan;
use hardware::{gpu, popups, touchpad};
use mode::mode;
use power::power;
use rgb::rgb;
use status::{monitor, status};
use system::{battery, system};
