//! Studio window chrome. All navigation, menus and transfers belong to the current Workspace.
use super::*;
use crate::ctx_menu::BarMenu;

#[derive(Clone)]
struct Zoom;

fn button(id: &'static str, icon: L, label: &'static str, p: &Palette) -> Stateful<Div> {
    let hover = if id == "studio-new" { p.text_secondary } else { p.hover };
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

fn section(key: &'static str, title: &'static str, p: &Palette, settings: &Settings) -> (Div, bool) {
    let expanded = !settings.sidebar_section_folded(key);
    let (hover, text, ring) = (p.hover, p.text_secondary, p.accent);
    let toggle = h_flex().id(ElementId::Name(format!("studio-fold-{key}").into()))
        .tab_index(0).role(Role::Button).aria_label(title).aria_expanded(expanded)
        .flex_1().min_w_0().h_full().gap(px(12.)).px(px(11.)).rounded(px(8.)).cursor_pointer()
        .border_1().border_color(gpui_kit::transparent_black()).focus_visible(move |s| s.border_color(ring))
        .text_color(p.text_tertiary).text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD)
        .hover(move |s| s.bg(hover).text_color(text))
        .child(Icon::new(if expanded { L::ChevronDown } else { L::ChevronRight }).size(px(16.)).flex_shrink_0())
        .child(div().flex_1().min_w_0().truncate().child(title.to_uppercase()))
        .on_click(move |_, _, cx| crate::settings::update(cx, |s| s.toggle_sidebar_section(key)));
    // The pin action is a sibling of the toggle so adding a folder never folds the section.
    (h_flex().w_full().h(px(32.)).mt(px(11.)).flex_shrink_0().child(toggle), expanded)
}

// The filename, type chooser and dialog actions share the space beside the rail.
// Float it when docking would push Open or Cancel outside the dialog.
fn rail_fits(width: f32, rail: f32, tabs: f32, picker: bool) -> bool {
    main_sidebar_visible(true, false, width, rail, tabs) && (!picker || width - rail - tabs >= 600.)
}

#[cfg(test)]
mod picker_tests {
    use super::{main_sidebar_visible, rail_fits};

    #[test]
    fn picker_rail_leaves_room_for_dialog_actions() {
        assert!(!rail_fits(640., 188., 0., true));
        assert!(rail_fits(788., 188., 0., true));
        assert!(rail_fits(1100., 188., 0., true));
        assert_eq!(rail_fits(640., 188., 0., false), main_sidebar_visible(true, false, 640., 188., 0.));
    }
}

impl Workspace {
    pub(in crate::workspace) fn studio_active(&self, cx: &App) -> bool {
        self.compact.is_none() && cx.global::<Settings>().studio_view
    }

    pub(in crate::workspace) fn studio_rail_fits(&self, tabs: f32) -> bool {
        rail_fits(self.viewport_w, self.studio_rail_width(), tabs, self.is_picker())
    }

    pub(in crate::workspace) fn studio_rail_width(&self) -> f32 { (self.viewport_w * 0.158).clamp(188., 244.).round() }

