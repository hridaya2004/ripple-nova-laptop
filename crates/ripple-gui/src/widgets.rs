//! Small building blocks: button, switch, section, row, note.

use crate::*;
use gpui_component::{button::Button, switch::Switch, Selectable as _};

/// A push button; `active` paints the selected look (the chosen mode, theme or charge profile).
pub(crate) fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
) -> Button {
    Button::new(id)
        .text_size(px(TEXT_BODY))
        .px_3()
        .label(label)
        .selected(active)
        .aria_selected(active)
}

/// On/off switch.
pub(crate) fn switch(id: impl Into<ElementId>, on: bool) -> Switch {
    Switch::new(id).checked(on)
}

/// A group of settings: a soft card (no outline, the colour sets it off) under a small heading.
pub(crate) fn section(p: Palette, title: &str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_lg()
        .bg(rgb(p.panel))
        .child(
            div()
                .text_size(px(TEXT_CAPTION))
                .text_color(rgb(p.muted))
                .child(title.to_uppercase()),
        )
}

/// Text on the left, a control on the right, in one row. The text takes what is left and wraps (`min_w(0)`
/// lets a flex item shrink below the width of its text), the control keeps its size: a long description can
/// never push a switch out of its card. Every such row goes through here; a test refuses a hand-made one.
pub(crate) fn spread(left: impl IntoElement, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap_4()
        .child(div().flex_1().min_w(px(0.)).child(left))
        .child(div().flex_none().child(control))
}

/// A label and its value. The label keeps its size; a long value wraps at the right instead of running off.
pub(crate) fn row(
    p: Palette,
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
) -> Div {
    div()
        .flex()
        .gap_4()
        .child(div().flex_none().child(label.into()))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_right()
                .text_color(rgb(p.muted))
                .child(value.into()),
        )
}

pub(crate) fn note(p: Palette, text: impl Into<SharedString>) -> Div {
    div()
        .text_color(rgb(p.muted))
        .text_size(px(TEXT_NOTE))
        .child(text.into())
}

/// One line of the "what changes" panel: `PL1  35 W → 55 W` (or unchanged).
pub(crate) fn change(p: Palette, label: &str, from: Option<u8>, to: u8, prefix: &str) -> Div {
    let value = match from {
        Some(f) if f == to => format!("{prefix}{f} W"),
        Some(f) => format!("{prefix}{f} W → {prefix}{to} W"),
        None => format!("{prefix}{to} W"),
    };
    let mut r = row(p, label.to_string(), value);
    if matches!(from, Some(f) if f != to) {
        r = r.text_color(rgb(p.yellow));
    }
    r
}

#[cfg(test)]
mod tests {
    /// A text-left, control-right row made by hand with `justify_between` lets a long description push the
    /// control out of its card (it happened to the "Open at login" switch). Use `spread` or `row`.
    #[test]
    fn tabs_never_lay_out_text_and_control_by_hand() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tabs");
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let n = std::fs::read_to_string(e.path())
                .unwrap()
                .matches(".justify_between()")
                .count();
            // profiles.rs has one: the dropdown's trigger, a box of fixed width
            let allowed = usize::from(name == "profiles.rs");
            assert_eq!(
                n, allowed,
                "{name}: lay a text-and-control row out with widgets::spread, not by hand"
            );
        }
    }
}
