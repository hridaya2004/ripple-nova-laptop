//! `rcc-gui` — Ripple Control Center GPUI app. Root only (EC access).
//!
//! Zed-style window: client-side decorations (own titlebar, no GNOME bar), tabs, status bar,
//! One Dark / One Light palettes, a user-selectable font (system monospace by default). All
//! hardware I/O runs on GPUI's background executor behind one mutex, so the render path
//! never blocks.

mod app;
mod autostart;
mod chart;
mod chrome;
mod drag;
mod hw;
mod launch;
mod remote;
mod settings;
mod slider;
mod tabs;
mod theme;
mod widgets;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    canvas, deferred, div, fill, img, point, prelude::*, px, quad, relative, rgb, rgba, size,
    AnyElement, App, BorderStyle, Bounds, Context, Corners, Div, Edges, ElementId, Entity,
    Focusable, Image, ImageFormat, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    PathBuilder, Pixels, QuitMode, SharedString, Stateful, Subscription, TitlebarOptions, Window,
    WindowBounds, WindowDecorations, WindowOptions,
};
use gpui_component::input::{Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_component::TitleBar;
use hw::{FanMode, Field, Hw, Snapshot, STOCK_PROFILES};
use ripple_core::modes::OperatingMode;
use ripple_hw::control::{self, Hsv, Profile};
use ripple_hw::notify::{ensure_tray, popups_enabled, toggle_label};
use settings::Settings;
use slider::*;
use theme::*;
use widgets::*;

pub(crate) use app::*;
pub(crate) use launch::*;

/// How often the window copies the latest snapshot, the poller reads the hardware, and the control
/// socket is looked at.
const UI_REFRESH: Duration = Duration::from_millis(500);
const HW_POLL: Duration = Duration::from_secs(1);
const REMOTE_POLL: Duration = Duration::from_millis(150);
/// A first click on Delete arms the button for this long.
const DELETE_ARM_TIME: Duration = Duration::from_secs(4);
/// Window size at start and the smallest it may be shrunk to, in pixels.
const WINDOW_SIZE: (f32, f32) = (860., 640.);
const WINDOW_MIN: (f32, f32) = (640., 460.);
/// Where a dropdown list opens below its button.
const POPUP_TOP: f32 = 36.;

/// Lock a mutex even if a panicking thread poisoned it: the data is plain status, still usable.
pub(crate) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// `rcc-gui [--tab profiles|fan|graphics|keyboard|battery|device|system|settings] [--open] [--light] [--size WxH]`:
/// where to start (handy for screenshots; `--light` forces the light theme for this run).
/// `rcc-gui --autostart on|off|status` installs/removes/shows the open-at-login entry and exits.
#[derive(Clone, Copy)]
pub(crate) struct Start {
    tab: Tab,
    open: bool,
    light: bool,
    size: Option<(f32, f32)>,
}

impl Start {
    /// A window opened later (by `show`): the defaults.
    fn plain() -> Self {
        Self {
            tab: Tab::Profiles,
            open: false,
            light: false,
            size: None,
        }
    }

    fn from_args() -> Self {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let tab = args
            .iter()
            .position(|a| a == "--tab")
            .and_then(|i| args.get(i + 1))
            .and_then(|n| Tab::named(n))
            .unwrap_or(Tab::Profiles);
        let size = args
            .iter()
            .position(|a| a == "--size")
            .and_then(|i| args.get(i + 1))
            .and_then(|v| {
                let (w, h) = v.split_once('x')?;
                Some((w.parse().ok()?, h.parse().ok()?))
            });
        Self {
            tab,
            open: args.iter().any(|a| a == "--open"),
            light: args.iter().any(|a| a == "--light"),
            size,
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `--show` / `--quit` talk to the running window as the desktop user, so they come before the root gate
    // (the launcher and the tray use them).
    if let Some(verb) = args.iter().find_map(|a| match a.as_str() {
        "--show" => Some("show"),
        "--quit" => Some("quit"),
        _ => None,
    }) {
        match remote::ask(verb) {
            Ok(()) => return,
            Err(e) => {
                eprintln!("Ripple Control Center is not running ({e})");
                std::process::exit(1);
            }
        }
    }
    if let Err(e) = ripple_hw::require_root(true) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
    if let Some(cmd) = args
        .iter()
        .position(|a| a == "--autostart")
        .and_then(|i| args.get(i + 1))
    {
        let layout = autostart::Layout::system();
        let res = match cmd.as_str() {
            "on" => enable_autostart(&layout, Settings::load().start_minimized),
            "off" => layout.disable(),
            "status" => Ok(()),
            other => {
                eprintln!("error: --autostart takes on|off|status, got '{other}'");
                std::process::exit(2);
            }
        };
        match res {
            Ok(()) => println!(
                "open at login: {}",
                if layout.is_enabled() { "on" } else { "off" }
            ),
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    // One window per machine: a second root GUI would follow the button twice and double every popup.
    // (The launcher checks this lock too, before it asks for anything.)
    let _instance = match single_instance() {
        Ok(lock) => lock,
        Err(()) => {
            eprintln!("Ripple Control Center is already running");
            return;
        }
    };
    // The tray icon belongs to the window's life: closing the window leaves the icon, the icon opens the window.
    // It runs in the user's session, so a root window starts it as that user (nothing happens if it runs).
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        ensure_tray(std::path::Path::new(&dir), &tray_binary());
    }
    let hw = Arc::new(Mutex::new(Hw::open()));
    let shared = Arc::new(Shared {
        hw,
        snap: Mutex::new(Snapshot::default()),
        status: Mutex::new(String::new()),
        turn: app::Turn::default(),
    });
    spawn_mode_button(shared.clone());
    // The control socket (after the instance lock, so a stale one is ours to replace).
    let commands = remote::listen()
        .map_err(|e| eprintln!("warning: control socket: {e}"))
        .ok();
    // The poller (also runs the auto-boost policy) lives as long as the process, window or not.
    let poller = shared.clone();
    std::thread::spawn(move || loop {
        let snap = lock(&poller.hw).poll();
        poller.publish(snap);
        std::thread::sleep(HW_POLL);
    });
    let start = Start::from_args();
    // Closing the last window ends the process: the popups live in the daemon, the tray icon in its own helper.
    let app = gpui_platform::application()
        .with_assets(gpui_kit_assets::Assets) // the components' icons; blank without it
        .with_quit_mode(QuitMode::LastWindowClosed);
    app.run(move |cx: &mut App| {
        gpui_component::init(cx);
        let opened = open_main_window(cx, shared.clone(), start);
        cx.spawn(async move |cx| {
            if !opened.await {
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
        // Whoever lives in the user's session (the tray, the launcher) can ask the window to come forward or close.
        if let Some(commands) = commands {
            let shared = shared.clone();
            cx.spawn(async move |cx| loop {
                while let Ok(cmd) = commands.try_recv() {
                    let shared = shared.clone();
                    // gpui 0.3 cancels foreground tasks when the app goes, so no liveness check is needed
                    cx.update(|cx| match cmd {
                        remote::Cmd::Quit => cx.quit(),
                        remote::Cmd::Show => show_window(cx, shared),
                    });
                }
                cx.background_executor().timer(REMOTE_POLL).await;
            })
            .detach();
        }
    });
}
