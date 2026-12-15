//! The window's state and how it draws and reacts: the `Ui` view and what it shares with the poller.

use crate::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Profiles,
    Fan,
    Graphics,
    Keyboard,
    Battery,
    Device,
    System,
    Settings,
}

impl Tab {
    /// In the order of the tab bar.
    pub(crate) const ALL: [Tab; 8] = [
        Tab::Profiles,
        Tab::Fan,
        Tab::Graphics,
        Tab::Keyboard,
        Tab::Battery,
        Tab::Device,
        Tab::System,
        Tab::Settings,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Tab::Profiles => "Profiles",
            Tab::Fan => "Fan",
            Tab::Graphics => "Graphics",
            Tab::Keyboard => "Keyboard",
            Tab::Battery => "Battery",
            Tab::Device => "Device",
            Tab::System => "System",
            Tab::Settings => "Settings",
        }
    }

    /// The tab a `--tab` argument names (its label, any case).
    pub(crate) fn named(name: &str) -> Option<Tab> {
        Tab::ALL
            .into_iter()
            .find(|t| t.label().eq_ignore_ascii_case(name))
    }
}

pub(crate) type Job = Box<dyn FnOnce(&mut Hw) -> Result<String, String> + Send>;
/// Builds the hardware job for a slider position.
pub(crate) type Pick = Rc<dyn Fn(usize) -> Job>;

/// The hardware and the latest snapshot. A background thread polls (this also runs the auto-boost policy)
/// and the window only reads `latest`.
pub(crate) struct Shared {
    pub(crate) hw: Arc<Mutex<Hw>>,
    pub(crate) snap: Mutex<Snapshot>,
    /// Last action / hardware-button result for the status bar. Kept out of `hw`: saying something
    /// must never wait for the EC.
    pub(crate) status: Mutex<String>,
    /// Hardware jobs run in the order they were clicked (a `Mutex` alone is not FIFO).
    pub(crate) turn: Turn,
}

/// A ticket queue: `take` on the UI thread in click order, `wait` in the background until it is that
/// ticket's turn, and the guard `wait` returns passes the turn on (also when the job panics).
#[derive(Default)]
pub(crate) struct Turn {
    next: std::sync::atomic::AtomicU64,
    serving: Mutex<u64>,
    changed: std::sync::Condvar,
}

pub(crate) struct TurnGuard<'a>(&'a Turn);

impl Turn {
    pub(crate) fn take(&self) -> u64 {
        self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn wait(&self, ticket: u64) -> TurnGuard<'_> {
        let mut serving = lock(&self.serving);
        while *serving != ticket {
            serving = self.changed.wait(serving).unwrap_or_else(|e| e.into_inner());
        }
        TurnGuard(self)
    }
}

impl Drop for TurnGuard<'_> {
    fn drop(&mut self) {
        *lock(&self.0.serving) += 1;
        self.0.changed.notify_all();
    }
}

impl Shared {
    pub(crate) fn say(&self, msg: impl Into<String>) {
        *lock(&self.status) = msg.into();
    }

    pub(crate) fn publish(&self, snap: Snapshot) {
        *lock(&self.snap) = snap;
    }

    pub(crate) fn latest(&self) -> Snapshot {
        lock(&self.snap).clone()
    }
}

