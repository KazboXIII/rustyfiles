//! Studio's tiles retain FolderView's entry indices and ordinary input handlers.
use super::*;

#[derive(Default)]
pub(super) struct State {
    counts: HashMap<PathBuf, (i64, Option<String>)>,
    pending: usize,
    pub(super) pointer: row_motion::Pointer,
    pub(super) frame: Option<Instant>,
    pub(super) media: HashMap<PathBuf, Option<Entry>>,
    pub(super) setup: bool,
    pub(super) recent: bool,
}

impl State {
    // Use the list's existing hit tests and hover callbacks, including sliced grid
    // rows. Sample a single clock for every visible item, without a timer per row.
    pub(super) fn feedback(&self, vi: usize, selected: bool, hover: Hsla, base: Hsla, p: &Palette) -> Option<Hsla> {
        let (over, press) = self.pointer.levels(vi as u64, self.frame?);
        if press == 0. && (selected || over == 0.) { return None; }
        let fill = if selected { p.selection } else { theme::wash(base, hover, over) };
        let accent = if p.dark { rgb(0x1687fa).into() } else { p.accent };
        Some(theme::wash(fill, accent, press * 0.30))
    }
}

const FOLDER_PX: u32 = 44;
pub(super) const FILE_ICON_PX: u32 = 64;

fn folder_art(picture: Option<Arc<RenderImage>>, tag: Option<Hsla>, p: &Palette) -> Div {
    let size = px(FOLDER_PX as f32);
    h_flex().relative().size(size).flex_shrink_0().justify_center()
        .child(match picture {
            Some(im) => img(im).size(size).object_fit(ObjectFit::Contain).into_any_element(),
            None => Icon::new(L::Folder).size(px(36.)).text_color(rgb(0xe8b43f)).into_any_element(),
        })
        .when_some(tag, |d, color| d.child(crate::tags::corner_dot(color, p.card_bg)
            .size(px(12.)).border_2().top(px(3.)).right_0()))
}

impl FolderView {
    pub(super) fn in_studio(&self) -> bool { crate::settings::studio_enabled() }

    pub(super) fn gallery(&self) -> bool {
        self.in_studio() && self.view_mode == ViewMode::Grid && self.grid_style == GridStyle::Tiles && self.rows.is_empty()
    }

    pub(crate) fn studio_home(&mut self, recent: bool, setup: bool, cx: &mut Context<Self>) {
        self.studio.recent = recent;
        self.studio.setup = setup && !self.studio.setup;
        self.home_selected = None;
        cx.notify();
    }

    pub(crate) fn studio_recent(&self) -> bool {
        self.studio.recent && matches!(self.location(), Location::Home)
    }

