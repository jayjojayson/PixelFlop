//! Aufteilung des Fensters: Menü, Optionsleiste, Werkzeuge, Tabs, Paneele, Statusleiste und Startbild.

use crate::app::App;
use crate::commands::Cmd;
use crate::icons::{self, Icon};
use crate::lang::{loc, t};
use crate::theme::{BRAND, semibold, tk};
use crate::tools::{BREAKS, Tool};
use crate::widgets::{c32, icon_button, paint_icon_button, wordmark};
use eframe::egui::*;

/// Fläche eines Bereichs: angedockt oder, im Theme „modern“, schwebend.
pub fn area_frame(fill: Color32, outer: Margin) -> Frame {
    let k = tk();
    if k.gap > 0.0 {
        Frame::new().fill(fill).corner_radius(k.rad(1.0)).outer_margin(outer)
    } else {
        Frame::new().fill(fill)
    }
}

/// Hintergrund der Leinwand mit weichem Verlauf.
pub fn backdrop(p: &Painter, r: Rect) {
    let k = tk();
    let mut m = Mesh::default();
    for (q, c) in [(r.left_top(), k.view1), (r.right_top(), k.view1), (r.left_bottom(), k.view2), (r.right_bottom(), k.view2)] {
        m.colored_vertex(q, c);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 2, 3);
    p.add(m);
}