pub(crate) struct Ui {
    pub(crate) shared: Arc<Shared>,
    pub(crate) snap: Snapshot,
    pub(crate) tab: Tab,
    pub(crate) settings: Settings,
    /// `--light`: light for this run only, never saved with the settings.
    pub(crate) force_light: bool,
    pub(crate) system_font: SharedString,
    pub(crate) fonts: Vec<String>,
    pub(crate) dropdown_open: bool,
    /// The profile whose Delete button was clicked once (a second click deletes it).
    pub(crate) confirm_delete: Option<usize>,
    /// Name of that profile when the button was armed (the index can shift under a CLI edit).
    confirm_name: String,
    /// The status-bar text last drawn (it lives outside the snapshot).
    seen_status: String,
    /// The two text fields: the keyboard colour as hex, and the font family.
    pub(crate) hex: Entity<InputState>,
    pub(crate) font: Entity<InputState>,
    /// Whether each is being edited; set at the top of every render, which has the window.
    pub(crate) hex_focused: bool,
    pub(crate) font_focused: bool,
    pub(crate) _subs: Vec<Subscription>,
    /// The app icon of the title bar, built once: `img` caches the rendering by the image's id.
    pub(crate) icon: Arc<Image>,
    /// Highlighted row of the font typeahead.
    pub(crate) font_sel: usize,
    /// Is the open-at-login entry installed?
    pub(crate) autostart: bool,
    /// Profile under the mouse in the dropdown, shown in the "what changes" panel.
    pub(crate) preview: Option<Profile>,
    pub(crate) sliders: Rc<RefCell<HashMap<&'static str, SliderReg>>>,
    /// The slider being dragged and its debounce state.
    pub(crate) slider: drag::SliderDrag,
}

