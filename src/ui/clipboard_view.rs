//! The clipboard history tab: entry cards and their slide-in actions.
use super::*;
use iced::widget::{column, row};

impl App {
    pub(super) fn clipboard_view(&self) -> Element<'_, Message> {
        if !self.cfg.clipboard_enabled {
            return centered(t("Der Zwischenablage-Verlauf ist ausgeschaltet (Tray → Einstellungen).", "Clipboard history is turned off (tray → Settings)."));
        }
        let items = self.history_view();
        let dark = self.look.dark;
        let head = row![
            text(t("Zwischenablage", "Clipboard")).size(14.5),
            iced::widget::space::horizontal(),
            button(text(t("Alle löschen", "Clear all")).size(12)).padding([4, 9]).style(move |t, s| card_button(t, s, dark, false)).on_press(Message::ClearAll),
        ]
        .align_y(Alignment::Center)
        .padding(iced::Padding { top: 18.0, right: 17.0, bottom: 8.0, left: 16.0 });
        if items.is_empty() {
            let msg = if self.history.items.is_empty() { t("Hier wird alles angezeigt, was du kopierst.", "Everything you copy shows up here.") } else { t("Keine Treffer.", "No results.") };
            return column![head, centered(msg)].into();
        }
        let list = column(items.iter().enumerate().map(|(i, item)| self.card(item, i == self.selected))).spacing(8).padding(iced::Padding { top: 2.0, right: 18.0, bottom: 8.0, left: 16.0 });
        column![head, scrollable(list).id(LIST).direction(thin()).height(Length::Fill)].into()
    }

    /// A history entry like Win+V: content left, "…" top right, pin bottom right;
    /// "…" opens "paste as text" and "delete" over the right part of the card.
    pub(super) fn card<'a>(&'a self, item: &'a history::Item, selected: bool) -> Element<'a, Message> {
        let dark = self.look.dark;
        let bg = if dark { Color::from_rgb8(0x2D, 0x2D, 0x2D) } else { Color::from_rgb8(0xFB, 0xFB, 0xFB) };
        let open = self.menu == Some(item.id);
        let outer = move |t: &Theme| {
            let text_color = t.palette().text;
            container::Style {
                background: Some(Background::Color(bg)),
                border: Border {
                    color: if selected { text_color } else if dark { Color::from_rgb8(0x1C, 0x1C, 0x1C) } else { Color::from_rgb8(0xE5, 0xE5, 0xE5) },
                    width: if selected { 2.0 } else { 1.0 },
                    radius: 7.0.into(),
                },
                ..Default::default()
            }
        };
        if !open {
            return container(self.card_panel(item)).style(outer).width(Length::Fill).height(Length::Fixed(78.0)).into();
        }
        // Like Win+V: "…" slides the entry to the left inside its card; the actions appear on the right.
        let plain = matches!(&item.content, Content::Text { .. });
        let action = |icon: Element<'a, Message>, tip: &'a str, msg: Message| -> Element<'a, Message> {
            let b = button(container(icon).center(Length::Fill)).width(Length::Fill).height(Length::Fill).padding(0).style(subtle_button).on_press(msg);
            container(with_tip(b, tip, iced::widget::tooltip::Position::Bottom)).width(Length::Fixed(ACTION_W)).height(Length::Fill).padding(4).into()
        };
        let divider = || container(iced::widget::space::vertical()).width(Length::Fixed(1.0)).height(Length::Fixed(44.0)).style(move |t: &Theme| container::Style {
            background: Some(Background::Color(Color { a: 0.15, ..t.palette().text })),
            ..Default::default()
        });
        let shift = (if plain { 2.0 * ACTION_W + 1.0 } else { ACTION_W }) * self.menu_progress();
        let slid = iced::widget::responsive(move |size| {
            // No background on the moving part: iced clips text to the card, but not quads.
            let panel = container(self.card_panel(item)).width(Length::Fixed(size.width)).height(Length::Fill);
            let mut actions = row![].align_y(Alignment::Center).height(Length::Fill);
            if plain {
                actions = actions.push(action(sip_icon(ICON_PASTE_TEXT, '\u{F5D5}', 18.0), t("Als Text einfügen", "Paste as text"), Message::Pick(item.id, true))).push(divider());
            }
            actions = actions.push(action(sip_icon(ICON_TRASH, '\u{E74D}', 18.0), t("Löschen", "Delete"), Message::Delete(item.id)));
            let visible = (size.width - shift).max(0.0);
            let edge = container(iced::widget::space::vertical()).width(Length::Fixed(6.0)).height(Length::Fill).style(move |_: &Theme| container::Style {
                background: Some(Background::Gradient(iced::Gradient::Linear(
                    iced::gradient::Linear::new(std::f32::consts::FRAC_PI_2).add_stop(0.0, Color::from_rgba(0.0, 0.0, 0.0, if dark { 0.45 } else { 0.12 })).add_stop(1.0, Color::TRANSPARENT),
                ))),
                ..Default::default()
            });
            row![container(iced::widget::pin(panel).x(-shift)).width(Length::Fixed(visible)).clip(true), edge, container(actions).width(Length::Fixed((shift - 6.0).max(0.0))).clip(true)].into()
        });
        container(slid).style(outer).width(Length::Fill).height(Length::Fixed(78.0)).clip(true).into()
    }

    /// The entry itself: preview left, "…" top right, pin bottom right.
    pub(super) fn card_panel<'a>(&'a self, item: &'a history::Item) -> Element<'a, Message> {
        let preview: Element<_> = match &item.content {
            Content::Text { text: t, .. } => preview_rich(t),
            Content::Image { width, height, .. } => match self.thumbs.get(&item.id) {
                Some(h) => image(h.clone()).height(Length::Fixed(58.0)).into(),
                None => text(format!("{} {width} × {height}", t("Bild", "Image"))).size(13).into(),
            },
        };
        let body = button(container(preview).width(Length::Fill).height(Length::Fixed(58.0)).clip(true))
            .padding(iced::Padding { top: 10.0, right: 4.0, bottom: 10.0, left: 9.0 })
            .width(Length::Fill)
            .style(|t: &Theme, _| button::Style { text_color: t.palette().text, ..button::Style::default() })
            .on_press(Message::Pick(item.id, false));
        let pin = if item.pinned { (ICON_PIN_FILLED, '\u{F676}') } else { (ICON_PIN, '\u{E840}') };
        let side = column![
            icon_button_sip(ICON_MORE, '\u{E712}', 16.0, t("Weitere Optionen", "More options"), Message::Menu(item.id)),
            iced::widget::space::vertical(),
            icon_button_sip(pin.0, pin.1, 16.0, if item.pinned { t("Lösen", "Unpin") } else { t("Element anheften", "Pin item") }, Message::Pin(item.id)),
        ];
        row![body, container(side).padding(6).height(Length::Fill)].height(Length::Fill).into()
    }

    /// 0..1 while the "…" actions slide in (about 0.2 s, eased).
    pub(super) fn menu_progress(&self) -> f32 {
        let p = (self.menu_at.elapsed().as_secs_f32() / 0.2).min(1.0);
        1.0 - (1.0 - p) * (1.0 - p)
    }
}
