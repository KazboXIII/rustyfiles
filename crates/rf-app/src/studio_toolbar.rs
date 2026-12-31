//! Studio uses the same actions for visible buttons and their overflow entries.
use super::*;
use crate::ctx_menu::BarMenu;
use crate::fluent_menu::{Item, Menu, MenuIcon};

type Run = fn(&mut Workspace, Point<Pixels>, &mut Window, &mut Context<Workspace>);

#[derive(Clone, Copy)]
struct Command {
    id: &'static str,
    icon: L,
    tip: &'static str,
    enabled: bool,
    active: bool,
    run: Run,
}

impl Command {
    fn new(id: &'static str, icon: L, tip: &'static str, enabled: bool, run: Run) -> Self {
        Self { id, icon, tip, enabled, active: false, run }
    }

    fn selected(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    fn item(self, at: Point<Pixels>, cx: &mut Context<Workspace>) -> Item {
        let ws = cx.entity().downgrade();
        let tip = crate::i18n::t_tip(self.tip);
        let mut item = Item::action(accessible_name(&tip), MenuIcon::Lucide(self.icon), move |w, cx| {
            let _ = ws.update(cx, |ws, cx| (self.run)(ws, at, w, cx));
        }).enabled(self.enabled);
        if let Some((_, key)) = tip.split_once("  (") {
            item = item.hint(key.trim_end_matches(')').to_owned());
        }
        item.checked(self.active)
    }

    fn button(self, layout: StudioLayout, p: &Palette, cx: &mut Context<Workspace>) -> AnyElement {
        let label = self.id == "studio-new" && layout.new_label;
        let tip = crate::i18n::t_tip(self.tip);
        let icon = || Icon::new(self.icon).size(px(16.)).into_any_element();
        #[cfg(target_os = "windows")]
        let picture = crate::icons::windows_theme_icon_glyph(self.icon)
            .map(|glyph| crate::icons::windows_theme_glyph(glyph, px(16.))).unwrap_or_else(icon);
        #[cfg(not(target_os = "windows"))]
        let picture = icon();
        let button = h_flex().id(self.id).relative().role(Role::Button).aria_label(accessible_name(&tip))
            .flex_shrink_0().justify_center().size(px(layout.button)).rounded(px(5.))
            .text_color(if self.enabled { p.text } else { p.text_tertiary })
            .when(self.active, |d| d.bg(p.selection).text_color(p.accent))
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
            .child(picture)
            .when(label, |d| d.w(px(StudioLayout::NEW_WIDTH)).gap(px(5.)).text_size(px(13.))
                .child(div().min_w_0().truncate().child(t!("Yeni")))
                .child(Icon::new(L::ChevronDown).size(px(11.)).text_color(p.text_secondary)));
        if !self.enabled { return button.into_any_element(); }
        // Anchor menus to actual button bounds, also after resizing or switching tab orientation.
        let anchor = std::rc::Rc::new(std::cell::Cell::new(Point::<Pixels>::default()));
        let reported = anchor.clone();
        button.cursor_pointer().hover(|s| s.bg(p.hover)).active(|s| s.bg(p.pressed))
            .child(canvas(move |b, _, _| reported.set(point(b.left(), b.bottom() + px(4.))), |_, _, _, _| ())
                .absolute().top_0().left_0().size_full())
            .on_click(cx.listener(move |ws, _, w, cx| (self.run)(ws, anchor.get(), w, cx)))
            .into_any_element()
    }
}

impl Workspace {
    pub(in crate::workspace) fn studio_layout(&self, cx: &App) -> StudioLayout {
        let s = cx.global::<Settings>();
        let tabs = if s.vertical_tabs && !self.is_picker() {
            vertical_tabs_layout(s.vertical_tabs_width, s.vertical_tabs_collapsed, self.viewport_w).0
        } else { 0. };
        let settings = s.toolbar_extra.iter().any(|k| k == "settings");
        let commands = self.studio.commands && !matches!(self.active_tab().read(cx).location(), Location::RecycleBin);
        StudioLayout::fit(self.viewport_w - tabs, self.is_picker(), commands, settings)
    }

    fn studio_menu(&mut self, menu: BarMenu, at: Point<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        self.with_tab(cx, |v, cx| v.show_bar_menu(menu, at, w, cx));
    }

