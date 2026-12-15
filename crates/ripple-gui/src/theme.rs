//! Colours and the type scale, and their hand-over to GPUI Kit's theme.

use gpui::{rgb, Hsla, SharedString};
use gpui_component::{Theme, ThemeMode};

/// The type scale: body text, secondary notes, captions (axis ticks, column headers). Nothing is bold;
/// the hierarchy is size, colour and case.
pub(crate) const TEXT_BODY: f32 = 13.;

pub(crate) const TEXT_NOTE: f32 = 12.;

pub(crate) const TEXT_CAPTION: f32 = 11.;

/// Zed's One Dark / One Light, reduced to what this UI uses.
#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub(crate) title: u32,
    pub(crate) bg: u32,
    pub(crate) panel: u32,
    pub(crate) popup: u32,
    pub(crate) border: u32,
    pub(crate) hover: u32,
    pub(crate) fg: u32,
    pub(crate) muted: u32,
    pub(crate) accent: u32,
    pub(crate) accent_bg: u32,
    pub(crate) green: u32,
    pub(crate) red: u32,
    pub(crate) yellow: u32,
    pub(crate) err_bg: u32,
}

impl Palette {
    pub(crate) fn dark() -> Self {
        Self {
            title: 0x3b414d,
            bg: 0x282c34,
            panel: 0x2f343e,
            popup: 0x21252b,
            border: 0x464b57,
            hover: 0x363c46,
            fg: 0xdce0e5,
            muted: 0xa9afbc,
            accent: 0x74ade8,
            accent_bg: 0x2c3a4f,
            green: 0xa1c181,
            red: 0xd07277,
            yellow: 0xdec184,
            err_bg: 0x4a2c30,
        }
    }

    pub(crate) fn light() -> Self {
        Self {
            title: 0xdcdcdd,
            bg: 0xfafafa,
            panel: 0xebebec,
            popup: 0xffffff,
            border: 0xc9c9ca,
            hover: 0xdfdfe0,
            fg: 0x242529,
            muted: 0x58585a,
            accent: 0x3b5bdb,
            accent_bg: 0xdfe5fb,
            green: 0x4f8a3d,
            red: 0xd36151,
            yellow: 0x946a00,
            err_bg: 0xf6dcd8,
        }
    }
}

impl Palette {
    /// Make the GPUI Kit components (buttons, switches, inputs, lists) draw with this palette and font.
    /// The palette stays the one source of colour: the components only ever see it through here.
    pub(crate) fn install(self, light: bool, font: SharedString, cx: &mut gpui::App) {
        let c = |v: u32| -> Hsla { rgb(v).into() };
        let mode = if light {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        };
        // `change` loads the mode's stock colours, which `update` would otherwise overwrite: two steps
        Theme::change(mode, None, cx);
        Theme::update(cx, |t| {
            t.font_family = font;
            t.font_size = gpui::px(TEXT_BODY);
            t.radius = gpui::px(6.);
            t.shadow = false;
            let k = &mut t.colors;
            (k.background, k.foreground, k.border, k.input) =
                (c(self.bg), c(self.fg), c(self.border), c(self.border));
            (k.muted, k.muted_foreground) = (c(self.panel), c(self.muted));
            (k.popover, k.popover_foreground) = (c(self.popup), c(self.fg));
            (k.accent, k.accent_foreground) = (c(self.accent_bg), c(self.accent));
            (k.primary, k.primary_foreground, k.ring, k.caret) =
                (c(self.accent), c(self.bg), c(self.accent), c(self.accent));
            (k.primary_hover, k.primary_active) = (c(self.accent), c(self.accent));
            (
                k.secondary,
                k.secondary_hover,
                k.secondary_active,
                k.secondary_foreground,
            ) = (c(self.panel), c(self.hover), c(self.hover), c(self.fg));
            (
                k.button,
                k.button_hover,
                k.button_active,
                k.button_foreground,
            ) = (c(self.panel), c(self.hover), c(self.accent_bg), c(self.fg)); // active = the chosen one
            (k.list, k.list_hover, k.list_active) = (c(self.popup), c(self.hover), c(self.hover));
            // a light knob reads on both the accent track (on) and the grey one (off), in either theme
            (k.selection, k.switch, k.switch_thumb) =
                (c(self.accent_bg), c(self.border), c(0xffffff));
            (k.title_bar, k.title_bar_border) = (c(self.title), c(self.border));
            (k.tab_bar, k.tab_bar_segmented, k.tab_active) = (c(self.bg), c(self.bg), c(self.bg));
            (k.tab_foreground, k.tab_active_foreground) = (c(self.muted), c(self.fg));
            (k.danger, k.danger_foreground) = (c(self.red), c(self.bg));
            (k.success, k.warning) = (c(self.green), c(self.yellow));
            (k.scrollbar_thumb, k.scrollbar_thumb_hover) = (c(self.border), c(self.muted));
        });
    }
}
