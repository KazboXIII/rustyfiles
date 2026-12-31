use super::*;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[path = "studio_folder_size.rs"]
mod folder_size;
use folder_size::Total;

pub(super) struct FolderMeasure {
    tab: EntityId,
    path: PathBuf,
    modified_ms: i64,
    attrs: u32,
    listed_name: Option<Arc<str>>,
    network: bool,
    bytes: Arc<AtomicU64>,
    total: Option<Total>,
}

impl FolderMeasure {
    fn label(&self) -> String {
        match self.total {
            Some(Total::Complete(n)) => format::size(n),
            Some(Total::Partial(n)) => format!("{} ({})", format::size(n), t!("Kısmi")),
            Some(Total::Unavailable) => t!("Kullanılamıyor").to_owned(),
            None => match self.bytes.load(Relaxed) {
                0 => t!("Hesaplanıyor…").to_owned(),
                n => format!("{} …", format::size(n)),
            },
        }
    }
}

// Size the element too. GPUI can otherwise take a portrait's width from
// the pane and give it a taller layout than its clipped parent.
fn picture_fit(width: f32, w: i32, h: i32) -> (f32, f32) {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let scale = (width / w).min(width * 1.4 / h);
    (w * scale, h * scale)
}

fn aspect_ratio(w: u32, h: u32) -> String {
    let (mut a, mut b) = (w, h);
    while b != 0 { (a, b) = (b, a % b); }
    format!("{}:{}", w / a, h / a)
}

fn palette_css(colors: &[u32]) -> String {
    let mut css = String::from(":root {\n");
    for (index, color) in colors.iter().enumerate() {
        css.push_str(&format!("  --color-{}: #{color:06X};\n", index + 1));
    }
    css.push('}');
    css
}

fn copy_button(id: &'static str, label: &'static str, text: String, p: &Palette) -> Stateful<Div> {
    h_flex().id(id).role(Role::Button).aria_label(label).cursor_pointer().flex_shrink_0()
        .h(px(25.)).px_1().gap_1().rounded_md().text_size(px(12.)).text_color(p.accent)
        .hover(|s| s.bg(p.hover)).active(|s| s.bg(p.pressed))
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx))
        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
        .child(Icon::new(L::Copy).size(px(13.)))
}

fn action(id: &'static str, icon: L, label: &'static str, p: &Palette) -> Stateful<Div> {
    let hover = p.pressed;
    h_flex().id(id).cursor_pointer().h(px(34.)).flex_shrink_0().gap(px(7.)).justify_center()
        .rounded(px(7.)).bg(p.tile_bg).border_1().border_color(p.divider).text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM).hover(move |s| s.bg(hover))
        .child(Icon::new(icon).size(px(15.)).text_color(p.text_secondary)).child(label)
}

impl Workspace {
    // Home uses an all-zero entry until the background stat returns. Its
    // placeholder flags are also unknown, so don't open it as a photo yet.
    pub(super) fn pending_home_file(&self, e: &rf_core::Entry, cx: &App) -> bool {
        e.attrs == 0 && e.size == 0 && e.modified_ms == 0 && matches!(self.active_tab().read(cx).location(), Location::Home)
    }

    pub(super) fn update_folder_measure(&mut self, target: Option<&(PathBuf, rf_core::Entry)>, cx: &mut Context<Self>) {
        let Some((path, e)) = target else { self.studio.folder_measure = None; return };
        let tab = self.active_tab().entity_id();
        let network = cx.global::<Settings>().folder_sizes_on_network;
        if self.studio.folder_measure.as_ref().is_some_and(|m| m.tab == tab && m.path == *path
            && m.modified_ms == e.modified_ms && m.attrs == e.attrs && m.network == network
            && m.listed_name.as_ref().is_none_or(|name| Arc::ptr_eq(name, &e.name))) { return }
        self.studio.folder_measure = None;
        if !cx.global::<Settings>().preview_folder_size_on_request || folder_size::skip(e.attrs) {
            self.start_inspector_measure(path.clone(), e, cx);
        }
    }

    fn current_measure(&mut self, request: &std::sync::Weak<AtomicU64>, cx: &App) -> Option<&mut FolderMeasure> {
        let scan = self.studio.folder_measure.as_ref()?;
        if !request.ptr_eq(&Arc::downgrade(&scan.bytes)) { return None }
        if !self.studio_active(cx) || self.studio.panel != 0 || self.tabs.get(self.active).is_none()
            || !self.studio_inspector_visible(cx) || self.active_tab().entity_id() != scan.tab
        {
            self.studio.folder_measure = None;
            return None;
        }
        self.studio.folder_measure.as_mut()
    }