    pub(super) fn gallery_heading(&self, label: SharedString, n: usize, height: Pixels, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let pad = (f32::from(self.content_width) * 0.024).clamp(10., 30.);
        let files = label.as_ref() == t!("Dosyalar");
        h_flex().h(height).w_full().pl(px(pad)).pr(px(pad + 10.)).pb(px(10.)).gap_2()
            .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(14.)).child(label))
            .child(div().text_color(p.text_tertiary).text_size(px(12.)).child(n.to_string()))
            .child(div().flex_1())
            .when(files, |d| d.child(
                h_flex().id("gallery-filter").size(px(24.)).justify_center().rounded_md().cursor_pointer().hover(|s| s.bg(p.hover))
                    .child(Icon::new(L::ListFilter).size(px(15.)).text_color(p.text_tertiary))
                    .on_click(cx.listener(|_, _, w, cx| w.dispatch_action(Box::new(crate::actions::ToggleFilter), cx)))))
            .into_any_element()
    }

    // Only probe visible local folders, with a bounded number of concurrent reads. A stale
    // completion cannot overwrite a newer result after a folder has been changed in place.
    fn count_label(&mut self, path: PathBuf, stamp: i64, cx: &mut Context<Self>) -> String {
        if let Some((at, label)) = self.studio.counts.get(&path) && *at == stamp {
            return label.clone().unwrap_or_else(|| "…".into());
        }
        if self.studio.pending >= 4 { return "…".into(); }
        if self.studio.counts.len() >= 2048 { self.studio.counts.clear(); }
        self.studio.counts.insert(path.clone(), (stamp, None));
        self.studio.pending += 1;
        cx.spawn(async move |this, cx| {
            let dir = path.clone();
            let count = cx.background_spawn(async move {
                if dir.to_string_lossy().starts_with(r"\\") || rf_win::drives::is_network_path(&dir) { return None; }
                let mut count = 0;
                for entry in std::fs::read_dir(dir).ok()?.take(10001) {
                    entry.ok()?;
                    count += 1;
                }
                Some(count)
            }).await;
            let _ = this.update(cx, |v, cx| {
                v.studio.pending -= 1;
                if let Some((at, result)) = v.studio.counts.get_mut(&path) && *at == stamp {
                    *result = Some(match count {
                        Some(10001) => format!("10000+ {}", t!("öğe")),
                        Some(n) => format!("{n} {}", if n == 1 { t!("Öğe") } else { t!("öğe") }),
                        None => t!("Klasör").to_string(),
                    });
                }
                cx.notify();
            });
        }).detach();
        "…".into()
    }

    pub(super) fn gallery_folder(&mut self, vi: usize, g: &GridCellCtx, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let ei = *self.visible.get(vi)?;
        if self.renaming.as_ref().is_some_and(|(id, _)| *id == ei) { return None; }
        let e = &self.entries[ei as usize];
        let p = &g.p;
        let name = e.shown().to_string();
        let path = self.path_of(ei);
        let hidden = e.is_hidden() || e.is_cloud_placeholder() || path.as_deref().is_some_and(crate::cut_marks::is_cut);
        let tag = path.as_deref().and_then(|path| crate::tags::first_color(path, cx));
        let known = path.as_deref().and_then(|path| {
            self.places.read(cx).user_folders.iter().find(|(_, place)| crate::spring_load::same_path(&place.path, path))
                .map(|(kind, _)| kind.this_pc_name())
        });
        let picture = self.images.update(cx, |cache, cx| {
            if let (Some(path), Some(shell)) = (path.as_deref(), known) {
                return cache.studio_folder_icon_ui(path, Some(shell), FOLDER_PX, cx);
            }
            cache.windows_icon(self.parent_of(ei)?, e, crate::image_cache::ui_px(FOLDER_PX), cx)
        });
        let label = if !e.is_cloud_placeholder() && let Some(path) = path {
            self.count_label(path, e.modified_ms, cx)
        } else { t!("Klasör").to_string() };
        let card = h_flex().px(px(15.)).gap(px(13.)).when(hidden, |d| d.opacity(0.55))
            .child(folder_art(picture, tag, p))
            .child(v_flex().flex_1().min_w_0().gap(px(3.))
                .child(div().truncate().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).child(name.clone())
                    .on_mouse_down(MouseButton::Left, cx.listener(|v, _, _, _| v.name_hit = true)))
                .child(div().text_size(px(11.5)).text_color(p.text_tertiary).child(label.clone())));
        let check = cx.global::<crate::settings::Settings>().show_checkboxes.then(|| self.selection_check(vi, self.selected.contains(&ei), "cellgrp", p, cx));
        Some(self.finish_cell(card, vi, ei, Some(0), g, check, true, false, (name, Some(label)), cx))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn gallery_file(&self, vi: usize, ei: u32, name: String, thumb: Option<Arc<RenderImage>>, real: bool,
        fallback: AnyElement, tag: Option<Hsla>, mark: Option<Stateful<Div>>, dim: bool, g: &GridCellCtx, cx: &mut Context<Self>) -> Div {
        let p = &g.p;
        let e = &self.entries[ei as usize];
        let mut check = *p;
        check.accent = rgb(0x4787ec).into();
        check.accent_text = rgb(0xffffff).into();
        let selected = self.selected.contains(&ei);
        let media = h_flex().relative().w_full().h(g.row_h - px(69.)).flex_shrink_0().justify_center()
            .overflow_hidden().rounded(px(7.)).bg(p.tile_bg)
            .child(match thumb {
                Some(im) if real => img(im).size_full().object_fit(ObjectFit::Cover).rounded(px(7.)).into_any_element(),
                Some(im) => img(im).size(px(FILE_ICON_PX as f32)).object_fit(ObjectFit::Contain).into_any_element(),
                None => fallback,
            })
            .child(self.selection_check(vi, selected, "cellgrp", &check, cx).absolute().top(px(9.)).left(px(9.)).rounded(px(7.)).size(px(24.)))
            .when_some(self.path_of(ei), |d, path| {
                let active = crate::tags::favorites(cx).is_some_and(|id| cx.global::<crate::tags::Tags>().0.has(&path, id));
                d.child(crate::tags::star(path, cx).absolute().top(px(9.)).right(px(9.)).bg(rgba(0x00000088))
                    .when(!active, |d| d.invisible().group_hover("cellgrp", |s| s.visible())))
            });
        let date = chrono::DateTime::from_timestamp_millis(e.modified_ms)
            .map(|d| d.with_timezone(&chrono::Local).format("%b %-d").to_string()).unwrap_or_default();
        v_flex().p(px(6.)).when(dim, |d| d.opacity(0.55)).child(media)
            .child(h_flex().w_full().px(px(5.)).mt(px(9.)).h(px(19.)).gap_1()
                .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).text_size(px(13.)).child(name)
                    .on_mouse_down(MouseButton::Left, cx.listener(|v, _, _, _| v.name_hit = true)))
                .children(mark).when_some(tag, |d, c| d.child(Icon::new(L::Tag).size(px(13.)).text_color(c))))
            .child(div().pl(px(5.)).mt(px(2.)).text_size(px(11.5)).text_color(p.text_tertiary).truncate()
                .child(format!("{}  ·  {date}", format::size(e.size))))
    }
}

