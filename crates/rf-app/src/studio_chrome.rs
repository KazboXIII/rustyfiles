//! Studio window chrome. All navigation, menus and transfers belong to the current Workspace.
use super::*;
use crate::ctx_menu::BarMenu;

#[derive(Clone)]
struct Zoom;

fn button(id: &'static str, icon: L, label: &'static str, p: &Palette) -> Stateful<Div> {
    let hover = p.hover;
    h_flex().id(id).role(Role::Button).aria_label(label).cursor_pointer().justify_center()
        .size(px(30.)).flex_shrink_0().rounded(px(7.)).gap(px(6.)).text_size(px(12.5))
        .hover(move |s| s.bg(hover)).tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx))
        .child(Icon::new(icon).size(px(15.)))
}

fn rail_button(id: &'static str, icon: L, text: &'static str, on: bool, p: &Palette) -> Stateful<Div> {
    let hover = p.hover;
    h_flex().id(id).role(Role::Button).aria_label(text).w_full().flex_shrink_0().h(px(34.)).px_3()
        .gap(px(12.)).rounded(px(8.)).cursor_pointer().text_size(px(13.))
        .when(on, |d| d.bg(p.selection).text_color(p.accent).font_weight(FontWeight::SEMIBOLD))
        .when(!on, |d| d.hover(move |s| s.bg(hover)))
        .child(Icon::new(icon).size(px(16.)).text_color(if on { p.accent } else { p.text_tertiary }))
        .child(div().flex_1().min_w_0().truncate().child(text))
}

fn section(title: &'static str, p: &Palette) -> Div {
    h_flex().w_full().h(px(37.)).mt(px(11.)).px_3().flex_shrink_0().justify_between()
        .text_color(p.text_tertiary).text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD)
        .child(title.to_uppercase())
}

impl Workspace {
    pub(in crate::workspace) fn studio_active(&self, cx: &App) -> bool {
        self.picker.is_none() && self.compact.is_none() && cx.global::<Settings>().studio_view
    }

    pub(in crate::workspace) fn studio_rail_width(&self) -> f32 { (self.viewport_w * 0.158).clamp(188., 244.).round() }

    pub(in crate::workspace) fn studio_left(&self, cx: &App) -> f32 {
        if self.studio_active(cx) && self.sidebar_open && self.viewport_w >= self.studio_rail_width() + 380. {
            self.studio_rail_width()
        } else { 0. }
    }

    pub(in crate::workspace) fn studio_tab_x(&self, x: f32, cx: &App) -> f32 {
        let left = self.studio_left(cx);
        if left > 0. { x - left + TITLEBAR_LEAD } else { x }
    }

    pub(in crate::workspace) fn studio_inspector_visible(&self, cx: &App) -> bool {
        self.preview_open && (self.studio.panel != 0 || match self.active_tab().read(cx).location() {
            Location::Home => self.studio.home_inspector,
            Location::Settings => false,
            _ => self.viewport_w >= 850. || self.studio.narrow_inspector,
        })
    }

    pub(in crate::workspace) fn studio_width(&self) -> f32 { (self.viewport_w * 0.22).clamp(245., 364.).round() }