    fn start_inspector_measure(&mut self, path: PathBuf, e: &rf_core::Entry, cx: &mut Context<Self>) {
        use futures::future::{select, Either};
        let network = cx.global::<Settings>().folder_sizes_on_network;
        let unavailable = folder_size::skip(e.attrs) || !path.is_absolute();
        // Refresh replaces the listing even when a deep edit left the root date unchanged.
        // Home synthesizes a new Entry on every frame, so only use listing identity elsewhere.
        let listed_name = (!matches!(self.active_tab().read(cx).location(), Location::Home)).then(|| e.name.clone());
        // Only the current selection owns the counter. A second visit to the
        // same path gets a different allocation, even with the same timestamp.
        let bytes = Arc::new(AtomicU64::new(0));
        let request = Arc::downgrade(&bytes);
        self.studio.folder_measure = Some(FolderMeasure {
            tab: self.active_tab().entity_id(), path: path.clone(), modified_ms: e.modified_ms, attrs: e.attrs, network,
            listed_name, bytes, total: unavailable.then_some(Total::Unavailable),
        });
        if unavailable { return }
        cx.spawn(async move |me, cx| {
            cx.background_executor().timer(Duration::from_millis(120)).await;
            if !me.update(cx, |ws, cx| ws.current_measure(&request, cx).is_some()).unwrap_or(false) { return }
            let token = request.clone();
            let mut work = cx.background_executor().spawn(async move {
                if token.strong_count() == 0 || (!network && rf_win::drives::is_network_path(&path)) {
                    return Total::Unavailable;
                }
                folder_size::measure(&path, &token)
            });
            let mut shown = 0;
            loop {
                let tick = cx.background_executor().timer(Duration::from_millis(120));
                let result = match select(&mut work, tick).await {
                    Either::Left((total, _)) => Some(total),
                    Either::Right(_) => None,
                };
                let keep = me.update(cx, |ws, cx| {
                    let Some(scan) = ws.current_measure(&request, cx) else { return false };
                    let bytes = scan.bytes.load(Relaxed);
                    if result.is_some() || bytes != shown {
                        scan.total = result;
                        shown = bytes;
                        cx.notify();
                    }
                    result.is_none()
                }).unwrap_or(false);
                if !keep { break }
            }
        }).detach();
    }