const RECENT_GAP: f32 = 8.;
const RECENT_PAD: f32 = 5.;

fn recent_grid(available: f32) -> (usize, f32) {
    // Leave room for a filename and a full local timestamp. The image fills the space inside the card border.
    let cols = ((available + RECENT_GAP) / (172. + RECENT_GAP)).floor().clamp(1., 12.) as usize;
    let card = (available - RECENT_GAP * (cols - 1) as f32) / cols as f32;
    let image = card - 2. * (RECENT_PAD + 1.);
    (cols, (image * 9. / 16.).clamp(88., 128.).round())
}

impl FolderView {
    pub(super) fn gallery_home(&mut self, pins: Vec<places::Pinned>, mut recent: Vec<places::Recent>, probe: AnyElement,
        p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let width = f32::from(self.content_width).max(240.);
        let pad = (width * 0.024).clamp(18., 36.);
        let pin_cols = (((width - pad * 2.) / 226.).floor().clamp(1., 5.) as usize).min(pins.len().max(1));
        let (cols, image_h) = recent_grid(width - pad * 2.);
        let mut body = v_flex().px(px(pad)).pb_6().gap_3();
        self.home_groups.clear();
        if self.studio.setup {
            let close = cx.listener(|v, _, _, cx| v.studio_home(false, false, cx));
            body = body.child(crate::suggest::setup_with_close(p, width - pad * 2., cx, close));
        }
        let title = |label: &'static str| div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(label);
        if !pins.is_empty() {
            self.home_groups.push(HomeGroup { cols: pin_cols, items: pins.iter().map(|pin| (pin.path.clone(), true)).collect(),
                names: pins.iter().map(places::pin_title).collect(), kind: 0 });
            let mut cards = div().grid().grid_cols(pin_cols as u16).gap(px(12.));
            for (i, pin) in pins.iter().enumerate() {
                let path = pin.path.clone();
                let selected = self.home_selected.as_ref() == Some(&path);
                let picture = self.images.update(cx, |cache, cx| cache.studio_folder_icon_ui(&path, pin.shell_icon.as_deref(), FOLDER_PX, cx));
                cards = cards.child(h_flex().id(("home-folder", i)).cursor_pointer().h(px(70.)).min_w_0().gap_3().px_4().rounded(px(12.))
                    .bg(p.card_bg).border_1().border_color(p.divider).hover(|s| s.bg(p.hover))
                    .when(selected, |d| d.bg(p.selection).border_color(p.selection_border)
                        .when(self.home_tile == Some((0, i)), |d| d.child(home_reveal_probe(cx.entity()))))
                    .child(folder_art(picture, crate::tags::first_color(&path, cx), p))
                    .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(places::pin_title(pin)))
                    .on_click(cx.listener(move |v, ev, _, cx| v.home_tile_click(path.clone(), ev, cx))));
            }
            body = body.child(title(t!("Sabitlenenler"))).child(cards);
        }
        // Places already bounds this list. Keep the same files and ordering when the tools panel changes the column count.
        if recent.iter().any(|r| !r.is_dir) { recent.retain(|r| !r.is_dir); }
        self.studio.media.retain(|path, _| recent.iter().any(|r| &r.target == path));
        let paths: Vec<_> = recent.iter().filter(|r| !self.studio.media.contains_key(&r.target)).map(|r| r.target.clone()).collect();
        if !paths.is_empty() {
            for path in &paths { self.studio.media.insert(path.clone(), None); }
            cx.spawn(async move |this, cx| {
                let found = cx.background_spawn(async move {
                    paths.into_iter().filter_map(|path| {
                        if path.to_string_lossy().starts_with(r"\\") || rf_win::drives::is_network_path(&path) { return None; }
                        let e = rf_win::stat_entry(path.parent()?, path.file_name()?.to_str()?).ok()??;
                        Some((path, e))
                    }).collect::<Vec<_>>()
                }).await;
                let _ = this.update(cx, |v, cx| {
                    for (path, e) in found {
                        if let Some(slot) = v.studio.media.get_mut(&path) { *slot = Some(e); }
                    }
                    cx.notify();
                });
            }).detach();
        }
        if !recent.is_empty() {
            self.home_groups.push(HomeGroup { cols, items: recent.iter().map(|r| (r.target.clone(), r.is_dir)).collect(),
                names: recent.iter().map(|r| r.name.clone()).collect(), kind: 5 });
        }
        body = body.child(div().mt_3().child(title(t!("Son kullanılanlar"))));
        let mut cards = div().grid().grid_cols(cols as u16).gap(px(RECENT_GAP));
        for (i, r) in recent.iter().enumerate() {
            let path = r.target.clone();
            let entry = self.studio.media.get(&path).and_then(Option::as_ref);
            let previews = cx.global::<crate::settings::Settings>().show_thumbnails;
            let picture = self.images.update(cx, |cache, cx| {
                let icon = if let Some(e) = entry && let Some(dir) = path.parent() && !e.is_cloud_placeholder() {
                    if previews && let Some(pic) = cache.gallery_thumbnail(dir, e, 384, cx) {
                        return Some(img(pic).size_full().rounded(px(8.)).object_fit(ObjectFit::Cover).into_any_element());
                    }
                    cache.windows_icon(dir, e, crate::image_cache::ui_px(FILE_ICON_PX), cx)
                } else if r.is_dir {
                    cache.shell_icon_ui(crate::image_cache::studio_pin_icon(None), FILE_ICON_PX, cx)
                } else {
                    let ext = path.extension().and_then(|ext| ext.to_str()).unwrap_or_default();
                    cache.studio_type_icon_ui(&ext.to_ascii_lowercase(), FILE_ICON_PX)
                };
                icon.map(|pic| img(pic).size(px(FILE_ICON_PX as f32)).object_fit(ObjectFit::Contain).into_any_element())
            });
            let tag = crate::tags::first_color(&path, cx);
            let picked = self.home_selected.as_ref() == Some(&path);
            let name: SharedString = r.name.clone().into();
            cards = cards.child(v_flex().id(("home-media", i)).min_w_0().p(px(RECENT_PAD)).cursor_pointer()
                .rounded(px(11.)).border_1().border_color(transparent_black()).hover(|s| s.bg(p.hover))
                .when(picked, |d| d.bg(p.selection).border_color(p.selection_border)
                    .when(self.home_tile == Some((5, i)), |d| d.child(home_reveal_probe(cx.entity()))))
                .child(h_flex().h(px(image_h)).w_full().bg(p.card_bg).justify_center().overflow_hidden().rounded(px(8.))
                    .child(picture.unwrap_or_else(|| Icon::new(if r.is_dir { L::Folder } else { L::Files })
                        .size(px(42.)).text_color(p.text_tertiary).into_any_element())))
                .child(h_flex().mt(px(7.)).px_1().gap_1()
                    .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).line_height(px(18.)).font_weight(FontWeight::SEMIBOLD).child(name.clone()))
                    .when_some(tag, |d, c| d.child(Icon::new(L::Tag).size(px(13.)).text_color(c))))
                .child(div().mt(px(2.)).px_1().truncate().text_size(px(11.5)).line_height(px(16.)).text_color(p.text_tertiary).child(format::datetime(r.used_ms)))
                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(name.clone()).build(w, cx))
                .on_mouse_down(MouseButton::Left, cx.listener({
                    let path = path.clone();
                    move |v, ev: &MouseDownEvent, _, _| v.home_press = Some((path.clone(), ev.position))
                }))
                .on_click(cx.listener(move |v, ev: &ClickEvent, _, cx| {
                    v.home_tile = None;
                    v.home_reveal = None;
                    v.home_selected = Some(path.clone());
                    if ev.click_count() > 1 { v.home_enter(cx); }
                    cx.notify();
                })));
        }
        if recent.is_empty() { body = body.child(div().text_color(p.text_tertiary).child(t!("Son dosya yok"))); }
        div().id("studio-home-content").relative().size_full().overflow_y_scroll().track_scroll(&self.home_scroll).child(probe).child(body.child(cards))
            .on_mouse_down(MouseButton::Right, cx.listener(|v, ev: &MouseDownEvent, w, cx| v.show_home_context_menu(ev.position, w, cx)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn recent_cards_fit_both_panes_and_reflow_on_resize() {
        use super::recent_grid;
        assert_eq!(recent_grid(1370.), (7, 99.));
        assert_eq!(recent_grid(1734.).0, 9);
        assert_eq!(recent_grid(352.).0, 2);
        assert_eq!(recent_grid(204.).0, 1);
        assert_eq!(recent_grid(3600.), (12, 128.));
    }
}