impl App {
    /// Startseite: Weder Bild noch Modell offen, auch nicht der Fotobereich.
    pub fn at_start(&self) -> bool {
        self.d().is_none() && self.m().is_none() && !self.pics.on
    }
    pub fn layout(&mut self, ui: &mut Ui) {
        let k = tk();
        let g = k.gap as i8;
        let line = |ui: &Ui, r: Rect, bottom: bool| {
            if k.lines {
                ui.painter().hline(r.x_range(), if bottom { r.max.y } else { r.min.y }, Stroke::new(1.0, k.border));
            }
        };
        ui.painter().rect_filled(ui.max_rect(), 0.0, k.bg);
        // Solange ein Dialog offen ist, darf nur er das Dokument ändern.
        let busy = self.dialog.is_some();

        let top = Panel::top("top").resizable(false).show_separator_line(false).exact_size((42.0 * k.density + 2.0 * k.gap * 0.6).round()).frame(area_frame(k.bar1, Margin { left: g, right: g, top: g, bottom: 0 })).show(ui, |ui| {
            if busy {
                ui.disable();
            }
            ui.horizontal_centered(|ui| {
                ui.add_space(12.0);
                let (r, _) = ui.allocate_exact_size(Vec2::splat(24.0 * k.density.max(0.92)), Sense::hover());
                icons::logo(ui.painter(), r);
                wordmark(ui, 15.0);
                ui.add_space(10.0);
                let right = self.top_right(ui);
                // Auf der Startseite steht noch nicht fest, welches Menü passt.
                if !self.at_start() && (self.set.window_menu || !pixelflop_sys::HAS_MENU) {
                    // In schmalen Fenstern rollt das Menü, statt unter die Knöpfe rechts zu laufen.
                    let r = ui.available_rect_before_wrap();
                    let r = r.with_max_x((right - 8.0).max(r.min.x));
                    let mut ui = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::left_to_right(Align::Center)));
                    ScrollArea::horizontal().scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden).show(&mut ui, |ui| self.menu_bar(ui));
                }
            });
        });
        line(ui, top.response.rect, true);
        let cad = self.m().is_some();
        if self.d().is_some() && !cad && !self.pics.on {
            let bar = Panel::top("options").resizable(false).show_separator_line(false).exact_size((40.0 * k.density + k.gap * 0.6).round()).frame(area_frame(k.bar2, Margin { left: g, right: g, top: g / 2, bottom: 0 })).show(ui, |ui| {
                if busy {
                    ui.disable();
                }
                ScrollArea::horizontal().auto_shrink(false).scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.add_space(10.0);
                        self.options_bar(ui);
                    });
                });
            });
            line(ui, bar.response.rect, true);
        }
        let st = Panel::bottom("status").resizable(false).show_separator_line(false).exact_size((26.0 * k.density + k.gap).round()).frame(area_frame(k.bar2, Margin { left: g, right: g, top: 0, bottom: g })).show(ui, |ui| self.status_bar(ui));
        line(ui, st.response.rect, false);
        if self.pics.on {
            return self.photos_layout(ui, busy);
        }
        if cad {
            return self.cad_layout(ui, busy);
        }
        if self.d().is_none() {
            CentralPanel::default().frame(Frame::new()).show(ui, |ui| self.welcome(ui));
            return;
        }
        if !self.ui.panels_hidden {
            Panel::left("tools").resizable(false).show_separator_line(k.lines).exact_size((46.0 * k.density + k.gap * 1.6).round()).frame(area_frame(k.panel, Margin { left: g, right: 0, top: g, bottom: g })).show(ui, |ui| {
                if busy {
                    ui.disable();
                }
                self.toolbox(ui);
            });
            if !self.panes().left.is_empty() {
                let w = self.set.panels.left_width;
                let s = Panel::left("side-left")
                    .resizable(true)
                    .show_separator_line(k.lines)
                    .default_size(w)
                    .size_range(200.0..=520.0)
                    .frame(if g > 0 { Frame::new().outer_margin(Margin { left: g, right: 0, top: g, bottom: g }) } else { Frame::new().fill(k.panel) })
                    .show(ui, |ui| {
                        if busy {
                            ui.disable();
                        }
                        ui.set_min_width(ui.available_width());
                        self.dock_column(ui, true);
                    });
                self.set.panels.left_width = s.response.rect.width().clamp(200.0, 520.0);
            }
            if !self.panes().right.is_empty() {
            let s = Panel::right("side")
                .resizable(true)
                .show_separator_line(k.lines)
                .default_size(self.set.sidebar)
                .size_range(240.0..=520.0)
                .frame(if g > 0 { Frame::new().outer_margin(Margin { left: 0, right: g, top: g, bottom: g }) } else { Frame::new().fill(k.panel) })
                .show(ui, |ui| {
                    if busy {
                        ui.disable();
                    }
                    ui.set_min_width(ui.available_width());
                    self.dock_column(ui, false);
                });
            self.set.sidebar = s.response.rect.width().clamp(240.0, 520.0);
            }
        }
        if self.tl.open {
            let r = timeline_panel(self.d().is_some_and(|d| d.doc.motion.is_some()), k.gap).frame(area_frame(k.panel, Margin { left: g, right: g, top: g, bottom: 0 })).show(ui, |ui| {
                if busy {
                    ui.disable();
                }
                self.timeline_ui(ui);
            });
            line(ui, r.response.rect, false);
        }
        let area = ui.available_rect_before_wrap();
        CentralPanel::default().frame(Frame::new().outer_margin(Margin::same(g))).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_enabled_ui(!busy, |ui| self.tabs(ui));
            self.work_area(ui);
        });
        if !self.ui.panels_hidden {
            let ctx = ui.ctx().clone();
            self.docks_ui(&ctx, area, busy);
        }
    }

    /// Knöpfe am rechten Rand; gibt an, wo sie links beginnen.
    fn top_right(&mut self, ui: &mut Ui) -> f32 {
        // Eigene Fläche, damit der Inhalt die Leiste nicht über den Rand hinaus verbreitert.
        let area = ui.max_rect();
        let mut ui = ui.new_child(UiBuilder::new().max_rect(area).layout(Layout::right_to_left(Align::Center)));
        {
            let ui = &mut ui;
            ui.add_space(10.0);
            let mut go = None;
            if icon_button(ui, Icon::Settings, 28.0, false, &Cmd::Prefs.name()).clicked() {
                go = Some(Cmd::Prefs);
            }
            if icon_button(ui, Icon::Search, 28.0, false, &format!("{} ({})", t("Befehl suchen", "Find command"), Cmd::Palette.shortcut_text())).clicked() {
                go = Some(Cmd::Palette);
            }
            if icon_button(ui, Icon::Magic, 28.0, self.help.open, &format!("{} ({})", Cmd::X(crate::more::Extra::Assistant).name(), Cmd::X(crate::more::Extra::Assistant).shortcut_text())).clicked() {
                go = Some(Cmd::X(crate::more::Extra::Assistant));
            }
            // Direkt neben den festen Knöpfen, damit der Umschalter in jedem Bereich an derselben Stelle steht.
            ui.add_space(6.0);
            self.space_switch(ui);
            ui.add_space(6.0);
            self.update_badge(ui);
            let steps = match self.m() {
                Some(d) => Some(d.can_undo()),
                None => self.d().map(|d| (d.hist.can_undo(), d.hist.can_redo())),
            };
            if let Some((u, r)) = steps {
                for (on, i, c) in [(r, Icon::Redo, Cmd::Redo), (u, Icon::Undo, Cmd::Undo)] {
                    ui.add_enabled_ui(on, |ui| {
                        if icon_button(ui, i, 28.0, false, &format!("{} ({})", c.name(), c.shortcut_text())).clicked() {
                            go = Some(c);
                        }
                    });
                }
            }
            if let Some(c) = go {
                self.run(c);
            }
        }
        ui.min_rect().min.x
    }

    /// Umschalter zwischen Bildbearbeitung, Fotos und 3D, sobald etwas offen ist.
    fn space_switch(&mut self, ui: &mut Ui) {
        if self.docs.is_empty() && self.cad.docs.is_empty() && !self.pics.on || self.dialog.is_some() {
            return;
        }
        let k = tk();
        let on = if self.pics.on { 1 } else if self.m().is_some() { 2 } else { 0 };
        let names = [t("Bild", "Image"), t("Fotos", "Photos"), "3D"];
        let g = names.map(|n| ui.painter().layout_no_wrap(n.into(), semibold(12.0), Color32::PLACEHOLDER));
        let h = 26.0 * k.density;
        let (r, _) = ui.allocate_exact_size(vec2(g.iter().map(|g| g.size().x + 24.0).sum(), h), Sense::hover());
        ui.painter().rect(r, k.rad(0.8), k.panel3, Stroke::new(1.0, k.border), StrokeKind::Inside);
        let mut x = r.min.x;
        for (i, g) in g.into_iter().enumerate() {
            let b = Rect::from_min_size(pos2(x, r.min.y), vec2(g.size().x + 24.0, h));
            x = b.max.x;
            let cur = on == i;
            let tip = [t("Zur Bildbearbeitung", "To image editing"), t("Zu den Fotos", "To the photos"), t("Zum 3D-Bereich", "To the 3D area")][i];
            let s = ui.interact(b, ui.scope_id().with(("space", i)), Sense::click()).on_hover_text(tip);
            s.widget_info(|| WidgetInfo::selected(Role::Button, true, cur, tip));
            if cur {
                ui.painter().rect_filled(b.shrink(2.0), k.rad(0.65), k.soft);
            }
            ui.painter().galley_with_override_text_color(b.center() - g.size() / 2.0, g, if cur { k.accent2 } else if s.hovered() { k.text } else { k.muted });
            if s.clicked() && !cur {
                if i == 1 {
                    self.photos_on(true);
                } else if i == 2 && self.cad.docs.is_empty() {
                    self.cad_new();
                } else if i == 0 && self.docs.is_empty() && on != 1 {
                    self.dialog = Some(crate::dialogs::Dialog::new_doc(self));
                } else {
                    self.set_space(i == 2);
                }
            }
        }
    }

    /// Tabs für Bilder und 3D-Modelle.
    pub fn tabs(&mut self, ui: &mut Ui) {
        let k = tk();
        let h = 32.0 * k.density;
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        ui.painter().rect_filled(r, if k.gap > 0.0 { k.rad(0.9) } else { CornerRadius::ZERO }, k.bar2);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::left_to_right(Align::Center)));
        ui.spacing_mut().item_spacing.x = 0.0;
        let (mut close, mut pick) = (None, None);
        let cad = self.m().is_some();
        // Kommt das Bild aus „Fotos“, steht rechts der Weg zurück.
        if !cad && self.d().is_some_and(|d| d.photo.is_some()) {
            let c = Cmd::X(crate::more::Extra::PicsBack);
            let w = r.width().min(230.0);
            let mut right = ui.new_child(UiBuilder::new().max_rect(r.with_min_x(r.max.x - w).shrink2(vec2(6.0, 3.0))).layout(Layout::right_to_left(Align::Center)));
            let s = crate::widgets::primary(&mut right, &c.name()).on_hover_text(t("Legt die geänderte Fassung neben das Original und zeigt sie in „Fotos“. Das Original bleibt unverändert.", "Puts the changed version next to the original and shows it in Photos. The original stays unchanged."));
            let w = s.rect.width() + 16.0;
            ui = ui.new_child(UiBuilder::new().max_rect(r.with_max_x(r.max.x - w)).layout(Layout::left_to_right(Align::Center)));
            ui.spacing_mut().item_spacing.x = 0.0;
            if s.clicked() {
                return self.run(c);
            }
        }
        let both = !self.cad.docs.is_empty();
        let pics = self.docs.iter().enumerate().map(|(i, d)| ((false, i), format!("{} · {:.0} %", d.title, d.view.map_or(100.0, |v| v.zoom * 100.0)), d.title.clone(), d.dirty()));
        let list: Vec<_> = pics.chain(self.cad.docs.iter().enumerate().map(|(i, d)| ((true, i), crate::cad::cad_stem(&d.title), d.title.clone(), d.dirty()))).collect();
        ScrollArea::horizontal().scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden).show(&mut ui, |ui| {
            for (who, name, title, dirty) in list {
                let on = who == if cad { (true, self.cad.cur) } else { (false, self.cur) };
                let g = ui.painter().layout_no_wrap(name.clone(), FontId::proportional(12.0), if on { k.text } else { k.muted });
                // Das Symbol unterscheidet Bild und Modell, sobald beides vorkommen kann.
                let lead = if both { 34.0 } else { 14.0 };
                let (tr, resp) = ui.allocate_exact_size(vec2(g.size().x + 36.0 + lead, h), Sense::click());
                resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &name));
                let p = ui.painter();
                if on || resp.hovered() {
                    p.rect_filled(tr, if k.gap > 0.0 { k.rad(0.9) } else { CornerRadius::ZERO }, if on { k.panel } else { k.panel3.gamma_multiply(0.6) });
                }
                if on {
                    let u = Rect::from_min_max(pos2(tr.min.x + if k.gap > 0.0 { 12.0 } else { 0.0 }, tr.max.y - 2.0), pos2(tr.max.x - if k.gap > 0.0 { 12.0 } else { 0.0 }, tr.max.y));
                    if k.gradient { crate::widgets::h_gradient(p, u, &BRAND) } else { p.rect_filled(u, 0.0, k.accent); }
                }
                if both {
                    icons::paint(p, Rect::from_center_size(pos2(tr.min.x + 20.0, tr.center().y), Vec2::splat(14.0)), if who.0 { Icon::CadBox } else { Icon::Image }, if on { k.accent2 } else { k.muted });
                }
                p.galley(pos2(tr.min.x + lead, tr.center().y - g.size().y / 2.0), g, k.text);
                let xr = Rect::from_center_size(pos2(tr.max.x - 17.0, tr.center().y), Vec2::splat(20.0));
                let x = ui.interact(xr, resp.id.with("x"), Sense::click()).on_hover_text(t("Schließen", "Close"));
                let label = format!("{} {}", t("Schließen:", "Close:"), title);
                x.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
                if dirty && !x.hovered() {
                    ui.painter().circle_filled(xr.center(), 3.5, k.accent2);
                } else {
                    paint_icon_button(ui, xr, &x, Icon::Close, false);
                }
                if x.clicked() || resp.middle_clicked() {
                    close = Some(who);
                } else if resp.clicked() && !on {
                    pick = Some(who);
                }
            }
        });
        match pick {
            Some((true, i)) => {
                self.set_space(true);
                self.cad.cur = i;
            }
            Some((false, i)) => {
                self.finish_modes();
                self.set_space(false);
                self.cur = i;
                if self.tool == Tool::Crop {
                    self.start_crop();
                }
            }
            None => {}
        }
        match close {
            Some((true, i)) => self.cad_close(i),
            Some((false, i)) => self.close(i),
            None => {}
        }
    }

    fn toolbox(&mut self, ui: &mut Ui) {
        let k = tk();
        let groups: Vec<(usize, Vec<Tool>)> = self.tool_groups().into_iter().enumerate().filter(|g| !g.1.is_empty()).collect();
        let n = groups.len() as f32;
        // Bei niedrigen Fenstern rücken die Werkzeuge zusammen, bevor gescrollt wird.
        let breaks: &[usize] = if self.set.toolbar.is_none() { BREAKS } else { &[] };
        let free = ui.available_height() - 92.0 - breaks.len() as f32 * 7.0;
        let size = (free / n - 2.0).clamp(24.0, 34.0 * k.density);
        ScrollArea::vertical().scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.vertical_centered(|ui| {
                ui.add_space(6.0);
                for (gi, g) in groups {
                    let shown = self.group.get(&gi).copied().filter(|x| g.contains(x)).unwrap_or(g[0]);
                    let on = g.contains(&self.tool);
                    let key = if shown.key().is_empty() { String::new() } else { format!(" ({})", shown.key()) };
                    let (r, resp) = ui.allocate_exact_size(vec2(size + 4.0, size), Sense::click());
                    let name = shown.name();
                    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
                    if on && k.gradient {
                        crate::widgets::brand_rect(ui.painter(), r, k.rad(0.75), 0.95);
                        icons::paint(ui.painter(), r.shrink(size * 0.2), shown.icon(), Color32::WHITE);
                    } else if self.set.tool_colors {
                        if on || resp.hovered() {
                            ui.painter().rect_filled(r, k.rad(0.9), if on { k.soft } else { k.panel3 });
                        }
                        icons::paint_color(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(size * 0.62)), shown.icon(), icons::BLUE, 1.0);
                    } else {
                        paint_icon_button(ui, r, &resp, shown.icon(), on);
                    }
                    if g.len() > 1 {
                        let c = r.right_bottom() - vec2(4.0, 4.0);
                        ui.painter().add(Shape::convex_polygon(vec![c, c - vec2(4.0, 0.0), c - vec2(0.0, 4.0)], if on && k.gradient { Color32::WHITE } else { k.muted }, Stroke::NONE));
                    }
                    // Kurzer Klick wählt, langer oder rechter Klick öffnet die Gruppe.
                    let held = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.press_start_time().is_some_and(|s| i.time - s > 0.35));
                    if resp.is_pointer_button_down_on() {
                        ui.ctx().request_repaint_after_secs(0.1);
                    }
                    let id = Popup::default_response_id(&resp);
                    if g.len() > 1 && (resp.secondary_clicked() || held) && !Popup::is_id_open(ui.ctx(), id) {
                        Popup::open_id(ui.ctx(), id);
                    }
                    if resp.clicked() && !Popup::is_id_open(ui.ctx(), id) {
                        self.set_tool(shown);
                    }
                    let resp = resp.on_hover_ui(|ui| {
                        ui.label(RichText::new(format!("{name}{key}")).strong());
                        ui.label(RichText::new(shown.tip()).size(11.5).color(k.muted));
                    });
                    Popup::from_response(&resp).id(id).open_memory(None).align(RectAlign::RIGHT_START).gap(6.0).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                        ui.set_min_width(190.0);
                        for x in &g {
                            let (r, s) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                            let on = *x == self.tool;
                            s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, x.name()));
                            if on || s.hovered() {
                                ui.painter().rect_filled(r, k.rad(0.6), if on { k.soft } else { k.panel3 });
                            }
                            let at = Rect::from_center_size(r.left_center() + vec2(16.0, 0.0), Vec2::splat(18.0));
                            if self.set.tool_colors {
                                icons::paint_color(ui.painter(), at, x.icon(), icons::BLUE, 1.0);
                            } else {
                                icons::paint(ui.painter(), at, x.icon(), if on { k.accent2 } else { k.text });
                            }
                            ui.painter().text(r.left_center() + vec2(34.0, 0.0), Align2::LEFT_CENTER, x.name(), FontId::proportional(12.5), k.text);
                            ui.painter().text(r.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, x.key(), FontId::proportional(11.5), k.muted);
                            if s.clicked() {
                                self.set_tool(*x);
                                ui.close();
                            }
                        }
                    });
                    if breaks.contains(&gi) {
                        let (r, _) = ui.allocate_exact_size(vec2(size - 6.0, 5.0), Sense::hover());
                        ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, k.border2.gamma_multiply(0.7)));
                    }
                }
                ui.add_space(6.0);
                self.color_wells(ui);
                if self.set.simple {
                    return;
                }
                let quick = self.d().is_some_and(|d| d.quick);
                if icon_button(ui, Icon::QuickMask, 28.0, quick, &format!("{} (Q)", Cmd::QuickMask.name())).clicked() {
                    self.run(Cmd::QuickMask);
                }
                ui.add_space(4.0);
            });
        });
    }

    /// Vorder- und Hintergrundfarbe wie gewohnt überlappend.
    fn color_wells(&mut self, ui: &mut Ui) {
        let k = tk();
        let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
        let rb = Rect::from_min_size(r.min + vec2(14.0, 14.0), Vec2::splat(21.0));
        let rf = Rect::from_min_size(r.min + vec2(1.0, 1.0), Vec2::splat(21.0));
        for (rr, back) in [(rb, true), (rf, false)] {
            let c = if back { self.bg } else { self.fg };
            let name = if back { t("Hintergrundfarbe", "Background color") } else { t("Vordergrundfarbe", "Foreground color") };
            let s = ui.interact(rr, ui.scope_id().with(("well", back)), Sense::click()).on_hover_text(name);
            s.widget_info(|| WidgetInfo::labeled(Role::ColorWell, true, name));
            ui.painter().rect(rr, 4.0, c32(c), Stroke::new(1.5, if s.hovered() { k.accent } else { k.panel2 }), StrokeKind::Outside);
            ui.painter().rect_stroke(rr, 4.0, Stroke::new(1.0, k.border2), StrokeKind::Inside);
            Popup::from_toggle_button_response(&s).align(RectAlign::RIGHT_END).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ui.set_width(230.0);
                ui.label(RichText::new(name).font(semibold(12.0)));
                let v = if back { &mut self.bg } else { &mut self.fg };
                crate::panels::color::picker(ui, v, 150.0, false);
            });
        }
        let sw = Rect::from_min_size(r.min + vec2(24.0, 0.0), Vec2::splat(12.0));
        let s = ui.interact(sw, ui.scope_id().with("swap"), Sense::click()).on_hover_text(t("Farben tauschen (X)", "Swap colors (X)"));
        icons::paint(ui.painter(), sw, Icon::Swap, if s.hovered() { k.text } else { k.muted });
        if s.clicked() {
            std::mem::swap(&mut self.fg, &mut self.bg);
        }
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        let k = tk();
        ui.horizontal_centered(|ui| {
            ui.add_space(12.0);
            let small = |s: String| RichText::new(s).size(11.5).color(k.muted);
            if self.pics.on {
                return self.photo_status(ui);
            }
            if let Some(s) = self.cad_status() {
                ui.label(small(s));
                crate::widgets::vline(ui);
                if self.work_ui(ui) {
                } else if let Some(b) = self.busy.first() {
                    ui.add(Spinner::new().size(13.0).color(k.accent2));
                    ui.label(small(format!("{b} …")));
                } else {
                    let at = if matches!(self.m().map(|d| &d.mode), Some(crate::cad::Mode::Sheet(_))) { crate::mouse::Place::Sheet } else { crate::mouse::Place::Model };
                    let s = crate::mouse::help(at, true).replace('\n', "   ·   ");
                    ui.add(Label::new(small(s)).truncate());
                }
                return;
            }
            let Some(d) = self.d() else {
                ui.label(small(format!("PixelFlop {}", env!("CARGO_PKG_VERSION"))));
                return;
            };
            let (w, h, dpi, z) = (d.doc.width, d.doc.height, d.doc.dpi, d.view.map_or(1.0, |v| v.zoom));
            let c = &d.doc.color;
            let mut color = format!("{}/{} · {}", loc(c.mode.title(crate::lang::de())), d.doc.depth, c.profile().name);
            if let Some(tab) = &d.doc.color.table {
                color = if tab.bitmap { "Bitmap".into() } else { format!("{} · {} {}", t("Indiziert", "Indexed"), tab.colors.len(), t("Farben", "colors")) };
            }
            if d.proofing {
                color += &format!(" · Proof: {}", d.proof_for.0.name);
            }
            let float = (d.doc.depth == 32).then_some(d.exposure);
            let mut pct = z * 100.0;
            let zr = ui.scope(|ui| {
                ui.spacing_mut().interact_size = vec2(52.0, 18.0);
                ui.spacing_mut().button_padding.y = 0.0;
                ui.add(DragValue::new(&mut pct).range(1.0..=6400.0).suffix(" %").max_decimals(1).speed(1.0).update_while_editing(false)).on_hover_text(t("Zoom", "Zoom"))
            });
            if zr.inner.changed() {
                self.zoom_to(pct / 100.0, None);
            }
            crate::widgets::vline(ui);
            ui.label(small(format!("{w} × {h} px · {dpi:.0} ppi")));
            if !self.set.simple {
                crate::widgets::vline(ui);
                ui.label(small(color));
            }
            crate::widgets::vline(ui);
            if let Some(mut e) = float {
                let r = ui
                    .scope(|ui| {
                        ui.spacing_mut().interact_size = vec2(40.0, 18.0);
                        ui.spacing_mut().button_padding.y = 0.0;
                        ui.label(small(t("Belichtung", "Exposure").into()));
                        let r = ui.add(DragValue::new(&mut e).range(-16.0..=16.0).speed(0.05).max_decimals(2).update_while_editing(false));
                        if r.double_clicked() {
                            e = 0.0;
                        }
                        r.on_hover_text(t("Helligkeit der Anzeige in Blendenstufen, das Bild bleibt unverändert", "Brightness of the display in stops, the image stays unchanged"))
                    })
                    .inner;
                if let (true, Some(d)) = (r.changed() || r.double_clicked(), self.dm()) {
                    d.exposure = e;
                    d.touch_all();
                }
                crate::widgets::vline(ui);
            }
            if self.work_ui(ui) {
            } else if self.making.is_some() {
                ui.add(Spinner::new().size(13.0).color(k.accent2));
                ui.label(small(format!("{} …", t("Bild wird erzeugt", "Generating image"))));
                if ui.add(Button::new(RichText::new(t("Abbrechen", "Cancel")).size(11.5).color(k.accent2)).frame(false)).clicked() {
                    self.making.take().iter().for_each(crate::bridge::Stop::set);
                }
            } else if let Some(b) = self.busy.first() {
                ui.add(Spinner::new().size(13.0).color(k.accent2));
                ui.label(small(format!("{b} …")));
            } else {
                ui.add(Label::new(small(self.tool.tip().into())).truncate());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(12.0);
                if let Some(c) = self.ui.cursor {
                    ui.label(small(format!("X {:.0}   Y {:.0}", c[0].floor(), c[1].floor())));
                }
            });
        });
    }

    /// Startbild: Auswahl zwischen Bildbearbeitung und 3D.
    fn welcome(&mut self, ui: &mut Ui) {
        let k = tk();
        let r = ui.available_rect_before_wrap();
        backdrop(ui.painter(), r);
        let mut go = None;
        let h = 470.0 + 26.0 * self.set.recent.len().min(6) as f32;
        let area = Rect::from_center_size(r.center(), vec2(820.0f32.min(r.width() - 40.0), h.min(r.height())));
        let mut ui = ui.new_child(UiBuilder::new().max_rect(area).layout(Layout::top_down(Align::Center)));
        let (lr, _) = ui.allocate_exact_size(Vec2::splat(72.0), Sense::hover());
        icons::logo(ui.painter(), lr);
        ui.add_space(8.0);
        wordmark(&mut ui, 28.0);
        ui.add_space(4.0);
        ui.label(RichText::new(t("Was möchtest du machen?", "What would you like to do?")).size(14.0).color(k.muted));
        ui.add_space(18.0);
        let gap = 16.0;
        let w = (ui.available_width() - gap * 2.0) / 3.0;
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 190.0), Sense::hover());
        let cards = [
            (Icon::Image, t("Bild", "Image"), t("Fotos bearbeiten, malen und gestalten, mit Ebenen, Masken und Filtern", "Edit photos, paint and design with layers, masks and filters"), t("Neues Bild", "New Image"), Cmd::New),
            (Icon::PhotoCompare, t("Fotos", "Photos"), t("Ordner durchsehen, bewerten, RAW entwickeln und viele Fotos auf einmal ausgeben", "Browse folders, rate, develop RAW and output many photos at once"), t("Fotos verwalten", "Manage Photos"), Cmd::X(crate::more::Extra::Photos)),
            (Icon::CadBox, t("3D-Modell", "3D Model"), t("Skizze zeichnen, in die Höhe ziehen und als STL für den 3D-Druck sichern", "Draw a sketch, pull it into shape and save it as STL for 3D printing"), t("Neues 3D-Modell", "New 3D Model"), Cmd::X(crate::more::Extra::NewModel)),
        ];
        for (i, (icon, title, text, button, c)) in cards.into_iter().enumerate() {
            let b = Rect::from_min_size(row.min + vec2(i as f32 * (w + gap), 0.0), vec2(w, row.height()));
            let s = ui.interact(b, ui.scope_id().with(("start", i)), Sense::click());
            s.widget_info(|| WidgetInfo::labeled(Role::Button, true, button));
            let hot = s.hovered() || s.has_focus();
            let p = ui.painter();
            p.rect(b, k.rad(1.4), if hot { k.panel2 } else { k.panel }, Stroke::new(if hot { 1.6 } else { 1.0 }, if hot { k.accent } else { k.border2 }), StrokeKind::Inside);
            icons::paint(p, Rect::from_center_size(b.center_top() + vec2(0.0, 40.0), Vec2::splat(40.0)), icon, if hot { k.accent2 } else { k.text });
            p.text(b.center_top() + vec2(0.0, 79.0), Align2::CENTER_CENTER, title, semibold(16.0), k.text);
            let mut job = text::LayoutJob::simple(text.into(), FontId::proportional(12.0), k.muted, w - 40.0);
            job.halign = Align::Center;
            let g = p.layout_job(job);
            p.galley(b.center_top() + vec2(0.0, 97.0), g, k.muted);
            let g = p.layout_no_wrap(button.into(), semibold(12.5), if k.gradient || hot { Color32::WHITE } else { k.accent2 });
            let q = Rect::from_center_size(b.center_bottom() - vec2(0.0, 28.0), g.size() + vec2(32.0, 14.0));
            if k.gradient {
                crate::widgets::brand_rect(p, q, k.rad(0.8), if hot { 1.0 } else { 0.92 });
            } else {
                p.rect(q, k.rad(0.8), if hot { k.accent } else { k.soft }, Stroke::new(1.0, k.accent), StrokeKind::Inside);
            }
            p.galley(q.center() - g.size() / 2.0, g, k.text);
            if s.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                go = Some(c);
            }
        }
        ui.add_space(16.0);
        if ui.add(Button::new(t("Öffnen …", "Open…")).min_size(vec2(140.0, 29.0))).clicked() {
            go = Some(Cmd::Open);
        }
        ui.add_space(8.0);
        ui.label(RichText::new(t("oder Bilder und 3D-Dateien hierher ziehen", "or drop images and 3D files here")).size(12.0).color(k.muted));
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let id = Id::unique("welcome-view");
            let w = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(130.0);
            ui.add_space((ui.available_width() - w) / 2.0 - ui.spacing().item_spacing.x);
            let x0 = ui.cursor().min.x;
            self.view_choice(ui);
            let used = ui.min_rect().max.x - x0;
            ui.data_mut(|d| d.insert_temp(id, used));
        });
        if !self.set.recent.is_empty() {
            ui.add_space(16.0);
            ui.label(RichText::new(t("Zuletzt verwendet", "Recent")).font(semibold(12.5)).color(k.text));
            ui.add_space(4.0);
            for (i, p) in self.set.recent.iter().take(6).enumerate() {
                let n = p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let b = ui.add(Button::new(RichText::new(n).color(k.accent2)).frame(false)).on_hover_text(p.display().to_string());
                if b.clicked() {
                    go = Some(Cmd::Recent(i));
                }
            }
        }
        if let Some(c) = go {
            self.run(c);
        }
    }

    pub fn tool_button(&mut self, ui: &mut Ui, x: Tool) {
        if icon_button(ui, x.icon(), 26.0, self.tool == x, x.name()).clicked() {
            self.set_tool(x);
        }
    }
}

/// Eine Bildfolge braucht eine Zeile, eine Bewegung Platz für viele Spuren.
fn timeline_panel(motion: bool, gap: f32) -> Panel {
    if motion {
        return Panel::bottom("motion").resizable(true).show_separator_line(false).default_size(250.0).size_range(130.0..=700.0);
    }
    Panel::bottom("timeline").resizable(false).show_separator_line(false).exact_size((126.0 + gap).round())
}