    pub(super) fn inspector(&self, path: PathBuf, e: rf_core::Entry, selection: Vec<PathBuf>, width: f32,
        p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let block = || v_flex().w_full().flex_shrink_0().py(px(16.)).border_b_1().border_color(p.divider);
        let heading = |s| div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(s);
        let row = |label, value: String| h_flex().h(px(29.)).w_full().gap_3().text_size(px(12.)).justify_between()
            .child(div().flex_shrink_0().text_color(p.text_tertiary).child(label))
            .child(div().min_w_0().truncate().child(value));
        let file = path.clone();
        let targets = if selection.is_empty() { vec![path.clone()] } else { selection };
        let tagged = targets.clone();
        let image = self.studio.picture.clone();
        let dimensions = image.as_ref().and_then(|im| im.dimensions).filter(|&(w, h)| w > 0 && h > 0);
        // Design files can report an enlarged embedded preview instead of the artboard.
        let preview_only = rf_win::design::is_design_ext(&e.ext);
        let file_size = if self.pending_home_file(&e, cx) {
            t!("Bilinmiyor").to_owned()
        } else { format::size(e.size) };
        let info = if e.is_dir() { t!("Klasör").to_owned() } else if e.ext.is_empty() { file_size.clone() } else {
            let mut info = e.ext.to_uppercase();
            if let Some((w, h)) = dimensions && !preview_only {
                let mp = f64::from(w) * f64::from(h) / 1_000_000.;
                if mp >= 0.1 { info.push_str(&format!("  ·  {mp:.1} MP")); }
                else { info.push(' '); info.push_str(t!("görsel dosyası")); }
            }
            format!("{info}  ·  {file_size}")
        };
        let visual = if let Some(im) = &image {
            let size = im.image.size(0);
            let (w, h) = picture_fit(width, size.width.0, size.height.0);
            h_flex().id("studio-picture").w_full().justify_center().cursor_pointer()
                .h(px(h)).flex_shrink_0().rounded(px(9.)).bg(p.tile_bg)
                .child(img(im.image.clone()).w(px(w)).h(px(h)).flex_shrink_0().object_fit(ObjectFit::Contain))
                .on_click(cx.listener(|ws, _, _, cx| ws.toggle_quick_look(cx))).into_any_element()
        } else {
            let folder = e.is_dir().then(|| self.images.update(cx, |cache, cx| {
                cache.shell_icon_ui(crate::image_cache::studio_pin_icon(None), 64, cx)
            })).flatten();
            let icon = match folder {
                Some(im) => img(im).size(px(64.)).object_fit(ObjectFit::Contain).into_any_element(),
                None if e.is_dir() => Icon::new(L::Folder).size(px(48.)).text_color(rgb(0xf2bf4a)).into_any_element(),
                None => Icon::new(L::Files).size(px(48.)).text_color(p.accent).into_any_element(),
            };
            h_flex().justify_center().bg(p.tile_bg).rounded(px(9.)).h(px(112.)).child(icon).into_any_element()
        };
        let mut hero = block().pt_0().child(visual)
            .child(h_flex().w_full().mt(px(14.)).gap_1().child(div().flex_1().min_w_0().truncate().text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD).child(title(&path))).child(crate::tags::star(path.clone(), cx)))
            .child(div().text_size(px(12.)).text_color(p.text_tertiary).mt_1().child(info));
        if targets.len() > 1 {
            hero = hero.child(hint(format!("{} {}", targets.len(), t!("seçili")), p));
        }
        hero = hero.child(h_flex().mt(px(19.)).gap_2().w_full()
            .child(action("studio-look", L::Maximize, t!("Hızlı bakış"), p).flex_1()
                .child(div().text_size(px(10.)).text_color(p.text_tertiary).rounded_sm().px_1().bg(p.divider).child("Space"))
                .on_click(cx.listener(|ws, _, _, cx| ws.toggle_quick_look(cx))))
            .child(action("studio-more", L::Ellipsis, "", p).w(px(36.))
                .on_click(cx.listener(|ws, _, _, cx| ws.studio_panel(6, cx)))));
        let mut facts = block().child(heading(t!("Ayrıntılar")).mb_1());
        facts = if !e.is_dir() {
            facts.child(row(t!("Boyut"), file_size))
        } else if let Some(scan) = &self.studio.folder_measure {
            facts.child(row(t!("Boyut"), scan.label()))
        } else {
            let folder = path.clone();
            let entry = e.clone();
            facts.child(h_flex().h(px(29.)).w_full().justify_between().text_size(px(12.))
                .child(div().text_color(p.text_tertiary).child(t!("Boyut")))
                .child(div().id("studio-measure").role(Role::Button).aria_label(t!("Boyutu hesapla"))
                    .cursor_pointer().text_color(p.accent).child(t!("Boyutu hesapla"))
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        ws.start_inspector_measure(folder.clone(), &entry, cx);
                        cx.notify();
                    }))))
        };
        if let Some((w, h)) = dimensions {
            let size = format!("{w} × {h}");
            if preview_only {
                facts = facts.child(row(t!("Önizleme boyutu"), size));
            } else {
                facts = facts.child(h_flex().h(px(29.)).w_full().justify_between().text_size(px(12.))
                    .child(div().min_w_0().truncate().text_color(p.text_tertiary).child(t!("Boyutlar")))
                    .child(copy_button("studio-dimensions", t!("Boyutları kopyala"), format!("{w}x{h}"), p).child(size)))
                    .child(row(t!("En boy oranı"), aspect_ratio(w, h)));
            }
        }
        if let Some(date) = chrono::DateTime::from_timestamp_millis(e.modified_ms).filter(|_| e.modified_ms > 0) {
            let local = date.with_timezone(&chrono::Local);
            facts = facts.child(row(t!("Değiştirilme"), local.format("%b %-d, %Y").to_string()))
                .child(row(t!("Saat"), local.format("%-I:%M %p").to_string()));
        }
        facts = facts.child(row(t!("Klasör"), path.parent().map(title).unwrap_or_default()))
            .child(h_flex().id("studio-path").mt_1().gap_2().h(px(25.)).cursor_pointer().text_color(p.accent).text_size(px(12.5))
                .child(Icon::new(L::Link).size(px(15.))).child(t!("Yolu kopyala"))
                .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(file.to_string_lossy().into_owned()))));
        let store = &cx.global::<crate::tags::Tags>().0;
        let favorite = crate::tags::favorites(cx);
        let mut chips = h_flex().w_full().flex_wrap().gap_1();
        for def in store.defs.iter().filter(|d| Some(d.id) != favorite && store.has(&path, d.id)) {
            chips = chips.child(h_flex().px_2().h(px(24.)).rounded(px(6.)).gap(px(6.)).bg(p.tile_bg)
                .child(div().size(px(7.)).rounded_full().bg(rgb(def.color)))
                .child(div().text_size(px(11.5)).child(crate::i18n::td(&def.name))));
        }
        let tags = block().gap_3().child(h_flex().justify_between().child(heading(t!("Etiketler")))
            .child(h_flex().id("studio-tag-add").size(px(25.)).justify_center().rounded_md().cursor_pointer().hover(|s| s.bg(p.hover))
                .child(Icon::new(L::Plus).size(px(15.)).text_color(p.text_secondary))
                .on_click(move |_, w, cx| {
                    let items = crate::tags::menu_items(&tagged, cx);
                    crate::fluent_menu::show(crate::fluent_menu::Menu { quick: vec![], items }, w.mouse_position(), w, cx);
                }))).child(chips);
        let mut body = v_flex().flex_shrink_0().w_full().child(hero).child(facts);
        if let Some(im) = &image && !im.colors.is_empty() {
            body = body.child(block().gap_2().child(h_flex().justify_between()
                .child(heading(t!("Renk paleti")).min_w_0().truncate())
                .child(copy_button("studio-css", t!("Paleti CSS değişkenleri olarak kopyala"), palette_css(&im.colors), p).child("CSS")))
                .child(h_flex().w_full().overflow_hidden().rounded(px(7.)).border_1().border_color(p.divider)
                    .children(im.colors.iter().copied().enumerate().map(|(i, color)| {
                        div().id(("sample", i)).h(px(32.)).flex_1().cursor_pointer().bg(rgb(color))
                            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(format!("#{color:06X}")).build(w, cx))
                            .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(format!("#{color:06X}"))))
                    }))));
        }
        let mut actions = v_flex().mt(px(20.)).gap_2()
            .child(action("studio-shelf-add", L::Layers, t!("Rafa ekle"), p).on_click(cx.listener(move |ws, _, _, cx| {
                ws.shelf.update(cx, |s, cx| s.add(targets.clone(), cx));
                cx.notify();
            })));
        if let Some(proof) = image {
            let held = self.studio.reference.as_ref().map(|r| &r.0);
            let ready = held.is_some_and(|other| other != &path);
            actions = actions.child(action("studio-compare", L::Columns2, t!("Görselleri karşılaştır"), p)
                .on_click(cx.listener(move |ws, _, _, cx| {
                    if ready { ws.studio.comparison = true; }
                    else {
                        ws.studio.reference = Some((path.clone(), proof.clone()));
                        ws.studio.wipe = 0.5;
                    }
                    cx.notify();
                })));
            if let Some(other) = held {
                actions = actions.child(hint(if ready { title(other) } else { t!("Karşılaştırmak için ikinci bir görsel seçin").to_string() }, p))
                    .child(chip("studio-clear-ref", t!("Referansı temizle"), false, p)
                        .on_click(cx.listener(|ws, _, _, cx| { ws.studio.reference = None; ws.studio.comparison = false; cx.notify(); })));
            }
        }
        body.child(tags).child(actions).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{aspect_ratio, palette_css, picture_fit};

    #[test]
    fn inspector_fits_both_axes_without_trimming_portraits_or_panoramas() {
        for (w, h) in [(1080, 1350), (1080, 1920), (400, 3200), (1200, 1200), (1920, 1080), (7000, 600)] {
            let (x, y) = picture_fit(300., w, h);
            assert!(x <= 300.01 && y <= 420.01);
            assert!((x / y - w as f32 / h as f32).abs() < 0.001);
            assert!((x - 300.).abs() < 0.01 || (y - 420.).abs() < 0.01);
        }
    }

    #[test]
    fn ratios_keep_the_image_orientation_and_exact_crop() {
        assert_eq!(aspect_ratio(3840, 2160), "16:9");
        assert_eq!(aspect_ratio(1080, 1350), "4:5");
        assert_eq!(aspect_ratio(512, 512), "1:1");
        assert_eq!(aspect_ratio(1921, 1080), "1921:1080");
    }

    #[test]
    fn css_pastes_as_a_rule_and_keeps_swatch_order_and_leading_zeroes() {
        assert_eq!(palette_css(&[0x0000ab, 0xc183fe, 0xffffff]),
            ":root {\n  --color-1: #0000AB;\n  --color-2: #C183FE;\n  --color-3: #FFFFFF;\n}");
    }
}
