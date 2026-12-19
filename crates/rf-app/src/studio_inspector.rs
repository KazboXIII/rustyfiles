use super::*;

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
        let info = if e.is_dir() { t!("Klasör").to_owned() } else if e.ext.is_empty() { format::size(e.size) } else {
            let mut info = e.ext.to_uppercase();
            if let Some((w, h)) = dimensions && !preview_only {
                let mp = f64::from(w) * f64::from(h) / 1_000_000.;
                if mp >= 0.1 { info.push_str(&format!("  ·  {mp:.1} MP")); }
                else { info.push(' '); info.push_str(t!("görsel dosyası")); }
            }
            format!("{info}  ·  {}", format::size(e.size))
        };
        let mut hero = block().pt_0()
            .when_some(image.as_ref(), |d, im| d.child(div().id("studio-picture").w_full().relative().cursor_pointer()
                .h(px(width / 1.55)).rounded(px(9.)).overflow_hidden().bg(p.tile_bg)
                .child(img(im.image.clone()).size_full().rounded(px(9.)).object_fit(ObjectFit::Cover))
                .child(h_flex().absolute().bottom_2().right_2().size(px(24.)).rounded_md().justify_center().bg(rgba(0x00000088))
                    .child(Icon::new(L::Maximize).size(px(13.)).text_color(rgb(0xffffff))))
                .on_click(cx.listener(|ws, _, _, cx| ws.toggle_quick_look(cx)))))
            .when(image.is_none(), |d| d.child(h_flex().justify_center().bg(p.tile_bg).rounded(px(9.)).h(px(112.))
                .child(Icon::new(if e.is_dir() { L::Folder } else { L::Files }).size(px(48.)).text_color(p.accent))))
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
    use super::{aspect_ratio, palette_css};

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