impl Ui {
    pub(crate) fn new(
        shared: Arc<Shared>,
        start: Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let latest = shared.clone();
        // The hardware is polled by a background thread; this only mirrors the latest snapshot. Err =
        // the view is gone, stop.
        cx.spawn(async move |this, cx| loop {
            // the settings file is read off the UI thread; a redraw only when something shown changed
            let probe = latest.clone();
            let (snap, status, popups) = cx
                .background_executor()
                .spawn(async move { (probe.latest(), lock(&probe.status).clone(), popups_enabled()) })
                .await;
            if this
                .update(cx, |ui, cx| {
                    // the tray icon's menu and `rcc popups` change popups too; a stale copy would also be saved back
                    if ui.snap != snap || ui.seen_status != status || ui.settings.popups != popups {
                        ui.snap = snap;
                        ui.seen_status = status;
                        ui.settings.popups = popups;
                        cx.notify();
                    }
                })
                .is_err()
            {
                break;
            }
            cx.background_executor().timer(UI_REFRESH).await;
        })
        .detach();
        let settings = Settings::load();
        let system_font: SharedString = settings::system_mono().into();
        // what each field accepts while typing and pasting: hex characters up to `#rrggbb`; any printable family name
        let hex = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("#rrggbb")
                .validate(|s, _| {
                    s.len() <= 7 && s.chars().all(|c| c == '#' || c.is_ascii_hexdigit())
                })
        });
        let font = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(format!("System monospace ({system_font})"))
                .validate(|s, _| s.chars().count() <= 64 && !s.chars().any(char::is_control))
        });
        let subs = vec![
            cx.subscribe_in(&hex, window, |ui, _, e: &InputEvent, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    ui.apply_hex(window, cx);
                }
            }),
            cx.subscribe_in(&font, window, |ui, _, e: &InputEvent, window, cx| {
                match e {
                    InputEvent::Change => ui.font_sel = 0,
                    InputEvent::PressEnter { .. } => ui.apply_font(window, cx),
                    _ => {}
                }
                cx.notify();
            }),
        ];
        let mut ui = Self {
            snap: shared.latest(),
            shared,
            tab: start.tab,
            fonts: settings::installed_fonts(),
            settings,
            force_light: start.light,
            system_font,
            dropdown_open: start.open && start.tab == Tab::Profiles,
            confirm_delete: None,
            confirm_name: String::new(),
            seen_status: String::new(),
            hex,
            font,
            hex_focused: false,
            font_focused: false,
            _subs: subs,
            icon: Arc::new(Image::from_bytes(
                ImageFormat::Svg,
                include_bytes!("../../../dist/ripple-nova.svg").to_vec(),
            )),
            font_sel: 0,
            autostart: autostart::Layout::system().is_enabled(),
            preview: None,
            sliders: Rc::new(RefCell::new(HashMap::new())),
            slider: drag::SliderDrag::default(),
        };
        ui.apply_theme(cx);
        ui
    }

    /// Hand the palette and font to the components; call after either changes.
    pub(crate) fn apply_theme(&mut self, cx: &mut Context<Self>) {
        self.p().install(self.light(), self.family(), cx);
    }

    pub(crate) fn light(&self) -> bool {
        self.settings.light || self.force_light
    }

    pub(crate) fn p(&self) -> Palette {
        if self.light() {
            Palette::light()
        } else {
            Palette::dark()
        }
    }

    pub(crate) fn family(&self) -> SharedString {
        self.settings
            .font
            .clone()
            .map_or_else(|| self.system_font.clone(), Into::into)
    }

    /// Run a hardware action off the UI thread, then refresh the snapshot.
    pub(crate) fn act(
        &mut self,
        cx: &mut Context<Self>,
        job: impl FnOnce(&mut Hw) -> Result<String, String> + Send + 'static,
    ) {
        self.confirm_delete = None;
        self.dispatch(cx, job, |_| {});
    }

    /// `act` for a slider position: the thumb is held until the last such job has landed.
    pub(crate) fn act_slider(
        &mut self,
        cx: &mut Context<Self>,
        job: impl FnOnce(&mut Hw) -> Result<String, String> + Send + 'static,
    ) {
        self.slider.job_started();
        self.dispatch(cx, job, |ui| ui.slider.job_done());
    }

    fn dispatch(
        &mut self,
        cx: &mut Context<Self>,
        job: impl FnOnce(&mut Hw) -> Result<String, String> + Send + 'static,
        landed: fn(&mut Self),
    ) {
        let shared = self.shared.clone();
        let ticket = shared.turn.take();
        cx.spawn(async move |this, cx| {
            let snap = cx
                .background_executor()
                .spawn(async move {
                    let _turn = shared.turn.wait(ticket);
                    let mut hw = lock(&shared.hw);
                    shared.say(job(&mut hw).unwrap_or_else(|e| format!("error: {e}")));
                    hw.snapshot()
                })
                .await;
            this.update(cx, |ui, cx| {
                ui.set_snap(snap, cx);
                landed(ui);
            })
            .ok();
        })
        .detach();
    }

    /// The snapshot after a click: shown at once and published (popups) like the poller's.
    pub(crate) fn set_snap(&mut self, snap: Snapshot, cx: &mut Context<Self>) {
        self.shared.publish(snap.clone());
        self.snap = snap;
        cx.notify();
    }

    /// Delete on the second click within a few seconds; the first only arms the button.
    pub(crate) fn delete_clicked(&mut self, idx: usize, cx: &mut Context<Self>) {
        if self.confirm_delete == Some(idx) {
            let name = std::mem::take(&mut self.confirm_name);
            self.act(cx, move |hw| hw.delete_profile(idx, &name));
            return;
        }
        self.confirm_delete = Some(idx);
        self.confirm_name = self.snap.customs.get(idx).map_or_else(String::new, |c| c.name.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DELETE_ARM_TIME).await;
            this.update(cx, |ui, cx| {
                if ui.confirm_delete == Some(idx) {
                    ui.confirm_delete = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Switch the open-at-login entry; the result (or error) goes to the status bar. Installing copies
    /// the whole binary, so it runs off the UI thread.
    pub(crate) fn toggle_autostart(&mut self, cx: &mut Context<Self>) {
        let (shared, minimized) = (self.shared.clone(), self.settings.start_minimized);
        cx.spawn(async move |this, cx| {
            let on = cx
                .background_executor()
                .spawn(async move {
                    let layout = autostart::Layout::system();
                    let res = if layout.is_enabled() {
                        layout.disable().map(|()| "open at login: off".to_string())
                    } else {
                        enable_autostart(&layout, minimized).map(|()| "open at login: on".to_string())
                    };
                    shared.say(res.unwrap_or_else(|e| format!("error: open at login: {e}")));
                    layout.is_enabled()
                })
                .await;
            this.update(cx, |ui, cx| {
                ui.autostart = on;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// "Start minimized" (tray icon only at login): saved, and the login script is rewritten when
    /// open-at-login is on.
    pub(crate) fn toggle_start_minimized(&mut self, cx: &mut Context<Self>) {
        self.settings.start_minimized = !self.settings.start_minimized;
        let (shared, minimized) = (self.shared.clone(), self.settings.start_minimized);
        cx.background_executor()
            .spawn(async move {
                let layout = autostart::Layout::system();
                if layout.is_enabled() {
                    if let Err(e) = enable_autostart(&layout, minimized) {
                        shared.say(format!("error: open at login: {e}"));
                    }
                }
            })
            .detach();
        self.save_settings(cx);
    }

    /// Persist UI preferences; failures show up in the status bar.
    pub(crate) fn save_settings(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.settings.save() {
            self.shared
                .say(format!("error: could not save settings: {e}"));
        }
        self.apply_theme(cx);
        cx.notify();
    }

    // ---- text fields

    /// Say something in the status bar.
    pub(crate) fn say(&mut self, msg: impl Into<String>, cx: &mut Context<Self>) {
        self.shared.say(msg);
        cx.notify();
    }

    /// The text a field shows while it is not being edited.
    pub(crate) fn canonical(&self, which: InputId) -> String {
        match which {
            InputId::Hex => {
                let h = self.snap.hsv;
                format!("#{:06x}", hsv_hex(h.h, h.s, h.v))
            }
            InputId::Font => self.settings.font.clone().unwrap_or_default(),
        }
    }

    /// Enter in the colour field: the typed colour becomes the keyboard colour, as `rcc rgb color` does.
    pub(crate) fn apply_hex(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rgb8) = parse_hex(&self.hex.read(cx).value()) else {
            return self.say("error: colour must be #rrggbb (or #rgb)", cx);
        };
        let levels = control::kb_from_8bit(rgb8);
        // all-zero levels would be black, which is not a colour for the EC: that is what Off is for
        if levels == (0, 0, 0) {
            return self.say(
                "error: black is not a keyboard colour, use Effect > Off",
                cx,
            );
        }
        let hsv = Hsv::from_levels(levels);
        self.act(cx, move |hw| hw.set_keyboard(hsv));
        window.blur(cx);
    }

    /// What the font typeahead offers (`None` is the system default) and how many match in all.
    pub(crate) fn font_rows(&self, cx: &App) -> (Vec<Option<String>>, usize) {
        let typed = self.font.read(cx).value();
        if typed.trim().is_empty() {
            let rows = std::iter::once(None)
                .chain(self.fonts.iter().take(FONT_ROWS - 1).cloned().map(Some))
                .collect();
            return (rows, self.fonts.len());
        }
        let (hits, total) = settings::suggest(&self.fonts, &typed, FONT_ROWS);
        (
            hits.into_iter().map(|h| Some(h.to_string())).collect(),
            total,
        )
    }

    /// Enter in the font field: the highlighted row (the first by default).
    pub(crate) fn apply_font(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (rows, _) = self.font_rows(cx);
        match rows.get(self.font_sel.min(rows.len().saturating_sub(1))) {
            Some(row) => self.pick_font(row.clone(), window, cx),
            None => {
                let typed = self.font.read(cx).value();
                self.say(format!("error: no installed font matches '{typed}'"), cx)
            }
        }
    }

    pub(crate) fn pick_font(
        &mut self,
        font: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.font = font;
        self.save_settings(cx);
        window.blur(cx); // the field shows the saved family again
    }

    /// A single-line field. Up/Down (the typeahead's rows) and Esc are taken before the input moves its caret.
    pub(crate) fn text_field(&self, which: InputId, width: f32, cx: &mut Context<Self>) -> Div {
        let state = match which {
            InputId::Hex => &self.hex,
            InputId::Font => &self.font,
        };
        div()
            .w(px(width))
            .capture_key_down(cx.listener(move |_, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" {
                    window.blur(cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            // the input binds Up/Down to its own actions and consumes them: take them first
            .capture_action(cx.listener(move |ui, _: &MoveUp, _, cx| {
                if which == InputId::Font {
                    ui.font_sel = ui.font_sel.saturating_sub(1);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .capture_action(cx.listener(move |ui, _: &MoveDown, _, cx| {
                if which == InputId::Font {
                    let last = ui.font_rows(cx).0.len().saturating_sub(1);
                    ui.font_sel = (ui.font_sel + 1).min(last);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(Input::new(state))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum InputId {
    Hex,
    Font,
}

/// Rows the font typeahead shows at most.
pub(crate) const FONT_ROWS: usize = 8;

/// `#rrggbb` or `#rgb` (the `#` is optional) as 8-bit channels.
pub(crate) fn parse_hex(text: &str) -> Option<(u8, u8, u8)> {
    let t = text.trim().trim_start_matches('#');
    if !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let two = |i: usize| u8::from_str_radix(&t[i..i + 2], 16).ok();
    let one = |i: usize| u8::from_str_radix(&t[i..i + 1], 16).ok().map(|d| d * 17);
    match t.len() {
        6 => Some((two(0)?, two(2)?, two(4)?)),
        3 => Some((one(0)?, one(1)?, one(2)?)),
        _ => None,
    }
}

/// Display colour (0xRRGGBB) of an HSV choice, via the EC's own level maths.
pub(crate) fn hsv_hex(h: u16, sat: u8, v: u8) -> u32 {
    let (r, g, b) = Hsv { h, s: sat, v }.to_levels();
    let f = |l: u8| u32::from(l) * 255 / u32::from(control::KB_LEVEL_MAX);
    (f(r) << 16) | (f(g) << 8) | f(b)
}

impl Ui {
    /// A field that is not being edited shows the saved value (which the tray or the CLI may change).
    fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hex_focused = self.hex.focus_handle(cx).is_focused(window);
        self.font_focused = self.font.focus_handle(cx).is_focused(window);
        for (which, input, focused) in [
            (InputId::Hex, &self.hex, self.hex_focused),
            (InputId::Font, &self.font, self.font_focused),
        ] {
            let saved = self.canonical(which);
            if !focused && input.read(cx).value() != saved {
                input.update(cx, |s, cx| s.set_value(saved, window, cx));
            }
        }
    }
}

impl Render for Ui {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_inputs(window, cx);
        let p = self.p();
        // the tab bar hides Graphics without a GPU (and shows Profiles then): draw what it shows
        let tab = if self.tab == Tab::Graphics && self.snap.gpu.is_none() {
            Tab::Profiles
        } else {
            self.tab
        };
        let body = match tab {
            Tab::Profiles => self.profiles_tab(cx),
            Tab::Fan => self.fan_tab(cx),
            Tab::Keyboard => self.keyboard_tab(cx),
            Tab::Graphics => self.graphics_tab(cx),
            Tab::Battery => self.battery_tab(cx),
            Tab::Device => self.device_tab(cx),
            Tab::System => self.system_tab(cx),
            Tab::Settings => self.settings_tab(cx),
        };
        div()
            .id("window")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(p.bg))
            .text_color(rgb(p.fg))
            .font_family(self.family())
            .text_size(px(TEXT_BODY))
            // slider drags continue outside the slider, anywhere in the window
            .on_mouse_move(cx.listener(|ui, e: &MouseMoveEvent, _, cx| {
                if ui.slider.down {
                    if e.pressed_button == Some(MouseButton::Left) {
                        ui.slider_drag((f32::from(e.position.x), f32::from(e.position.y)), cx);
                    } else {
                        ui.slider_release(cx);
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|ui, _, _, cx| ui.slider_release(cx)),
            )
            .child(self.titlebar())
            .child(self.tab_bar(cx))
            .child(
                div()
                    .id("content")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .child(body),
            )
            .child(self.status_bar())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colours_parse_with_or_without_the_hash_and_in_short_form() {
        assert_eq!(parse_hex("#ff8800"), Some((255, 136, 0)));
        assert_eq!(parse_hex("ff8800"), Some((255, 136, 0)));
        assert_eq!(parse_hex("  #F80 "), Some((255, 136, 0)));
        assert_eq!(parse_hex("#12"), None);
        assert_eq!(parse_hex("#ff88000"), None);
        assert_eq!(parse_hex("#gg0000"), None);
        assert_eq!(parse_hex(""), None);
        assert_eq!(parse_hex("#"), None);
    }
}