    pub(in crate::workspace) fn studio_left(&self, cx: &App) -> f32 {
        let s = cx.global::<Settings>();
        let tabs = if s.vertical_tabs && !self.is_picker() { vertical_tabs_layout(s.vertical_tabs_width, s.vertical_tabs_collapsed, self.viewport_w).0 } else { 0. };
        if self.studio_active(cx) && self.sidebar_open && self.studio_rail_fits(tabs) {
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
        self.studio.floating_rail = false;
        if !matches!(self.active_tab().read(cx).location(), Location::Home) { self.navigate(Location::Home, window, cx); }
        self.with_tab(cx, |v, cx| v.studio_home(recent, false, cx));
        self.studio.panel = 0;
        cx.notify();
    }

    pub(in crate::workspace) fn studio_rail(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let v = self.active_tab().read(cx);
        let cur = v.location().clone();
        let recent = v.studio_recent();
        let settings = cx.global::<Settings>();
        let (pin_heading, show_pins) = section("pinned", t!("Sabitlenenler"), p, settings);
        let (drive_heading, show_drives) = section("drives", t!("Sürücüler"), p, settings);
        let (place_heading, show_places) = section("places", t!("Yerler"), p, settings);
        let (tag_heading, show_tags) = section("tags", t!("Etiketler"), p, settings);
        let entries = self.places.read(cx);
        let pins = if show_pins { entries.pinned.clone() } else { Vec::new() };
        let places = if show_places { entries.user_folders.clone() } else { Vec::new() };
        let drives = if show_drives { entries.drives.clone() } else { Vec::new() };
        let favorites = crate::tags::favorites(cx);
        let tags = if show_tags { cx.global::<crate::tags::Tags>().0.defs.clone() } else { Vec::new() };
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
            .child(pin_heading.id("studio-pinned")
                .on_drop(cx.listener(|ws, paths: &ExternalPaths, _, cx| ws.pin_dropped(paths, cx)))
                .on_drop(cx.listener(|ws, b: &bookmarks_bar::BookmarkDrag, _, cx| ws.pin_bookmark(b, cx)))
                .when_some(here, |d, path| d.child(button("studio-pin", L::Plus, t!("Sabitle"), p)
                    .on_click(cx.listener(move |ws, _, _, cx| ws.set_pinned(path.clone(), true, cx))))));
        let accent = p.accent;
        for (i, pin) in pins.into_iter().enumerate() {
            let name = places::pin_title(&pin);
            let drag = PinDrag { ix: i, path: pin.path.clone(), title: name.clone().into() };
            let target = Location::Path(pin.path.clone());
            let active = target == cur;
            // The index positions the drop line. Resolve both pins by path when the drop lands.
            rows = rows.child(div().id(("studio-pin-wrap", i)).flex_shrink_0().w_full()
                .on_drag(drag, |d: &PinDrag, _, _, cx| cx.new(|_| d.clone()))
                .drag_over::<PinDrag>(move |s, d, _, _| {
                    if d.ix < i { s.border_b_2().border_color(accent) }
                    else if d.ix > i { s.border_t_2().border_color(accent) }
                    else { s }
                })
                .on_drop(cx.listener(move |ws, d: &PinDrag, _, cx| ws.move_sidebar_pin(Some(&d.path), Some(&pin.path), cx)))
                .child(self.sidebar_item_with_shell_icon(("studio-pin-row", i).into(), pin.icon, if active { accent } else { p.text_tertiary },
                    name, target, active, true, None, p, cx, &[], pin.shell_icon.as_deref())));
        }
        rows = rows.child(drive_heading);
        for (i, drive) in drives.into_iter().enumerate() {
            let target = Location::Path(drive.root.clone());
            let used = drive.used_fraction().clamp(0., 1.);
            let low = used >= 0.9;
            let capacity = if drive.total == 0 {
                t!("Kullanılamıyor").to_owned()
            } else {
                let free = rf_core::format::size(drive.free);
                if self.studio_rail_width() >= 220. {
                    crate::rtl::capacity_line(&free, t!("boş"), &rf_core::format::size(drive.total))
                } else {
                    format!("{free} {}", t!("boş"))
                }
            };
            let meter = Some(v_flex().w_full().gap(px(4.)).py(px(3.)).font_weight(FontWeight::NORMAL)
                .when(drive.total > 0, |d| d.child(div().w_full().h(px(3.)).rounded_full().bg(p.divider)
                    .child(div().h_full().rounded_full().bg(if low { p.danger } else { p.text_tertiary }).w(relative(used)))))
                .child(div().truncate().text_size(px(11.)).line_height(px(14.))
                    .text_color(if low { p.danger } else { p.text_secondary }).child(capacity)).into_any_element());
            rows = rows.child(self.sidebar_item(("studio-drive", i).into(), L::HardDrive, p.text_tertiary,
                places::drive_name(&drive), target.clone(), target == cur, false, meter, p, cx, &[]));
        }
        rows = rows.child(place_heading);
        for (i, (kind, place)) in places.into_iter().enumerate() {
            let target = Location::Path(place.path);
            rows = rows.child(self.sidebar_item_with_shell_icon(("studio-place", i).into(), places::known_icon(kind), p.text_tertiary,
                crate::i18n::td(&place.title).to_string(), target.clone(), target == cur, false, None, p, cx, &[], place.shell_icon.as_deref()));
        }
        if show_places {
            rows = rows.child(self.sidebar_item("studio-bin".into(), L::Trash, p.text_tertiary, t!("Geri Dönüşüm Kutusu").into(),
                Location::RecycleBin, cur == Location::RecycleBin, false, None, p, cx, &[]));
        }
        rows = rows.child(tag_heading);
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
                .child(button("studio-hide", L::PanelLeftClose, t!("Kenar çubuğu"), p)
                    .on_click(cx.listener(|ws, _, _, cx| {
                        if ws.studio.floating_rail {
                            ws.studio.floating_rail = false;
                            cx.notify();
                        } else {
                            crate::settings::update(cx, |s| s.sidebar_open = false);
                        }
                    }))))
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
            .when(!self.is_picker(), |d| d.child(button("studio-split", L::Columns2, t!("Böl"), p)
                .when(self.tabs[self.active].right.is_some(), |d| d.bg(p.selection).text_color(p.accent))
                .on_click(cx.listener(|ws, _, w, cx| ws.toggle_dual_pane(w, cx)))))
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

    pub(in crate::workspace) fn studio_header(&self, width: f32, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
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
        let wide = width >= 640.;
        let reason = v.studio_adaptive_reason();
        let adaptive_available = matches!(v.location(), Location::Path(_)) && !cx.global::<Settings>().sync_layout;
        let split = self.tabs[self.active].right.is_some();
        let shelf = self.shelf_open;
        let pad = if width < 520. { 10. } else { (self.viewport_w * 0.021).clamp(18., 36.) };
        h_flex().h(px(if wide { 66. } else { 54. })).w_full().min_w_0().flex_shrink_0().px(px(pad)).gap(px(6.)).bg(p.content_bg)
            .child(h_flex().id("studio-title").flex_1().min_w_0().gap_2().cursor_pointer()
                .child(div().flex_shrink_1().min_w_0().truncate().text_size(px(if wide { 23. } else { 18. })).font_weight(FontWeight::SEMIBOLD).child(title))
                .child(Icon::new(L::ChevronDown).size(px(14.)).text_color(p.text_secondary))
                .on_click(cx.listener(|ws, _, _, cx| ws.studio_panel(6, cx))))
            .when(home, |d| d.child(chip("studio-setup", t!("Hızlı kurulum"), false, p)
                .on_click(cx.listener(|ws, _, _, cx| ws.with_tab(cx, |v, cx| v.studio_home(false, true, cx))))))
            .when(!home, |d| d
                .when(folder, |d| d.child(button("studio-new", L::Plus, t!("Yeni"), p).w(px(if wide { 76. } else { 32. })).h(px(32.))
                    .bg(p.text).text_color(p.content_bg)
                    .when(wide, |d| d.child(t!("Yeni"))).on_click(cx.listener(|ws, _, w, cx| ws.studio_menu(BarMenu::New, w, cx)))))
                .when(adaptive_available, |d| d.child(button("studio-adaptive", L::Sparkles, reason.unwrap_or(t!("Uyarlanabilir düzen")), p)
                    .when(wide, |d| d.w_auto().px_2().child(t!("Uyarlanabilir")))
                    .when(reason.is_some(), |d| d.bg(p.selection).text_color(p.accent))
                    .on_click(cx.listener(|ws, _, _, cx| ws.with_tab(cx, |v, cx| v.studio_use_adaptive(cx))))))
                .child(button("studio-sort", L::ArrowUpDown, t!("Sırala"), p).w_auto().px_2().bg(p.tile_bg)
                    .child(t!("Sırala")).when(wide, |d| d.child(Icon::new(L::ChevronDown).size(px(12.))))
                    .on_click(cx.listener(|ws, _, w, cx| ws.studio_menu(BarMenu::Sort, w, cx))))
                .child(button("studio-view", L::LayoutPanelLeft, t!("Dosya görünümü"), p).w_auto().px_2().bg(p.tile_bg)
                    .child(t!("Dosya görünümü")).when(wide, |d| d.child(Icon::new(L::ChevronDown).size(px(12.))))
                    .on_click(cx.listener(move |ws, _, w, cx| ws.studio_menu(BarMenu::View { dual: split, shelf }, w, cx))))
                .when(width >= 490., |d| d.child(h_flex().flex_shrink_0().bg(p.tile_bg).rounded(px(8.)).p(px(2.))
                    .child(button("studio-grid", L::LayoutGrid, t!("Izgara"), p).h(px(26.)).when(grid, |d| d.bg(p.pressed))
                        .on_click(cx.listener(|ws, _, _, cx| ws.with_tab(cx, |v, cx| v.set_layout(ViewMode::Grid, GridStyle::Tiles, cx)))))
                    .child(button("studio-list", L::List, t!("Liste"), p).h(px(26.)).when(list, |d| d.bg(p.pressed))
                        .on_click(cx.listener(|ws, _, _, cx| ws.with_tab(cx, |v, cx| v.set_view_mode(ViewMode::Details, cx))))))))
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