    fn studio_home_page(&mut self, recent: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.active_tab().read(cx).location(), Location::Home) { self.navigate(Location::Home, window, cx); }
        self.with_tab(cx, |v, cx| v.studio_home(recent, false, cx));
        self.studio.panel = 0;
        cx.notify();
    }

    pub(in crate::workspace) fn studio_rail(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let v = self.active_tab().read(cx);
        let cur = v.location().clone();
        let recent = v.studio_recent();
        let pins = self.places.read(cx).pinned.clone();
        let places = self.places.read(cx).user_folders.clone();
        let drives = self.places.read(cx).drives.clone();
        let favorites = crate::tags::favorites(cx);
        let tags = cx.global::<crate::tags::Tags>().0.defs.clone();
        let shelf = self.shelf.read(cx).count();
        let here = cur.path().map(Path::to_path_buf);
        let mut rows = v_flex().id("studio-places").flex_1().min_h_0().overflow_y_scroll().px(px(11.)).py(px(10.)).gap(px(1.))
            .child(rail_button("studio-home", L::House, t!("Ana sayfa"), cur == Location::Home && !recent, p)
                .on_click(cx.listener(|ws, _, w, cx| ws.studio_home_page(false, w, cx))))
            .child(rail_button("studio-recent", L::Clock, t!("Son kullanılanlar"), recent, p)
                .on_click(cx.listener(|ws, _, w, cx| ws.studio_home_page(true, w, cx))))
            .child(rail_button("studio-favorites", L::Star, t!("Favoriler"), favorites.is_some_and(|id| cur == Location::Tag(id)), p)
                .on_click(cx.listener(|ws, _, w, cx| {
                    let id = crate::tags::favorite_id(cx);
                    ws.navigate(Location::Tag(id), w, cx);
                })))
            .child(rail_button("studio-shelf", L::Layers, t!("Raf"), self.shelf_open, p)
                .when(shelf > 0, |d| d.child(div().bg(p.tile_bg).rounded_md().px_1().text_size(px(11.)).child(shelf.to_string())))
                .on_click(cx.listener(|ws, _, _, cx| ws.toggle_shelf(cx))))
            .child(section(t!("Sabitlenenler"), p).id("studio-pinned")
                .on_drop(cx.listener(|ws, paths: &ExternalPaths, _, cx| ws.pin_dropped(paths, cx)))
                .on_drop(cx.listener(|ws, b: &bookmarks_bar::BookmarkDrag, _, cx| ws.pin_bookmark(b, cx)))
                .when_some(here, |d, path| d.child(button("studio-pin", L::Plus, t!("Sabitle"), p)
                    .on_click(cx.listener(move |ws, _, _, cx| ws.set_pinned(path.clone(), true, cx))))));
        for (i, pin) in pins.into_iter().enumerate() {
            let name = places::pin_title(&pin);
            let target = Location::Path(pin.path);
            let active = target == cur;
            rows = rows.child(self.sidebar_item(("studio-pin-row", i).into(), pin.icon, if active { p.accent } else { p.text_tertiary },
                name, target, active, true, None, p, cx, &[]));
        }
        rows = rows.child(section(t!("Yerler"), p));
        for (i, (kind, place)) in places.into_iter().enumerate() {
            let target = Location::Path(place.path);
            rows = rows.child(self.sidebar_item(("studio-place", i).into(), places::known_icon(kind), p.text_tertiary,
                crate::i18n::td(&place.title).to_string(), target.clone(), target == cur, false, None, p, cx, &[]));
        }
        rows = rows.child(self.sidebar_item("studio-bin".into(), L::Trash, p.text_tertiary, t!("Geri Dönüşüm Kutusu").into(),
            Location::RecycleBin, cur == Location::RecycleBin, false, None, p, cx, &[]));
        rows = rows.child(section(t!("Sürücüler"), p));
        for (i, drive) in drives.into_iter().enumerate() {
            let target = Location::Path(drive.root.clone());
            let meter = (drive.total > 0).then(|| div().w_full().my(px(5.)).h(px(3.)).rounded_full().bg(p.divider)
                .child(div().h_full().rounded_full().bg(p.text_tertiary).w(relative(drive.used_fraction()))).into_any_element());
            rows = rows.child(self.sidebar_item(("studio-drive", i).into(), L::HardDrive, p.text_tertiary,
                places::drive_name(&drive), target.clone(), target == cur, false, meter, p, cx, &[]));
        }
        rows = rows.child(section(t!("Etiketler"), p));
        for tag in tags.into_iter().filter(|t| Some(t.id) != favorites) {
            let id = tag.id;
            rows = rows.child(h_flex().id(("studio-tag", id as usize)).w_full().h(px(34.)).flex_shrink_0().gap(px(16.)).pl(px(17.))
                .rounded(px(8.)).cursor_pointer().hover(|s| s.bg(p.hover)).when(cur == Location::Tag(id), |d| d.bg(p.selection))
                .child(div().size(px(7.)).rounded_full().bg(rgb(tag.color)))
                .child(div().flex_1().truncate().child(crate::i18n::td(&tag.name)))
                .on_click(cx.listener(move |ws, _, w, cx| ws.navigate(Location::Tag(id), w, cx))));
        }
        static LOGO: std::sync::OnceLock<Arc<Image>> = std::sync::OnceLock::new();
        let logo = LOGO.get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::PNG, include_bytes!("../assets/studio-folder.png").to_vec()))).clone();
        let dark = p.dark;
        v_flex().w(px(self.studio_rail_width())).h_full().flex_shrink_0().bg(p.sidebar_bg).border_r_1().border_color(p.divider)
            .child(h_flex().h(px(55.)).px(px(19.)).flex_shrink_0().gap(px(9.))
                .child(img(logo).size(px(25.)).object_fit(ObjectFit::Contain))
                .child(div().flex_1().font_weight(FontWeight::BOLD).text_size(px(16.)).child("RustyFiles"))
                .child(button("studio-hide", L::PanelLeft, t!("Kenar çubuğu"), p)
                    .on_click(|_, _, cx| crate::settings::update(cx, |s| s.sidebar_open = false))))
            .child(rows)
            .child(h_flex().px_2().h(px(40.)).flex_shrink_0().border_t_1().border_color(p.divider)
                .child(div().flex_1().child(rail_button("studio-settings", L::SlidersHorizontal, t!("Ayarlar"), cur == Location::Settings, p)
                    .on_click(cx.listener(|ws, _, w, cx| ws.navigate(Location::Settings, w, cx)))))
                .child(button("studio-theme", L::Sun, t!("Tema"), p).on_click(move |_, _, cx| {
                    crate::settings::update(cx, |s| s.theme = if dark { crate::settings::ThemePref::Light } else { crate::settings::ThemePref::Dark })
                }))).into_any_element()
    }

    pub(in crate::workspace) fn studio_top_actions(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        h_flex().flex_shrink_0().mb(px(7.)).gap_1()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(crate::status_center::render_button(&self.ops, p, cx))
            .child(button("studio-tools", L::Ellipsis, t!("Stüdyo araçları"), p)
                .when(self.studio.panel != 0, |d| d.bg(p.selection).text_color(p.accent))
                .on_click(cx.listener(|ws, _, _, cx| ws.studio_panel(6, cx))))
            .into_any_element()
    }

    pub(in crate::workspace) fn studio_navigation(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        h_flex().flex_shrink_0().gap(px(5.))
            .when(self.viewport_w >= 800. && !self.search_mode, |d| d.child(h_flex().id("studio-search")
                .w(px((self.viewport_w * 0.18).clamp(156., 315.))).h(px(34.)).mx_1().px(px(11.)).gap_2().rounded(px(8.))
                .border_1().border_color(p.divider).bg(p.sidebar_bg).text_color(p.text_tertiary).text_size(px(12.)).cursor_text()
                .child(Icon::new(L::Search).size(px(15.))).child(div().flex_1().truncate().child(t!("Tüm dosyalarda ara")))
                .child(div().px_1().bg(p.tile_bg).rounded_sm().text_size(px(10.)).child("Ctrl F"))
                .on_click(cx.listener(|ws, _, w, cx| { ws.enter_search(w, cx); ws.search_everywhere = true; }))))
            .child(button("studio-split", L::Columns2, t!("Böl"), p)
                .when(self.tabs[self.active].right.is_some(), |d| d.bg(p.selection).text_color(p.accent))
                .on_click(cx.listener(|ws, _, w, cx| ws.toggle_dual_pane(w, cx))))
            .child(button("studio-details", L::PanelRight, t!("İncele"), p)
                .when(self.studio_inspector_visible(cx), |d| d.bg(p.selection).text_color(p.accent))
                .on_click(cx.listener(|ws, _, _, cx| {
                    if ws.studio.panel != 0 { ws.studio.panel = 0; ws.preview_open = true; cx.notify(); }
                    else { ws.toggle_preview(cx); }
                }))).into_any_element()
    }

    fn studio_menu(&mut self, menu: BarMenu, w: &mut Window, cx: &mut Context<Self>) {
        let pos = w.mouse_position();
        self.with_tab(cx, |v, cx| v.show_bar_menu(menu, pos, w, cx));
    }

    pub(in crate::workspace) fn studio_header(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let v = self.active_tab().read(cx);
        let home = matches!(v.location(), Location::Home);
        if matches!(v.location(), Location::Settings) { return div().into_any_element(); }
        let title = match v.location() {
            Location::Tag(id) if Some(*id) == crate::tags::favorites(cx) => t!("Favoriler").to_string(),
            _ if v.studio_recent() => t!("Son kullanılanlar").to_string(),
            _ => v.title(cx),
        };
        let grid = v.view_mode == ViewMode::Grid && v.grid_style == GridStyle::Tiles;
        let list = v.view_mode == ViewMode::Details;
        let folder = v.location().path().is_some();
        let wide = self.viewport_w >= 1160. || (!self.preview_open && self.viewport_w > 640.);
        let split = self.tabs[self.active].right.is_some();
        let shelf = self.shelf_open;
        let pad = (self.viewport_w * 0.021).clamp(18., 36.);
        h_flex().h(px(74.)).w_full().flex_shrink_0().px(px(pad)).gap_2().bg(p.content_bg)
            .child(h_flex().id("studio-title").flex_1().min_w_0().gap_2().cursor_pointer()
                .child(div().flex_shrink_1().min_w_0().truncate().text_size(px(24.)).font_weight(FontWeight::SEMIBOLD).child(title))
                .child(Icon::new(L::ChevronDown).size(px(14.)).text_color(p.text_secondary))
                .on_click(cx.listener(|ws, _, _, cx| ws.studio_panel(6, cx))))
            .when(home, |d| d.child(chip("studio-setup", t!("Hızlı kurulum"), false, p)
                .on_click(cx.listener(|ws, _, _, cx| ws.with_tab(cx, |v, cx| v.studio_home(false, true, cx))))))
            .when(!home, |d| d
                .when(folder, |d| d.child(button("studio-new", L::Plus, t!("Yeni"), p).w(px(if wide { 76. } else { 32. })).h(px(32.))
                    .bg(p.text).text_color(p.content_bg).hover(|s| s.bg(p.text_secondary))
                    .when(wide, |d| d.child(t!("Yeni"))).on_click(cx.listener(|ws, _, w, cx| ws.studio_menu(BarMenu::New, w, cx)))))
                .child(div().h(px(16.)).w(px(1.)).bg(p.divider))
                .child(button("studio-sort", L::ArrowDownWideNarrow, t!("Sırala"), p).w(px(if wide { 65. } else { 30. }))
                    .when(wide, |d| d.child(t!("Sırala"))).on_click(cx.listener(|ws, _, w, cx| ws.studio_menu(BarMenu::Sort, w, cx))))
                .child(h_flex().bg(p.tile_bg).rounded(px(8.)).p(px(3.))
                    .child(button("studio-grid", L::LayoutGrid, t!("Izgara"), p).h(px(26.)).when(grid, |d| d.bg(p.pressed))
                        .on_click(cx.listener(|ws, _, _, cx| ws.with_tab(cx, |v, cx| v.set_layout(ViewMode::Grid, GridStyle::Tiles, cx)))))
                    .child(button("studio-list", L::List, t!("Liste"), p).h(px(26.)).when(list, |d| d.bg(p.pressed))
                        .on_click(cx.listener(|ws, _, _, cx| ws.with_tab(cx, |v, cx| v.set_view_mode(ViewMode::Details, cx)))))
                    .child(button("studio-view", L::PanelLeft, t!("Görünüm"), p).h(px(26.))
                        .on_click(cx.listener(move |ws, _, w, cx| ws.studio_menu(BarMenu::View { dual: split, shelf }, w, cx))))))
            .into_any_element()
    }

    pub(in crate::workspace) fn studio_footer(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let v = self.active_tab().read(cx);
        let (selected, _, _) = v.selection_summary();
        let path = v.location().path().map(Path::to_path_buf);
        let zoom = v.layout_size().filter(|_| !matches!(v.location(), Location::Home | Location::Settings));
        let shelf = self.shelf.read(cx).count();
        h_flex().h(px(40.)).px(px(20.)).gap(px(12.)).bg(p.card_bg).border_t_1().border_color(p.divider)
            .flex_shrink_0().text_size(px(12.)).text_color(p.text_secondary)
            .child(button("studio-footer-shelf", L::Layers, t!("Raf"), p).w_auto().px_1().child(t!("Raf"))
                .when(shelf > 0, |d| d.child(div().bg(p.tile_bg).rounded_sm().px_1().child(shelf.to_string())))
                .on_click(cx.listener(|ws, _, _, cx| ws.toggle_shelf(cx))))
            .child(div().w(px(1.)).h(px(15.)).bg(p.divider))
            .child(div().flex_1().min_w_0().truncate().text_color(p.text_tertiary)
                .when(v.item_count() != 0, |d| d.child(format!("{} {}  ·  {selected} {}", v.item_count(), t!("öğe"), t!("seçili")))))
            .when_some(zoom, |d, z| d.child(h_flex().gap(px(4.))
                .child(button("studio-minus", L::Minus, t!("Uzaklaştır"), p)
                    .on_click(cx.listener(|ws, _, _, cx| ws.with_tab(cx, |v, cx| v.zoom(-1, cx)))))
                .child(h_flex().id("studio-zoom").h(px(24.)).cursor_pointer().relative()
                    .child(div().w(px(64.)).h(px(3.)).rounded_full().bg(p.text_tertiary))
                    .child(div().absolute().left(px(z.min(7) as f32 * 8.)).size(px(14.)).rounded_full().bg(p.accent))
                    .children((0usize..8).map(|i| div().id(("zoom-stop", i)).absolute().left(px(i as f32 * 8.)).w(px(8.)).h_full()
                        .on_click(cx.listener(move |ws, _, _, cx| ws.with_tab(cx, |v, cx| v.set_layout_size(i as u8, cx))))))
                    .on_drag(Zoom, |_, _, _, cx| cx.new(|_| ResizeGhost))
                    .on_drag_move(cx.listener(|ws, ev: &DragMoveEvent<Zoom>, _, cx| {
                        let at = f32::from(ev.event.position.x - ev.bounds.left());
                        ws.with_tab(cx, |v, cx| v.set_layout_size((at / 9.).round().clamp(0., 7.) as u8, cx))
                    })))
                .child(button("studio-plus", L::Plus, t!("Yakınlaştır"), p)
                    .on_click(cx.listener(|ws, _, _, cx| ws.with_tab(cx, |v, cx| v.zoom(1, cx)))))))
            .when_some(path, |d, path| d.child(div().w(px(1.)).h(px(15.)).bg(p.divider))
                .child(button("studio-term", L::SquareChevronRight, "Inalterm", p).w_auto().px_2().child("Inalterm")
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        let dir = path.clone();
                        ws.studio_job(move || launch_terminal(&dir), cx);
                    }))))
            .into_any_element()
    }
}
