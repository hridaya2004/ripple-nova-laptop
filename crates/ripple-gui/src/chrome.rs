//! The window's frame: title bar, tab bar, status bar.

use crate::*;
use gpui_component::{
    tab::{Tab as TabItem, TabBar},
    TitleBar,
};

impl Ui {
    /// The title bar component moves the window, zooms on a double click and draws the window buttons the
    /// desktop's layout asks for; only the app's own content goes in.
    pub(crate) fn titlebar(&self) -> impl IntoElement {
        let p = self.p();
        let model = if self.snap.model.is_empty() {
            "detecting…".to_string()
        } else {
            self.snap.model.clone()
        };
        TitleBar::new().child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(img(self.icon.clone()).size(px(18.)))
                .child("Ripple Control Center")
                .child(div().text_color(rgb(p.muted)).child(model)),
        )
    }

    pub(crate) fn tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        // Graphics only with NVIDIA's driver: nouveau has nothing to show or set
        let tabs: Vec<Tab> = Tab::ALL
            .into_iter()
            .filter(|t| *t != Tab::Graphics || self.snap.gpu.is_some())
            .collect();
        let selected = tabs.iter().position(|t| *t == self.tab).unwrap_or(0);
        let labels: Vec<TabItem> = tabs
            .iter()
            .map(|t| TabItem::new().label(t.label()).flex_1()) // equal widths, filling the bar
            .collect();
        TabBar::new("tabs")
            .underline()
            .flex_none()
            .prefix(div().w(px(8.)))
            .last_empty_space(div().w(px(8.)))
            .selected_index(selected)
            .on_click(cx.listener(move |ui, i: &usize, window, cx| {
                ui.tab = tabs[*i];
                ui.dropdown_open = false;
                ui.confirm_delete = None;
                window.blur(cx); // ends any text editing
                cx.notify();
            }))
            .children(labels)
    }

    pub(crate) fn status_bar(&self) -> impl IntoElement {
        let p = self.p();
        let s = &self.snap;
        let mut left = format!("backend {}", s.backend);
        if cfg!(debug_assertions) && !s.debug.is_empty() {
            left = format!("{left} · debug: {}", s.debug);
        }
        let (dot, label) = match (s.button, s.service) {
            (true, true) => ("●", "mode button (service)"),
            (true, false) => ("●", "mode button"),
            _ => ("○", "mode button off"),
        };
        div()
            .h(px(24.))
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .bg(rgb(p.title))
            .border_t_1()
            .border_color(rgb(p.border))
            .text_size(px(TEXT_NOTE))
            .text_color(rgb(p.muted))
            .child(div().truncate().child(left))
            .child(
                div()
                    .truncate()
                    .child(crate::lock(&self.shared.status).clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(rgb(if s.button { p.green } else { p.muted }))
                    .child(format!("{dot} {label}")),
            )
    }
}
