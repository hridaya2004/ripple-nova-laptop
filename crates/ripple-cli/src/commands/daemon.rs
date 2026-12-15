use super::mode::apply_profile;
use super::*;

/// Foreground loop: the Linux stand-in for the stock service's mode-button handling.
pub(super) fn watch(cli: &Cli) -> CmdResult {
    let mut ec = open_ec(cli)?;
    let stock = control::stock(Some(ec.as_mut()));
    let cfg = Config::load();
    // First find out which profile the EC is running (right after boot its limits are unset, only
    // the lights know), write its limits and put the lights on it: this has to come before the fan
    // engine can set its manual bit, which hides the mode from `current`.
    match control::adopt(ec.as_mut(), uniwill().ok().as_ref(), &stock, &cfg.profiles)? {
        Some(p) => println!("profile: {}", cfg.profile_label(p)),
        None => println!("profile: unknown (limits and lights match no profile)"),
    }
    // The custom fan profile (when switched on) runs inside this daemon, independent of the button
    // lock below: it must not wait for a GUI that holds it.
    static NEVER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    // It only returns after a panic. Then the daemon must go down too (it has handed the fans back):
    // systemd restarts it and `ExecStopPost` releases the fans once more.
    std::thread::spawn(|| {
        control::fan_loop(&NEVER);
        eprintln!("fan engine stopped, exiting");
        std::process::exit(1);
    });
    // before the popup loop looks, so the restored USB powershare is not announced at every boot
    control::restore_powershare();
    // Popups for profile / fan boost / toggle changes, whoever makes them: the daemon is always there.
    std::thread::spawn(|| control::popup_loop(&NEVER));
    // keeps the touchpad on or off as the user chose (an "off" does not survive a reboot by itself)
    std::thread::spawn(|| control::touchpad_loop(&NEVER));
    // puts the NVIDIA GPU's clock offsets back after a driver reload (does nothing without the driver)
    std::thread::spawn(|| control::gpu_loop(&NEVER));
    // the touchpad's corner double tap (keys from the internal keyboard) switches the touchpad off and on
    std::thread::spawn(|| control::touchpad_key_loop(&NEVER));
    let retry = std::time::Duration::from_secs(10);
    let mut key = open_waiting(control::open_mode_key, retry);
    let _lock = match control::try_follow_lock() {
        Some(l) => l,
        None => {
            eprintln!("another process (the GUI?) follows the button, waiting for it to exit");
            control::wait_follow_lock().ok_or("could not take the button lock")?
        }
    };
    println!("watching the mode button (Ctrl+C to stop)");
    loop {
        if let Err(e) = control::wait_mode_key(&mut key) {
            eprintln!("mode button: {e}"); // the device went away (driver unloaded): wait for it again
            key = open_waiting(control::open_mode_key, retry);
            continue;
        }
        // read again: profiles made in the window or with `rcc mode custom` since the last press count
        let cfg = Config::load();
        let pressed = control::running(ec.as_mut(), &stock, &cfg.profiles)
            .map_err(|e| e.to_string())
            .and_then(|cur| apply_profile(ec.as_mut(), &stock, &cfg, Profile::after_button(cur)));
        if let Err(e) = pressed {
            eprintln!("error: {e}"); // keep watching, a failed press must not kill the daemon
        }
    }
}

/// `open`, again and again until it works. The mode button's device exists only while the kernel
/// driver is loaded (it may come after the daemon starts, say after a rebuild for a new kernel), and
/// the fan, popup and touchpad threads must not die with a missing device.
pub(super) fn open_waiting<T>(
    mut open: impl FnMut() -> HwResult<T>,
    pause: std::time::Duration,
) -> T {
    let mut said = false;
    loop {
        match open() {
            Ok(v) => return v,
            Err(e) => {
                if !said {
                    eprintln!("mode button: {e}; trying again every {} s", pause.as_secs());
                    said = true;
                }
                std::thread::sleep(pause);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_that_appears_late_is_waited_for() {
        let mut tries = 0;
        let got = open_waiting(
            || {
                tries += 1;
                if tries < 3 {
                    Err(HwError::Unavailable("not there yet".into()))
                } else {
                    Ok(tries)
                }
            },
            std::time::Duration::ZERO,
        );
        assert_eq!(got, 3);
    }
}
