//! The GIF tab: loading the provider key, trending terms and GIFs, picking one, and the page itself.
use super::*;
use iced::widget::{column, row};

/// Puts `item` first in a most-recently-used list, without duplicates, at most MAX_RECENT long.
pub(super) fn push_front<T>(list: &mut Vec<T>, item: T, same: impl Fn(&T, &T) -> bool) {
    list.retain(|x| !same(x, &item));
    list.insert(0, item);
    list.truncate(MAX_RECENT);
}

/// What the GIF tab asks the provider for: None shows the recently used GIFs instead; Some(None)
/// is "Trending", Some(Some(q)) a search or trending term (category `group` - 1).
pub(super) fn gif_query(query: &str, group: usize, terms: &[String]) -> Option<Option<String>> {
    let q = query.trim();
    if !q.is_empty() {
        return Some(Some(q.to_string()));
    }
    (group != RECENT).then(|| group.checked_sub(1).and_then(|i| terms.get(i).cloned()))
}

impl App {
    pub(super) fn gif_update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::GifProvider(name) => {
                self.cfg.gif_provider = GIF_PROVIDERS.iter().find(|p| p.1 == name).map_or("giphy", |p| p.0).into();
                self.reset_rate_inputs();
                self.cfg.save();
                self.gif_input.clear();
                // The GIF tab loads the new provider's key and terms next time.
                self.gif_key = None;
                self.gif_source = None;
                self.gif_terms.clear();
                Task::none()
            }
            Message::GifKeyInput(s) => {
                self.gif_input = s;
                Task::none()
            }
            Message::GifKeySave if !self.gif_input.trim().is_empty() => {
                let key = std::mem::take(&mut self.gif_input);
                let i = self.gif_index();
                Task::perform(secrets::set_key(GIF_PROVIDERS[i].0, key), move |r| Message::GifKeyStatus(i, r))
            }
            Message::GifKeySave => Task::none(),
            Message::GifKeyDelete => {
                let i = self.gif_index();
                Task::perform(secrets::delete_key(GIF_PROVIDERS[i].0), move |r| Message::GifKeyStatus(i, r))
            }
            Message::GifKeyStatus(i, r) => {
                self.gif_stored[i] = Some(r);
                // Load the key again next time the GIF tab opens.
                self.gif_key = None;
                self.gif_source = None;
                Task::none()
            }
            Message::GifKey(k) => {
                let keys = k.as_ref().ok().cloned().unwrap_or_default();
                self.gif_key = Some(k);
                if keys.is_empty() {
                    return Task::none();
                }
                let terms = Task::perform(gifs::trending_terms(keys, crate::i18n::code()), |r| Message::GifTerms(r.unwrap_or_default()));
                terms.chain(self.gif_fetch())
            }
            Message::GifTerms(v) => {
                self.gif_terms = v;
                self.gif_refresh_usage();
                Task::none()
            }
            Message::GifSearch(generation) if generation == self.gif_gen => self.gif_fetch(),
            Message::GifSearch(_) => Task::none(),
            Message::GifList(generation, r) if generation == self.gif_gen => {
                match r {
                    Ok((source, list)) => {
                        self.gif_source = Some(source);
                        self.gif_status = list.is_empty().then(|| t("Keine Treffer.", "No results.").into());
                        self.gif_list = list;
                    }
                    Err(e) => self.gif_status = Some(e),
                }
                self.gif_refresh_usage();
                self.gif_load_anims()
            }
            Message::GifList(..) => Task::none(),
            Message::GifAnim(id, a) => {
                // Previews are big: drop those that arrive after the panel closed or the list changed.
                if self.window.is_some() && self.tab == Tab::Gif && self.gif_list.iter().any(|g| g.id == id) {
                    self.gif_anims.insert(id, a);
                }
                Task::none()
            }
            Message::GifPick(i) => {
                let Some(g) = self.gif_list.get(i).cloned() else { return Task::none() };
                push_front(&mut self.gif_recent, g.clone(), |a, b| a.id == b.id);
                let _ = crate::config::write_atomic(&recent_gifs_path(), &serde_json::to_vec(&self.gif_recent).unwrap_or_default(), true);
                self.gif_status = Some(t("GIF wird geladen …", "Loading GIF …").into());
                self.gif_pick += 1;
                let pick = self.gif_pick;
                Task::perform(gifs::download(g), move |r| Message::GifReady(pick, r))
            }
            // The user closed the panel, left the tab or picked another GIF: pasting now would hit whatever has the focus.
            Message::GifReady(pick, _) if pick != self.gif_pick || self.window.is_none() || self.tab != Tab::Gif => Task::none(),
            Message::GifReady(_, r) => match r {
                Ok((path, bytes)) => {
                    self.gif_pick += 1;
                    self.gif_status = None;
                    cancel_restore();
                    clip::set_gif(&path, bytes);
                    self.paste_and_reopen()
                }
                Err(e) => {
                    self.gif_status = Some(e);
                    Task::none()
                }
            },
            _ => Task::none(),
        }
    }

    pub(super) fn gif_refresh_usage(&mut self) {
        let order: Vec<_> = self.gif_key.as_ref().and_then(|k| k.as_ref().ok()).map(|k| k.iter().map(|k| k.0).collect()).unwrap_or_default();
        self.gif_usage = gifs::usage(&order);
    }

    /// Provider whose attribution and search placeholder are shown: the one that answered last.
    pub(super) fn gif_shown(&self) -> &'static str {
        self.gif_source.unwrap_or(GIF_PROVIDERS[self.gif_index()].0)
    }

    pub(super) fn gif_index(&self) -> usize {
        GIF_PROVIDERS.iter().position(|p| p.0 == self.cfg.gif_provider).unwrap_or(0)
    }

    /// Opening the GIF tab: load the key first, then trending terms and GIFs.
    pub(super) fn gif_open(&mut self) -> Task<Message> {
        match &self.gif_key {
            None => Task::perform(secrets::gif_keys(GIF_PROVIDERS[self.gif_index()].0), Message::GifKey),
            Some(Ok(k)) if !k.is_empty() => self.gif_fetch(),
            Some(_) => Task::none(),
        }
    }

    /// Loads what the GIF tab shows now: search results, a trending term, "Trending" or recents.
    pub(super) fn gif_fetch(&mut self) -> Task<Message> {
        self.gif_gen += 1;
        self.selected = 0;
        let generation = self.gif_gen;
        let Some(Ok(keys)) = self.gif_key.clone() else { return Task::none() };
        let Some(query) = gif_query(&self.query, self.group, &self.gif_terms) else {
            self.gif_list = self.gif_recent.clone();
            self.gif_status = self.gif_list.is_empty().then(|| t("Noch keine GIFs verwendet.", "No GIFs used yet.").into());
            return self.gif_load_anims();
        };
        self.gif_list.clear();
        self.gif_status = Some(t("Wird geladen …", "Loading …").into());
        Task::perform(gifs::gifs(keys, query, crate::i18n::code()), move |r| Message::GifList(generation, r))
    }

    /// Fetches the previews not in memory yet and forgets those no longer shown.
    pub(super) fn gif_load_anims(&mut self) -> Task<Message> {
        let list = &self.gif_list;
        self.gif_anims.retain(|id, _| list.iter().any(|g| &g.id == id));
        if self.window.is_none() {
            return Task::none();
        }
        Task::batch(self.gif_list.iter().filter(|g| !self.gif_anims.contains_key(&g.id)).map(|g| {
            let id = g.id.clone();
            Task::future(gifs::anim(g.preview.clone())).then(move |r| match r {
                Ok(a) => Task::done(Message::GifAnim(id.clone(), a)),
                Err(_) => Task::none(),
            })
        }))
    }

    /// Previews take up to a few hundred MB: hand that back when the panel closes.
    pub(super) fn free_gif_anims(&mut self) {
        if self.gif_anims.is_empty() {
            return;
        }
        self.gif_anims.clear();
        // glibc keeps about a third of it for itself otherwise (measured: 90 MB left, 22 MB with this).
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        unsafe {
            libc::malloc_trim(0);
        }
    }

    /// GIF tab like Win+.: title, "Powered by GIPHY", three columns of animated previews.
    pub(super) fn gif_view(&self) -> Element<'_, Message> {
        if !self.cfg.emoji_enabled {
            return centered(t("Das Emoji-Panel ist ausgeschaltet (Tray → Einstellungen).", "The emoji panel is turned off (tray → Settings)."));
        }
        match &self.gif_key {
            None => return centered("…"),
            Some(Err(e)) => return centered(e),
            Some(Ok(k)) if k.is_empty() => {
                return container(
                    column![
                        text(format!("{} {}", t("Für GIFs wird ein eigener API-Key gebraucht:", "GIFs need your own API key:"), GIF_PROVIDERS[self.gif_index()].1)).size(13).center(),
                        button(text(t("Einstellungen öffnen", "Open settings")).size(12)).on_press(Message::App(AppEvent::Settings)),
                    ]
                    .spacing(10)
                    .align_x(Alignment::Center),
                )
                .center(Length::Fill)
                .padding(16)
                .into();
            }
            Some(Ok(_)) => {}
        }
        let title = if !self.query.trim().is_empty() {
            self.query.trim()
        } else if self.group == RECENT {
            t("Zuletzt verwendet", "Recently used")
        } else {
            self.group.checked_sub(1).and_then(|i| self.gif_terms.get(i)).map_or(t("Populär", "Trending"), |s| s.as_str())
        };
        let faint = |th: &Theme| text::Style { color: Some(Color { a: 0.7, ..th.palette().text }) };
        let head = row![text(title).size(14), iced::widget::space::horizontal(), text(if self.gif_shown() == "klipy" { t("Unterstützt von KLIPY", "Powered by KLIPY") } else { t("Unterstützt von GIPHY", "Powered by GIPHY") }).size(11).style(faint)]
            .align_y(Alignment::Center)
            .padding(iced::Padding { top: 6.0, right: 18.0, bottom: 6.0, left: 16.0 });
        // Requests used in the rate-limit window, e.g. "GIPHY 3/100 · KLIPY 0/100 (60 min)".
        let usage = self
            .gif_usage
            .iter()
            .map(|(p, n)| {
                let r = gifs::rate(&self.cfg.gif_rates, p);
                format!("{} {n}/{} ({} {})", GIF_PROVIDERS.iter().find(|g| g.0 == *p).map_or(*p, |g| g.1), r.max, r.window_min, t("Min.", "min"))
            })
            .collect::<Vec<_>>()
            .join(" · ");
        let head = column![head]
            .push((!usage.is_empty()).then(|| container(text(usage).size(10).style(faint)).padding(iced::Padding { top: -4.0, right: 18.0, bottom: 4.0, left: 16.0 })));
        if let Some(s) = &self.gif_status {
            return column![head, centered(s)].into();
        }
        // Masonry: each GIF goes into the currently shortest column.
        let gap = 6.0;
        let col_w = ((self.cfg.width - 34.0 - 2.0 * gap) / 3.0).max(40.0);
        let dark = self.look.dark;
        let ms = self.gif_start.elapsed().as_millis();
        let mut cols: [Vec<Element<'_, Message>>; 3] = Default::default();
        let mut heights = [0.0f32; 3];
        for (i, g) in self.gif_list.iter().enumerate() {
            let c = (0..3).min_by(|a, b| heights[*a].total_cmp(&heights[*b])).unwrap_or(0);
            let h = col_w * g.height as f32 / g.width as f32;
            heights[c] += h + gap;
            let content: Element<_> = match self.gif_anims.get(&g.id) {
                Some(a) => image(a.frame(ms).clone()).width(Length::Fill).height(Length::Fixed(h)).content_fit(iced::ContentFit::Cover).into(),
                None => iced::widget::space::horizontal().height(Length::Fixed(h)).into(),
            };
            let selected = i == self.selected;
            cols[c].push(button(content).padding(if selected { 2 } else { 0 }).width(Length::Fill).style(move |th, st| card_button(th, st, dark, selected)).on_press(Message::GifPick(i)).into());
        }
        let grid = row(cols.into_iter().map(|c| column(c).spacing(gap).width(Length::Fill).into())).spacing(gap).padding(iced::Padding { top: 0.0, right: 18.0, bottom: 8.0, left: 16.0 });
        column![head, scrollable(grid).id(LIST).direction(thin()).height(Length::Fill)].into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_beats_category_and_recents_come_without_request() {
        let terms = ["cats".to_string(), "dogs".to_string()];
        assert_eq!(gif_query("  hi  ", RECENT, &terms), Some(Some("hi".into())));
        assert_eq!(gif_query("", RECENT, &terms), None);
        assert_eq!(gif_query(" ", 0, &terms), Some(None), "Trending");
        assert_eq!(gif_query("", 2, &terms), Some(Some("dogs".into())));
        assert_eq!(gif_query("", 9, &terms), Some(None), "terms not loaded (yet)");
    }

    #[test]
    fn recent_list_moves_reused_item_to_front_and_is_capped() {
        let mut v: Vec<u32> = (0..MAX_RECENT as u32).collect();
        push_front(&mut v, 5, |a, b| a == b);
        assert_eq!(v.len(), MAX_RECENT);
        assert_eq!(&v[..3], [5, 0, 1]);
        assert_eq!(v.iter().filter(|x| **x == 5).count(), 1);
        push_front(&mut v, 99, |a, b| a == b);
        assert_eq!((v[0], v.len(), v.last().copied()), (99, MAX_RECENT, Some(30)));
    }
}
