//! The emoji, kaomoji and symbol grids with their tiles.
use super::*;
use iced::widget::{column, row};

impl App {
    pub(super) fn picker_view(&self) -> Element<'_, Message> {
        if !self.cfg.emoji_enabled {
            return centered(t("Das Emoji-Panel ist ausgeschaltet (Tray → Einstellungen).", "The emoji panel is turned off (tray → Settings)."));
        }
        let tone = self.cfg.skin_tone;
        const GAP: f32 = 6.0;
        // Approximate section header height; row_visible's margin absorbs the error.
        const HEAD_H: f32 = 32.0;
        let mut grid = column![].spacing(GAP);
        let mut index = 0;
        let mut y = 0.0;
        let secs = self.sections();
        if secs.iter().all(|s| s.2.is_empty()) {
            grid = grid.push(text(t("Keine Treffer.", "No results.")).size(13));
        }
        for (title, kind, list) in secs {
            let jump = (self.tab == Tab::Home && self.query.is_empty()).then_some(match kind {
                Kind::Emoji => Tab::Emoji,
                Kind::Kaomoji => Tab::Kaomoji,
                Kind::Symbol => Tab::Symbols,
            });
            let mut head = row![text(title).size(14), iced::widget::space::horizontal()].align_y(Alignment::Center);
            if let Some(tab) = jump {
                head = head.push(icon_button(ICON_CHEVRON, 14.0, t("Mehr", "More"), Message::Tab(tab)));
            }
            if kind == Kind::Emoji && self.tab == Tab::Emoji && index == 0 {
                head = head.push(self.tone_button());
            }
            grid = grid.push(container(head).padding([6, 0]));
            y += HEAD_H + GAP;
            let n = cols(kind, self.cfg.width);
            let row_h = tile_height(kind);
            for chunk in list.chunks(n) {
                // Only rows near the visible part get real tiles: shaping all ~500 kaomoji made opening the tab hang.
                if !row_visible(y, row_h, self.list_y, self.cfg.height) {
                    grid = grid.push(iced::widget::space::horizontal().height(Length::Fixed(row_h)));
                    index += chunk.len();
                    y += row_h + GAP;
                    continue;
                }
                y += row_h + GAP;
                let mut r = row![].spacing(6);
                for e in chunk {
                    r = r.push(self.cell(e, tone, index == self.selected));
                    index += 1;
                }
                for _ in chunk.len()..n {
                    r = r.push(iced::widget::space::horizontal());
                }
                grid = grid.push(r);
            }
        }
        let mut col = column![scrollable(grid.padding(iced::Padding { top: 0.0, right: 18.0, bottom: 8.0, left: 16.0 }))
            .id(LIST)
            .direction(thin())
            .height(Length::Fill)
            .on_scroll(|v| Message::ListScrolled(v.absolute_offset().y, (v.content_bounds().height - v.bounds().height).max(0.0)))];
        if !self.pending.is_empty() {
            col = col.push(
                container(
                    row![
                        emoji_text(&self.pending).size(18).width(Length::Fill),
                        button(text(t("Verwerfen", "Discard")).size(12)).style(button::text).on_press(Message::ClearPending),
                        button(text(t("Einfügen", "Paste")).size(12)).on_press(Message::InsertPending),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([4, 14]),
            );
        }
        col.into()
    }

    /// Skin tone picker: one swatch that cycles through the six tones.
    pub(super) fn tone_button(&self) -> Element<'_, Message> {
        let tone = self.cfg.skin_tone as usize % SKIN_TONES.len();
        let b = button(emoji_text(SKIN_TONES[tone]).size(16)).padding([2, 6]).style(subtle_button).on_press(Message::SkinTone(((tone + 1) % SKIN_TONES.len()) as u8));
        with_tip(b, t("Hautton", "Skin tone"), iced::widget::tooltip::Position::Left)
    }

    pub(super) fn cell(&self, e: &'static Entry, tone: u8, selected: bool) -> Element<'_, Message> {
        let s = e.with_tone(tone);
        let dark = self.look.dark;
        let (label, height, tile): (Element<'_, Message>, f32, bool) = match e.kind {
            #[cfg(windows)]
            Kind::Emoji => match flag_handle(s) {
                Some(h) => (image(h).width(Length::Fixed(28.0)).height(Length::Fixed(28.0)).into(), tile_height(Kind::Emoji), false),
                None => (emoji_text(s).size(28).into(), tile_height(Kind::Emoji), false),
            },
            #[cfg(not(windows))]
            Kind::Emoji => (emoji_text(s).size(28).into(), tile_height(Kind::Emoji), false),
            Kind::Kaomoji => (kaomoji_text(s), tile_height(Kind::Kaomoji), true),
            // Segoe UI lacks some arrows (↖ ↕ ↩ …) and Windows falls back to the colour emoji font;
            // Segoe UI Symbol has them in black and white like the Win+. panel.
            #[cfg(windows)]
            Kind::Symbol if e.group == catalog::GEOMETRIC_GROUP => (text(s).size(17).font(iced::Font::with_name("Segoe UI Symbol")).into(), tile_height(Kind::Symbol), true),
            Kind::Symbol => (text(s).size(17).into(), tile_height(Kind::Symbol), true),
        };
        let b = button(container(label).center(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fixed(height))
            .padding(0)
            .style(move |t, st| {
                let mut style = card_button(t, st, dark, selected);
                if !tile && !selected && st == button::Status::Active {
                    style.background = None;
                    style.border.color = Color::TRANSPARENT;
                }
                style
            });
        let cell = mouse_area(b.on_press(Message::Insert(s, false))).on_right_press(Message::Insert(s, true));
        // Like Win+.: hovering an emoji shows its name.
        match (e.kind, catalog::name(e.text)) {
            (Kind::Emoji, Some(name)) => with_tip(cell, name, iced::widget::tooltip::Position::Bottom),
            _ => cell.into(),
        }
    }
}
