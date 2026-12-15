//! Process startup: the login entry, the single-instance lock, the mode-button follower, the window.

use crate::*;

/// Install the open-at-login entry for this binary.
pub(crate) fn enable_autostart(layout: &autostart::Layout, minimized: bool) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    layout.enable(&exe, &autostart_tray(), minimized)
}

/// Where an installed `rcc-tray` lives.
pub(crate) const TRAY_PATHS: [&str; 2] = ["/usr/local/bin/rcc-tray", "/usr/bin/rcc-tray"];

/// The tray the login entry starts: the installed one, else the one beside this binary (a build directory).
pub(crate) fn autostart_tray() -> std::path::PathBuf {
    TRAY_PATHS
        .map(std::path::PathBuf::from)
        .into_iter()
        .find(|p| p.exists())
        .unwrap_or_else(tray_binary)
}

/// Where `rcc-tray` lives: next to this binary (installed, or a build directory), else the usual places.
pub(crate) fn tray_binary() -> std::path::PathBuf {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("rcc-tray")));
    beside
        .into_iter()
        .chain(TRAY_PATHS.map(std::path::PathBuf::from))
        .find(|p| p.exists())
        .unwrap_or_else(|| TRAY_PATHS[0].into())
}

/// Held for as long as the app runs; `/run/ripple-nova-gui.lock` is also what the launcher looks at.
/// `Err` = another instance holds it. A lock file that cannot even be opened (not root: the smoke
/// tests) does not stop anything.
pub(crate) fn single_instance() -> Result<Option<std::fs::File>, ()> {
    let Ok(f) = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(ripple_hw::notify::GUI_LOCK)
    else {
        return Ok(None);
    };
    match f.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => Err(()),
        _ => Ok(Some(f)),
    }
}

/// Follow the hardware mode button (WMI event 176 = key 184): each press cycles the profile,
/// exactly what the stock Windows service does. Only one process may follow it: when the systemd
/// service already holds the lock, the app leaves the button to it.
pub(crate) fn spawn_mode_button(shared: Arc<Shared>) {
    std::thread::spawn(move || {
        let Some(_lock) = control::try_follow_lock() else {
            let mut hw = lock(&shared.hw);
            hw.button = true;
            hw.service = true;
            return;
        };
        let mut dev = match control::open_mode_key() {
            Ok(d) => d,
            Err(e) => {
                shared.say(format!("mode button: {e}"));
                return;
            }
        };
        lock(&shared.hw).button = true;
        loop {
            if let Err(e) = control::wait_mode_key(&mut dev) {
                shared.say(format!("mode button stopped: {e}"));
                break;
            }
            shared.say(lock(&shared.hw).cycle_profile());
        }
        lock(&shared.hw).button = false;
    });
}

/// Open the window; resolves to false (after saying why) when the display refuses it.
pub(crate) fn open_main_window(
    cx: &mut App,
    shared: Arc<Shared>,
    start: Start,
) -> gpui::Task<bool> {
    let (w, h) = start.size.unwrap_or(WINDOW_SIZE);
    let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Ripple Control Center".into()),
                ..TitleBar::title_bar_options()
            }),
            app_owns_titlebar_drag: true,
            window_decorations: Some(WindowDecorations::Client),
            window_min_size: Some(size(px(WINDOW_MIN.0), px(WINDOW_MIN.1))),
            app_id: Some("ripple-nova".into()),
            ..Default::default()
        },
        move |window, cx| {
            let ui = cx.new(|cx| Ui::new(shared, start, window, cx));
            if start.open {
                // --open: the field of the tab, so it can be tried (and screenshotted) in its editing state
                ui.update(cx, |ui, cx| match start.tab {
                    Tab::Settings => ui.font.update(cx, |s, cx| s.focus(window, cx)),
                    Tab::Keyboard => ui.hex.update(cx, |s, cx| s.focus(window, cx)),
                    _ => {}
                });
            }
            // the components' dialogs, popups and notifications are drawn by the Root
            cx.new(|cx| gpui_component::Root::new(ui, window, cx))
        },
    );
    cx.spawn(async move |_| {
        let opened = opened.await;
        if let Err(e) = &opened {
            eprintln!("error: could not open the window: {e}");
        }
        opened.is_ok()
    })
}

/// `show` (the tray click, the menu launcher): get a usable window in front of the user. Measured on native
/// Wayland: `activate_window` on a *minimized* window does nothing (GNOME only posts a "... is ready"
/// notice) and a client cannot un-minimize itself. So a window that is not the active one is replaced by a
/// fresh one. The new window opens first: gpui stops the whole event loop when the window count hits zero.
pub(crate) fn show_window(cx: &mut App, shared: Arc<Shared>) {
    let old = cx.windows();
    let active = old.iter().any(|w| {
        w.update(cx, |_, window, _| window.is_window_active())
            .unwrap_or(false)
    });
    if active {
        return;
    }
    let opened = open_main_window(cx, shared, Start::plain());
    cx.spawn(async move |cx| {
        if !opened.await {
            return; // keep the old one: it is better than none
        }
        cx.update(|cx| {
            for w in old {
                let _ = w.update(cx, |_, window, _| window.remove_window());
            }
            cx.activate(true);
        });
    })
    .detach();
}