    fn studio_actions(&self, cx: &App) -> (Vec<Command>, [Command; 3]) {
        use rf_win::fileops::Transfer;
        let v = self.active_tab().read(cx);
        let folder = v.location().path().is_some();
        let shell = matches!(v.location(), Location::Shell { .. });
        let selected = !v.selected.is_empty();
        let paste = (folder || shell) && rf_win::clipboard::can_paste();
        let mut left = vec![
            Command::new("studio-new", L::Plus, "Yeni öğe", folder, |ws, at, w, cx| ws.studio_menu(BarMenu::New, at, w, cx)),
            Command::new("cb-cut", L::Scissors, "Kes  (Ctrl+X)", selected, |ws, _, w, cx|
                ws.with_tab(cx, |v, cx| v.copy_to_clipboard(Transfer::Move, w, cx))),
            Command::new("cb-copy", L::Copy, "Kopyala  (Ctrl+C)", selected, |ws, _, w, cx|
                ws.with_tab(cx, |v, cx| v.copy_to_clipboard(Transfer::Copy, w, cx))),
            Command::new("cb-paste", L::ClipboardPaste, "Yapıştır  (Ctrl+V)", paste, |ws, _, w, cx|
                ws.with_tab(cx, |v, cx| v.paste(w, cx))),
            Command::new("cb-rename", L::TextCursorInput, "Yeniden adlandır  (F2)", selected && !shell, |ws, _, w, cx|
                ws.with_tab(cx, |v, cx| v.rename_selection(w, cx))),
            Command::new("cb-delete", L::Trash, "Sil  (Del)", selected, |ws, _, w, cx|
                ws.with_tab(cx, |v, cx| v.delete_selected(false, w, cx))),
        ];
        if !self.is_picker() {
            left.push(Command::new("studio-terminal", L::SquareChevronRight, "Terminalde aç", folder, |ws, _, _, cx| {
                if let Some(dir) = ws.active_tab().read(cx).location().path().map(Path::to_path_buf) {
                    ws.studio_job(move || launch_terminal(&dir), cx);
                }
            }));
            left.push(Command::new("studio-split", L::Columns2, "Çift panel  (Ctrl+Shift+D)", true,
                |ws, _, w, cx| ws.toggle_dual_pane(w, cx)).selected(self.tabs[self.active].right.is_some()));
        }
        let right = [
            Command::new("studio-search", L::Search, "Ara  (Ctrl+F)", true, |ws, _, w, cx| ws.enter_search(w, cx))
                .selected(self.search_mode),
            Command::new("studio-view", L::List, "Dosya görünümü", true, |ws, at, w, cx| {
                let view = BarMenu::View { dual: ws.tabs[ws.active].right.is_some(), shelf: ws.shelf_open };
                ws.studio_menu(view, at, w, cx);
            }),
            Command::new("studio-details", L::Info, "İncele", true, |ws, _, _, cx| {
                if ws.studio.panel != 0 { ws.studio.panel = 0; ws.preview_open = true; cx.notify(); }
                else { ws.toggle_preview(cx); }
            }).selected(self.studio.panel == 0 && self.studio_inspector_visible(cx)),
        ];
        (left, right)
    }

    pub(in crate::workspace) fn studio_buttons(&self, layout: StudioLayout, p: &Palette, cx: &mut Context<Self>)
        -> (Vec<AnyElement>, Vec<AnyElement>)
    {
        let (left, right) = self.studio_actions(cx);
        let before = left.into_iter().take(layout.left).map(|c| c.button(layout, p, cx)).collect();
        let mut after: Vec<_> = right.into_iter().take(layout.right).map(|c| c.button(layout, p, cx)).collect();
        after.push(Command::new("studio-more", L::Ellipsis, "Diğer", true, |ws, at, w, cx| {
            ws.studio_overflow(at, w, cx);
        }).selected(self.studio.panel != 0).button(layout, p, cx));
        (before, after)
    }

    fn studio_overflow(&self, at: Point<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        let layout = self.studio_layout(cx);
        let (left, right) = self.studio_actions(cx);
        let mut items: Vec<_> = left.into_iter().skip(layout.left).chain(right.into_iter().skip(layout.right))
            .map(|c| c.item(at, cx)).collect();
        if !items.is_empty() { items.push(Item::Separator); }
        let v = self.active_tab().read(cx);
        let folder = v.location().path().is_some();
        let home = matches!(v.location(), Location::Home);
        let sortable = can_sort_or_filter(v.location());
        let adaptive = matches!(v.location(), Location::Path(_)) && !cx.global::<Settings>().sync_layout;
        let automatic = v.studio_adaptive_reason().is_some();
        if sortable {
            items.push(Command::new("studio-sort", L::ArrowUpDown, "Sırala ve gruplandır", true,
                |ws, at, w, cx| ws.studio_menu(BarMenu::Sort, at, w, cx)).item(at, cx));
        }
        if adaptive {
            items.push(Command::new("studio-adaptive", L::Sparkles, "Uyarlanabilir düzen", true,
                |ws, _, _, cx| ws.with_tab(cx, |v, cx| v.studio_use_adaptive(cx))).selected(automatic).item(at, cx));
        }
        if home {
            items.push(Command::new("studio-setup", L::SlidersHorizontal, "Hızlı kurulum", true,
                |ws, _, _, cx| ws.with_tab(cx, |v, cx| v.studio_home(false, true, cx))).item(at, cx));
        }
        if folder {
            items.push(Command::new("studio-file-menu", L::FolderOpen, "Dosya komutları", true,
                |ws, at, w, cx| ws.studio_menu(BarMenu::More, at, w, cx)).item(at, cx));
        }
        for command in cx.global::<Settings>().toolbar_commands.clone() {
            let view = self.active_tab().downgrade();
            items.push(Item::action(command.menu_label().to_owned(), MenuIcon::Lucide(L::SquareTerminal), move |w, cx| {
                if let Some(view) = view.upgrade() {
                    let v = view.read(cx);
                    crate::quick_commands::run(command.clone(), v.current_dir(), v.selection_paths(), w, cx);
                }
            }));
        }
        items.push(Item::Separator);
        items.push(Command::new("studio-tools", L::Wrench, "Stüdyo araçları", true,
            |ws, _, _, cx| ws.studio_panel(6, cx)).item(at, cx));
        if !layout.settings {
            items.push(Command::new("studio-settings-menu", L::Settings, "Ayarlar", true,
                |ws, _, w, cx| ws.navigate(Location::Settings, w, cx)).item(at, cx));
        }
        crate::fluent_menu::show(Menu { quick: Vec::new(), items }, at, w, cx);
    }
}
