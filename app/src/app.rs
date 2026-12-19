//! Shell: island top bar (presence + wake budget, expands in place), Chat or Map, and one detail
//! panel that morphs out of whatever was clicked and collapses back into it.
//! Keys: / composer, c chat, g map, Esc close.

use crate::model::{lanes, name_of, time_label, today, Message, Snapshot};
use crate::net::Client;
use crate::paint::{self, Hit};
use crate::theme::{self, fade, mix, Tokens};
use crate::{chat, glyph, map, panel};
use eframe::egui::{self, pos2, vec2, Align2, Color32, Id, LayerId, Order, Rect, Stroke, StrokeKind, UiBuilder};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Morph timings, from the web UI's view transitions.
pub const MORPH: f64 = 0.26;
const FADE_OUT: f64 = 0.11;
const FADE_IN: f64 = 0.17;
const FADE_IN_DELAY: f64 = 0.05;

#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Item(String),
    Branch(String),
    Component(String),
}

impl Pick {
    pub fn key(&self) -> String {
        match self {
            Pick::Item(id) => format!("i:{id}"),
            Pick::Branch(id) => format!("b:{id}"),
            Pick::Component(id) => format!("c:{id}"),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Panel {
    Message(Message),
    Pick(Pick),
}

impl Panel {
    pub fn key(&self) -> String {
        match self {
            Panel::Message(m) => m.id.clone(),
            Panel::Pick(p) => p.key(),
        }
    }
}

/// A request from a view: open this, morphing from that rect if the pointer did it.
pub struct Open {
    pub panel: Panel,
    pub from: Rect,
    pub pointer: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Chat,
    Map,
}

/// A running morph between two rects.
#[derive(Clone, Copy)]
struct Morph {
    from: Rect,
    start: f64,
}

/// The project switcher's rooms, filled in by a background read (None while reading).
type RoomsSlot = Arc<Mutex<Option<Result<Vec<crate::model::RoomSummary>, String>>>>;

/// A note sent and not yet answered: item, text, and Some(taken) once the server replies.
pub type PendingNote = (String, String, Arc<Mutex<Option<bool>>>);
/// Result of a background rewind request: `(msg_id, Ok(()) | Err((dirty, msg)))`.
pub type RewindSlot = Arc<Mutex<Option<(String, Result<(), (bool, String)>)>>>;

pub struct TrioApp {
    client: Client,
    visible: Arc<AtomicBool>,
    snap: Option<Arc<Snapshot>>,
    error: Option<String>,
    view: View,
    panel: Option<Panel>,
    opening: Option<Morph>,
    /// The panel being folded back into `target`, from the rect it last had.
    closing: Option<(Panel, Rect, Option<String>, f64)>,
    panel_rect: Rect,
    island: bool,
    island_morph: Option<(f64, bool)>,
    /// Where each openable element was drawn this frame (`data-morph` in the web UI).
    pub anchors: HashMap<String, Rect>,
    pub chat: chat::ChatState,
    pub map: map::MapState,
    pub details: Arc<Mutex<HashMap<String, Option<String>>>>,
    reduce: bool,
    title: String,
    dark: Option<bool>,
    /// The project switcher: open, and the rooms once read (None while reading).
    projects: Option<RoomsSlot>,
    /// Model lists for the island's pickers, read when it opens.
    models: Arc<Mutex<Option<crate::model::Catalogs>>>,
    /// The note being written in an item's Steer section, and the last refusal.
    /// (item, text) so a draft never follows you to another item.
    pub note_draft: (String, String),
    /// A note sent and not yet answered: (item, text, Some(taken) once it is).
    pub pending_note: Option<PendingNote>,
    /// (agent, message) for a model change the server refused.
    /// Agent -> the last model change the server refused for it.
    model_error: Arc<Mutex<BTreeMap<String, String>>>,
    /// The page of the open model list, when it has more models than fit.
    pick_page: usize,
    /// The agent whose model list is open in the island.
    pick_open: Option<String>,
    /// (item, message) for the last refusal.
    pub steer_error: Arc<Mutex<Option<(String, String)>>>,
    /// Rewind UI state in the message detail panel: `(msg_id, force_after_dirty)`.
    pub rewind_confirm: Option<(String, bool)>,
    pub rewind_busy: bool,
    pub rewind_error: Option<(String, String)>,
    pub rewind_done: RewindSlot,
    pub rewind_close: bool,
}

impl TrioApp {
    /// Every error the window is showing now (for the control crawler).
    #[cfg(test)]
    pub fn shown_errors(&self) -> Vec<String> {
        let mut out: Vec<String> = [self.error.clone(), self.chat.error.clone()].into_iter().flatten().collect();
        out.extend(self.model_error.lock().expect("model errors").iter().map(|(a, e)| format!("{a}: {e}")));
        out.extend(self.steer_error.lock().expect("steer error").iter().map(|(i, e)| format!("{i}: {e}")));
        if let Some(Some(Err(e))) = self.projects.as_ref().map(|s| s.lock().expect("rooms").clone()) {
            out.push(e);
        }
        out
    }

    /// The room's first snapshot has arrived (before it, the window says only "connecting").
    #[cfg(test)]
    pub fn loaded(&self) -> bool {
        self.snap.is_some()
    }

    pub fn new(ctx: &egui::Context, mut client: Client) -> Self {
        let visible = Arc::new(AtomicBool::new(true));
        let c = ctx.clone();
        client.sync(visible.clone(), move || c.request_repaint());
        Self {
            client,
            visible,
            snap: None,
            error: None,
            view: View::Chat,
            panel: None,
            opening: None,
            closing: None,
            panel_rect: Rect::NOTHING,
            island: false,
            island_morph: None,
            anchors: HashMap::new(),
            chat: chat::ChatState::default(),
            map: map::MapState::default(),
            details: Arc::default(),
            reduce: theme::reduced_motion(),
            title: String::new(),
            dark: None,
            projects: None,
            models: Arc::default(),
            note_draft: (String::new(), String::new()),
            pending_note: None,
            model_error: Arc::default(),
            pick_open: None,
            pick_page: 0,
            steer_error: Arc::default(),
            rewind_confirm: None,
            rewind_busy: false,
            rewind_error: None,
            rewind_done: Arc::default(),
            rewind_close: false,
        }
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    fn animate(&self, pointer: bool) -> bool {
        pointer && !self.reduce
    }

    fn open(&mut self, o: Open, now: f64) {
        let first = self.panel.is_none();
        let animate = self.animate(o.pointer) && first;
        self.closing = None;
        self.opening = animate.then_some(Morph { from: o.from, start: now });
        self.panel = Some(o.panel);
    }

    fn close(&mut self, pointer: bool, now: f64) {
        let Some(p) = self.panel.take() else { return };
        self.opening = None;
        if self.animate(pointer) {
            let key = p.key();
            self.closing = Some((p, self.panel_rect, Some(key), now));
        }
    }

    fn toggle_island(&mut self, pointer: bool, now: f64) {
        self.island = !self.island;
        if self.island {
            // The lists change at most daily; read them each time the card opens.
            let (c, slot) = (self.client.clone(), self.models.clone());
            crate::net::background(move || c.models(), move |r| {
                if let Ok(m) = r {
                    *slot.lock().expect("models") = Some(m);
                }
            });
        }
        self.island_morph = self.animate(pointer).then_some((now, self.island));
    }

    fn keys(&mut self, ctx: &egui::Context, now: f64) {
        // Shortcuts are text keys: only a focused text field swallows them (a focused button
        // or lens segment does not).
        let typing = ctx.text_edit_focused();
        let (esc, slash, g, c, ask) = ctx.input(|i| {
            let plain = !i.modifiers.ctrl && !i.modifiers.alt && !i.modifiers.command;
            let text = |s: &str| i.events.iter().any(|e| matches!(e, egui::Event::Text(t) if t == s));
            (i.key_pressed(egui::Key::Escape), plain && text("/"), plain && text("g"), plain && text("c"), plain && text("?"))
        });
        if esc {
            if self.island {
                self.island = false;
                self.island_morph = None;
            } else if self.panel.is_some() && !typing {
                self.close(false, now);
            }
            return;
        }
        if typing {
            return;
        }
        if slash {
            let narrow = ctx.content_rect().width() < 720.0;
            if !(narrow && self.panel.is_some()) {
                self.view = View::Chat;
                self.chat.focus = true;
            }
        } else if g {
            self.view = View::Map;
        } else if c {
            self.view = View::Chat;
        } else if ask && self.view == View::Map {
            // `?` explains the map in place (captions on the lens, columns and strip).
            let empty = self.snap.as_ref().is_none_or(|s| s.graph.items.is_empty());
            self.map.toggle_explain(empty);
        }
    }
}

impl eframe::App for TrioApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // A minimized window drops the change stream so the server can sleep (like a hidden tab).
        let minimized = ctx.input(|i| i.viewport().minimized).unwrap_or(false);
        self.visible.store(!minimized, Ordering::Relaxed);
        let s = self.client.shared();
        let (snap, error) = (s.snap.clone(), s.error.clone());
        drop(s);
        // A lost or replaced server invalidates cached detail text, including a blank cached from a
        // fetch that failed while the peer was changing; reopening a message then fetches again.
        let token = |s: &Option<Arc<Snapshot>>| s.as_ref().map(|s| s.token.clone());
        if token(&snap) != token(&self.snap) {
            self.details.lock().expect("details").clear();
        }
        self.snap = snap;
        self.error = error;
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let dark = ctx.global_style().visuals.dark_mode;
        let t = theme::tokens(&ctx);
        if self.dark != Some(dark) {
            theme::apply(&ctx, &t);
            self.dark = Some(dark);
        }
        let now = ctx.input(|i| i.time);
        // TRIO_FRAMES=<file>: record frame count and why the last repaint was asked for (idle checks).
        if let Some(path) = std::env::var_os("TRIO_FRAMES") {
            let cause = ctx.repaint_causes().iter().map(|c| c.to_string()).collect::<Vec<_>>().join("; ");
            let _ = std::fs::write(path, format!("{} {cause}", ctx.cumulative_pass_nr()));
        }
        ctx.data_mut(|d| d.insert_temp(Id::unique("reduce-motion"), self.reduce));
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, t.bg);

        let Some(snap) = self.snap.clone() else {
            let p = ui.painter();
            paint::centered(p, full, "connecting…", theme::mono(14.0), t.ink3);
            if let Some(e) = &self.error {
                paint::centered(p, full.translate(vec2(0.0, 24.0)), e, theme::mono(12.0), t.ink3);
            }
            return;
        };
        if self.title != snap.room {
            self.title = snap.room.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("{} · Trio", snap.room)));
        }
        self.keys(&ctx, now);
        let day = today();
        let narrow = full.width() < 720.0;

        // ---------- top bar ----------
        let top = Rect::from_min_size(full.min, vec2(full.width(), 52.0));
        ui.painter().line_segment([top.left_bottom(), top.right_bottom()], Stroke::new(1.0, t.line));
        let (tab_rect, tab_open) = self.tabs(ui, top, &t, narrow);
        if !narrow {
            let room_w = (tab_rect.left() - top.left() - 16.0 - 12.0).min(top.width() / 2.0 - 230.0).max(0.0);
            let mut job = egui::text::LayoutJob::default();
            job.append("trio / ", 0.0, paint::fmt(theme::mono(13.0), t.ink3));
            job.append(&snap.room, 0.0, paint::fmt(theme::mono(13.0), t.ink));
            paint::elide(&mut job, (room_w - 14.0).max(0.0));
            let g = paint::job(ui, job);
            let at = pos2(top.left() + 16.0, top.center().y - g.size().y / 2.0);
            let title = Rect::from_min_size(at, g.size() + vec2(14.0, 0.0)).expand2(vec2(6.0, 4.0));
            let hit = paint::Hit::new(ui, title, Id::unique("projects-title"), "Your rooms");
            if hit.hot() || self.projects.is_some() {
                ui.painter().rect_filled(title, 6.0, t.sunk);
            }
            let caret_at = pos2(at.x + g.size().x + 9.0, top.center().y);
            ui.painter().galley(at, g, t.ink);
            paint::caret(ui.painter(), caret_at, 7.0, t.ink3);
            if hit.clicked() {
                self.toggle_projects();
            }
            if self.projects.is_some() {
                self.projects_menu(ui, title, &t, &snap.token, snap.attachments);
            }
        } else {
            let mut job = egui::text::LayoutJob::default();
            job.append("Rooms", 0.0, paint::fmt(theme::mono(12.5), t.ink));
            let g = paint::job(ui, job);
            let at = pos2(top.left() + 12.0, top.center().y - g.size().y / 2.0);
            let title = Rect::from_min_size(at, g.size() + vec2(14.0, 0.0)).expand2(vec2(6.0, 4.0));
            let hit = paint::Hit::new(ui, title, Id::unique("projects-title"), "Your rooms");
            if hit.hot() || self.projects.is_some() {
                ui.painter().rect_filled(title, 6.0, t.sunk);
            }
            let caret_at = pos2(at.x + g.size().x + 8.0, top.center().y);
            ui.painter().galley(at, g, t.ink);
            paint::caret(ui.painter(), caret_at, 6.5, t.ink3);
            if hit.clicked() {
                self.toggle_projects();
            }
            if self.projects.is_some() {
                self.projects_menu(ui, title, &t, &snap.token, snap.attachments);
            }
        }
        if let Some(v) = tab_open {
            self.view = v;
        }

        // ---------- main + panel ----------
        let main = Rect::from_min_max(pos2(full.left(), top.bottom()), full.max);
        let panel_w = if narrow { main.width() } else { (main.width() * 0.42).clamp(360.0, 680.0).min(main.width() * 0.50) };
        let slot = Rect::from_min_max(pos2(main.right() - panel_w, main.top()), main.max);
        let content = if self.panel.is_some() {
            if narrow { Rect::NOTHING } else { Rect::from_min_max(main.min, pos2(slot.left(), main.bottom())) }
        } else {
            main
        };
        self.anchors.clear();
        // Replies are read aloud in either view.
        chat::read_new(self, &snap);
        let mut open: Option<Open> = None;
        if content.is_positive() {
            let mut child = ui.new_child(UiBuilder::new().max_rect(content).id_salt("content"));
            child.set_clip_rect(content);
            let selected = match &self.panel {
                Some(Panel::Pick(p)) => Some(p.key()),
                _ => None,
            };
            open = match self.view {
                View::Chat => chat::show(&mut child, self, &snap, &t, &day),
                View::Map => map::show(&mut child, self, &snap, &t, &day, selected.as_deref()),
            };
        }
        if let Some(o) = open {
            self.open(o, now);
        }

        // The panel, on its own layer so a morph can grow over the content it came from.
        if self.panel.is_some() {
            self.panel_rect = slot;
            let (rect, fade_in) = match self.opening {
                Some(m) => {
                    let k = ((now - m.start) / MORPH) as f32;
                    if k >= 1.0 {
                        self.opening = None;
                    } else {
                        ctx.request_repaint();
                    }
                    let e = theme::spring(k);
                    (lerp_rect(m.from, slot, e), fade_progress(now - m.start, FADE_IN_DELAY, FADE_IN))
                }
                None => (slot, 1.0),
            };
            let layer = LayerId::new(Order::Middle, Id::unique("panel"));
            let mut pui = ui.new_child(UiBuilder::new().layer_id(layer).max_rect(rect).id_salt("panel"));
            pui.set_clip_rect(rect.intersect(main));
            let morphing = self.opening.is_some();
            let corner = if morphing { 6.0 * (1.0 - theme::spring(((now - self.opening.map_or(now, |m| m.start)) / MORPH) as f32)).max(0.0) } else { 0.0 };
            pui.painter().rect_filled(rect, corner, t.surface);
            if !narrow {
                pui.painter().line_segment([rect.left_top(), rect.left_bottom()], Stroke::new(1.0, t.line));
            }
            pui.multiply_opacity(fade_in);
            let panel_now = self.panel.clone().expect("panel");
            let close_rect = Rect::from_min_size(pos2(rect.right() - 14.0 - 26.0, rect.top() + 12.0), vec2(26.0, 26.0));
            let nav = panel::show(&mut pui, self, &snap, &panel_now, &t, &day, rect);
            let hit = Hit::new(&pui, close_rect, Id::unique("panel-close"), "Close (Esc)");
            if hit.hot() {
                pui.painter().rect_filled(close_rect, 6.0, t.sunk);
            }
            paint::centered(pui.painter(), close_rect, "×", theme::sans(18.0), if hit.hot() { t.ink } else { t.ink3 });
            if self.rewind_close {
                self.rewind_close = false;
                self.close(false, now);
            } else if hit.clicked() {
                let pointer = hit.pointer();
                self.close(pointer, now);
            } else if let Some(nav) = nav {
                // Moving inside the panel swaps its content in place.
                self.panel = Some(nav);
            }
        }
        if let Some((p, from, target, start)) = self.closing.clone() {
            let k = ((now - start) / MORPH) as f32;
            let to = target.as_ref().and_then(|key| self.anchors.get(key).copied());
            match to {
                Some(to) if k < 1.0 => {
                    let rect = lerp_rect(from, to, theme::spring(k));
                    let layer = LayerId::new(Order::Middle, Id::unique("panel-closing"));
                    let painter = ctx.layer_painter(layer).with_clip_rect(main);
                    let alpha = 1.0 - fade_progress(now - start, 0.0, FADE_OUT);
                    painter.rect_filled(rect, 6.0 * theme::spring(k).min(1.0), fade(t.surface, alpha.max(0.0) * 0.9 + 0.1 * (1.0 - k)));
                    let _ = p;
                    ctx.request_repaint();
                }
                _ => self.closing = None,
            }
        }

        // ---------- island (drawn last: it expands over everything) ----------
        let island_center = if narrow { None } else { Some(top.center().x) };
        self.island_ui(ui, &snap, &t, &day, top, island_center, now);
    }
}

impl TrioApp {
    /// Chat | Map segmented control at the right of the top bar.
    fn toggle_projects(&mut self) {
        if self.projects.take().is_some() {
            return;
        }
        let slot = Arc::new(Mutex::new(None));
        self.projects = Some(slot.clone());
        let client = self.client.clone();
        crate::net::background(move || client.rooms(), move |r| *slot.lock().expect("rooms") = Some(r));
    }

    /// Every room you have under the title: what waits on you, what is in flight, what is new.
    /// Picking another opens it in its own window (the server starts it if it is not running).
    fn projects_menu(&mut self, ui: &mut egui::Ui, title: Rect, t: &Tokens, token: &str, attachments: bool) {
        let Some(slot) = self.projects.clone() else { return };
        let state = slot.lock().expect("rooms").clone();
        let mut close = false;
        let area = egui::Area::new(Id::unique("projects-menu")).order(egui::Order::Foreground).fixed_pos(pos2(title.left(), title.bottom() + 6.0));
        let resp = area.show(ui.ctx(), |ui| {
            egui::Frame::new().fill(t.surface).stroke(Stroke::new(1.0, t.line)).corner_radius(8.0).inner_margin(6.0).show(ui, |ui| {
                ui.set_width(360.0);
                match &state {
                    None => {
                        ui.label(egui::RichText::new("Reading your rooms\u{2026}").color(t.ink3).size(12.0));
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                    }
                    Some(Err(e)) => {
                        ui.label(egui::RichText::new(e).color(t.accent).size(12.0));
                    }
                    Some(Ok(rooms)) => {
                        let day = today();
                        for r in rooms {
                            let mut facts: Vec<String> = Vec::new();
                            if r.waiting_on_you > 0 {
                                facts.push(format!("{} waiting on you", r.waiting_on_you));
                            }
                            if r.in_flight > 0 {
                                facts.push(format!("{} in flight", r.in_flight));
                            }
                            if r.new > 0 && !r.current {
                                facts.push(format!("{} new", r.new));
                            }
                            if !r.last.is_empty() {
                                facts.push(time_label(&r.last, &day));
                            }
                            let name = format!("{}{}", r.name, if r.running && !r.current { "  \u{b7} open" } else { "" });
                            let text = egui::RichText::new(format!("{name}\n{}", facts.join("  \u{b7}  "))).size(12.5).color(if r.waiting_on_you > 0 { t.accent } else { t.ink });
                            let b = ui.add_sized([348.0, 34.0], egui::Button::new(text).fill(if r.current { t.sunk } else { t.surface }).stroke(Stroke::NONE)).on_hover_text(&r.path);
                            if b.clicked() {
                                // Another room opens in its own window; if it cannot, the menu says why.
                                close = r.current;
                                if !r.current {
                                    let client = self.client.clone();
                                    let (token, path, name, slot) = (token.to_string(), r.path.clone(), r.name.clone(), slot.clone());
                                    crate::net::background(move || client.open_room(&token, &path), move |res| {
                                        if let Err(e) = res {
                                            *slot.lock().expect("rooms") = Some(Err(format!("Could not open {name}: {e}")));
                                        }
                                    });
                                }
                            }
                        }
                        ui.label(egui::RichText::new("Link more repos: trio link <room> <repo>").color(t.ink3).size(11.0));
                        // Whether this room takes attached files (written to its room.toml).
                        let label = if attachments { "Attachments: on (turn off)" } else { "Attachments: off (turn on)" };
                        if ui.add(egui::Button::new(egui::RichText::new(label).size(12.0).color(t.ink2)).frame(false)).clicked() {
                            let (c, token, err) = (self.client.clone(), token.to_string(), slot.clone());
                            crate::net::background(move || c.set_attachments(&token, !attachments), move |r| {
                                if let Err(e) = r {
                                    *err.lock().expect("rooms") = Some(Err(e));
                                }
                            });
                        }
                        // Another folder, or the setup guide again, in a window of its own.
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
                            let here = crate::roomid::display(self.client.room_dir());
                            let entries: [(&str, Vec<String>); 3] = [
                                ("Add agents", vec!["--agents".into(), here]),
                                ("Open a folder\u{2026}", vec!["--home".into()]),
                                ("Setup guide", vec!["--welcome".into()]),
                            ];
                            for (label, args) in entries {
                                let b = egui::Button::new(egui::RichText::new(label).size(12.0).color(t.ink2)).frame(false);
                                if ui.add(b).clicked() {
                                    close = true;
                                    if let Err(e) = crate::home::spawn_window(&args) {
                                        *slot.lock().expect("rooms") = Some(Err(format!("Could not open a window: {e}")));
                                        close = false;
                                    }
                                }
                            }
                            let hb = egui::Button::new(egui::RichText::new("Harness \u{2197}").size(12.0).color(t.ink2)).frame(false);
                            if ui.add(hb).clicked() {
                                close = true;
                                let url = format!("{}/#harness", self.client.base_url());
                                if let Err(e) = crate::sys::open_url(&url) {
                                    *slot.lock().expect("rooms") = Some(Err(format!("Could not open Harness ({url}): {e}")));
                                    close = false;
                                }
                            }
                        });
                    }
                }
            });
        });
        let away = ui.ctx().input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !resp.response.rect.contains(p) && !title.contains(p)));
        if close || away || ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            self.projects = None;
        }
    }

    fn tabs(&self, ui: &mut egui::Ui, top: Rect, t: &Tokens, narrow: bool) -> (Rect, Option<View>) {
        let items = [(View::Chat, "Chat", "c"), (View::Map, "Map", "g")];
        let gal: Vec<_> = items
            .iter()
            .map(|(_, l, k)| (paint::line(ui, l, theme::sans(13.0), t.ink, 200.0), (!narrow).then(|| paint::line(ui, k, theme::mono(10.5), t.ink3, 50.0))))
            .collect();
        let widths: Vec<f32> = gal.iter().map(|(l, k)| 20.0 + l.size().x + k.as_ref().map_or(0.0, |k| 6.0 + k.size().x)).collect();
        let total = widths.iter().sum::<f32>() + 2.0 * (items.len() as f32 - 1.0) + 6.0;
        let outer = Rect::from_min_size(pos2(top.right() - 16.0 - total, top.center().y - 14.0), vec2(total, 28.0));
        let p = ui.painter();
        p.rect_stroke(outer, 8.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
        let mut x = outer.left() + 3.0;
        let mut out = None;
        for (i, ((view, label, _), (_lg, kg))) in items.iter().zip(gal).enumerate() {
            let r = Rect::from_min_size(pos2(x, outer.top() + 3.0), vec2(widths[i], 22.0));
            x += widths[i] + 2.0;
            let on = self.view == *view;
            let hit = Hit::new(ui, r, Id::unique(("tab", i)), label);
            if on {
                p.rect_filled(r, 6.0, t.surface);
                p.rect_stroke(r, 6.0, Stroke::new(1.0, t.line), StrokeKind::Outside);
            }
            let color = if on { t.ink } else { t.ink3 };
            let lg = paint::line(ui, label, theme::sans(13.0), color, 200.0);
            p.galley(pos2(r.left() + 10.0, r.center().y - lg.size().y / 2.0), lg.clone(), color);
            if let Some(kg) = kg {
                p.galley(pos2(r.left() + 10.0 + lg.size().x + 6.0, r.center().y - kg.size().y / 2.0 + 1.0), kg, t.ink3);
            }
            paint::focus_ring(p, &hit.resp, t, 6.0);
            if hit.clicked() {
                out = Some(*view);
            }
        }
        (outer, out)
    }

    #[allow(clippy::too_many_arguments)]
    fn island_ui(&mut self, ui: &mut egui::Ui, snap: &Snapshot, t: &Tokens, day: &str, top: Rect, center_x: Option<f32>, now: f64) {
        let me = snap.me.as_str();
        let ink_on = |p: f32| mix(t.bg, p, t.ink);
        let status = |w: &str| -> (bool, String) {
            let a = snap.agents.get(w).cloned().unwrap_or_default();
            let now = snap.graph.now.get(w);
            let text = now.map(|n| n.text.clone()).unwrap_or_default();
            if a.running || now.is_some_and(|n| n.running) {
                let text = if text.is_empty() { "working…".to_string() } else { text };
                let counts = a.live.as_ref().map(|l| l.line()).unwrap_or_default();
                return (true, if counts.is_empty() { text } else { format!("{text} \u{b7} {counts}") });
            }
            if let Some(app) = &a.attached {
                let app = match app.as_str() {
                    "codex" => "Codex",
                    "claude" => "Claude Code",
                    "antigravity" => "Antigravity",
                    other => other,
                };
                return (false, format!("attached in {app}{}", if text.is_empty() { String::new() } else { format!(" · {text}") }));
            }
            if w != me && !a.enabled {
                return (false, if text.is_empty() { "not in the room".into() } else { text });
            }
            (false, if text.is_empty() { "idle".into() } else { text })
        };
        let narrow = center_x.is_none();
        let hop = if snap.paused { "paused".to_string() } else { format!("{}/{}", snap.hop, snap.budget) };
        let hop = if snap.gates.is_empty() { hop } else { format!("{hop} · {} to approve", snap.gates.len()) };
        let lane = lanes(me);

        // Closed capsule geometry.
        let names: Vec<_> = lane.iter().map(|w| paint::line(ui, &name_of(w, me), theme::sans(12.5), t.bg, 200.0)).collect();
        let hop_g = paint::line(ui, &hop, theme::mono(12.5), t.bg, 200.0);
        // A short bar after each agent with a usage reading: its fullest window.
        const METER: f32 = 18.0;
        let meters = lane.iter().filter(|w| snap.usage.contains_key(w.as_str())).count() as f32;
        let parts: f32 = names.iter().map(|g| 10.0 + if narrow { 0.0 } else { 5.0 + g.size().x }).sum::<f32>() + meters * (4.0 + METER) + 12.0 * lane.len() as f32 + 1.0 + 12.0 + hop_g.size().x;
        let w = parts + 28.0;
        let cx = center_x.unwrap_or(top.left() + 16.0 + w / 2.0);
        let capsule = Rect::from_center_size(pos2(cx, top.center().y), vec2(w, 32.0));

        // The open card's rows are laid out here first: a status that wraps makes its row taller,
        // and the card must grow with it or the budget row and buttons fall outside it.
        let open_w = 440f32.min(top.width() * 0.92);
        let rows: Vec<String> = lane
            .iter()
            .map(|wn| {
                let (_, text) = status(wn);
                let at = snap.graph.now.get(wn.as_str()).map(|n| n.at.clone()).unwrap_or_default();
                let line = if at.is_empty() { text } else { format!("{text} · {}", time_label(&at, day)) };
                match snap.usage.get(wn.as_str()) {
                    Some(u) => format!("{line}\n{}", u.line()),
                    None => line,
                }
            })
            .collect();
        let row_w = open_w - 32.0 - 88.0;
        let models = self.models.lock().expect("models").clone();
        // An agent whose harness has a model list gets a picker under its status.
        let pickable = |wn: &str| -> Option<(String, Vec<crate::model::ModelInfo>)> {
            if wn == me {
                return None;
            }
            let a = snap.agents.get(wn).filter(|a| a.enabled && a.switchable)?;
            let list = models.as_ref()?.get(a.harness_id.as_deref()?)?.clone();
            (!list.is_empty()).then(|| (a.model.clone().unwrap_or_else(|| "CLI default".into()), list))
        };
        const PICK_H: f32 = 24.0;
        const OPTION_H: f32 = 22.0;
        let open_pick = self.pick_open.clone();
        let model_error = self.model_error.lock().expect("model error").clone();
        // The card without the open list, then as many models as the window has room for;
        // a longer list pages, so every model stays reachable and the card stays on screen.
        let closed_pick_h = |wn: &str| match pickable(wn) {
            Some(_) => PICK_H + if model_error.contains_key(wn) { 18.0 } else { 0.0 },
            None => 0.0,
        };
        let rows_h: f32 = rows.iter().zip(&lane).map(|(r, wn)| {
            let stop_w = if wn != me && snap.agents.get(wn.as_str()).is_some_and(|a| a.running) { 48.0 } else { 0.0 };
            paint::wrapped(ui, r, theme::sans(12.5), t.bg, row_w - stop_w).size().y.max(20.0) + 8.0 + closed_pick_h(wn)
        }).sum();
        // Each waiting change: its line, then Approve and Reject.
        let gate_lines: Vec<String> = snap.gates.iter().map(|g| g.line(me)).collect();
        let gates_h: f32 = gate_lines.iter().map(|l| paint::wrapped(ui, l, theme::sans(12.5), t.bg, open_w - 32.0).size().y + 6.0 + 26.0 + 10.0).sum();
        let base_h = 12.0 + rows_h + gates_h + 8.0 + 26.0 + 12.0;
        let room_for = ((ui.ctx().content_rect().bottom() - top.center().y - 24.0 - base_h - 4.0) / OPTION_H).floor().max(3.0) as usize;
        // (models on this page, page count) for the open list.
        let paging = open_pick.as_deref().and_then(&pickable).map(|(_, list)| {
            if list.len() <= room_for {
                (list.len(), 1)
            } else {
                let per = room_for.saturating_sub(1).max(2);
                (per, list.len().div_ceil(per))
            }
        });
        if let Some((_, pages)) = paging
            && self.pick_page >= pages
        {
            self.pick_page = 0;
        }
        let list_h = paging.map_or(0.0, |(n, pages)| (n + usize::from(pages > 1)) as f32 * OPTION_H + 4.0);
        let pick_h = |wn: &str| closed_pick_h(wn) + if open_pick.as_deref() == Some(wn) { list_h } else { 0.0 };
        let open_h = base_h + list_h;
        let open_x = if narrow { (top.left() + 16.0).min(top.right() - open_w - 8.0) } else { cx - open_w / 2.0 };
        let open_rect = Rect::from_min_size(pos2(open_x, top.center().y - 16.0 - 2.0), vec2(open_w, open_h));

        let (k, morph_to_open) = match self.island_morph {
            Some((start, to_open)) => {
                let k = ((now - start) / MORPH) as f32;
                if k >= 1.0 {
                    self.island_morph = None;
                    (1.0, to_open)
                } else {
                    ui.ctx().request_repaint();
                    (k, to_open)
                }
            }
            None => (1.0, self.island),
        };
        let e = theme::spring(k);
        let (from, to) = if morph_to_open { (capsule, open_rect) } else { (open_rect, capsule) };
        let rect = lerp_rect(from, to, e);
        let radius = if morph_to_open { 16.0 + (18.0 - 16.0) * e } else { 18.0 + (16.0 - 18.0) * e };
        let layer = LayerId::new(Order::Foreground, Id::unique("island"));
        let mut iu = ui.new_child(UiBuilder::new().layer_id(layer).max_rect(rect).id_salt("island"));
        let p = iu.painter().clone();
        if self.island || self.island_morph.is_some() {
            let shadow = egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: fade(Color32::BLACK, if self.dark == Some(true) { 0.6 } else { 0.18 }) };
            p.add(shadow.as_shape(rect, paint::radius(radius)));
        }
        p.rect_filled(rect, paint::radius(radius), t.ink);
        let content_alpha = if self.island_morph.is_some() { fade_progress(k as f64 * MORPH, FADE_IN_DELAY, FADE_IN) } else { 1.0 };
        let showing_open = if self.island_morph.is_some() { morph_to_open } else { self.island };

        if !showing_open {
            let hit = Hit::new(&iu, capsule, Id::unique("island-capsule"), "Room status");
            let mut x = capsule.left() + 14.0;
            for (i, wn) in lane.iter().enumerate() {
                let (live, text) = status(wn);
                let mut c = if live { t.bg } else { ink_on(0.55) };
                if live && !self.reduce {
                    let phase = (now % 1.6) / 1.6;
                    let a = 1.0 - 0.65 * (0.5 - 0.5 * (phase * std::f64::consts::TAU).cos()) as f32;
                    c = fade(c, a);
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
                }
                let gr = Rect::from_min_size(pos2(x, capsule.center().y - 5.0), vec2(10.0, 10.0));
                glyph::who(&p, gr, wn, me, false, fade(c, content_alpha));
                x += 10.0;
                if !narrow {
                    let g = paint::line(&iu, &name_of(wn, me), theme::sans(12.5), fade(if live { t.bg } else { ink_on(0.55) }, content_alpha), 200.0);
                    let r = Rect::from_min_size(pos2(x + 5.0, capsule.center().y - g.size().y / 2.0), g.size());
                    p.galley(r.min, g.clone(), t.bg);
                    x += 5.0 + g.size().x;
                }
                let usage = snap.usage.get(wn.as_str());
                if let Some(u) = usage {
                    let track = Rect::from_min_size(pos2(x + 4.0, capsule.center().y - 1.5), vec2(METER, 3.0));
                    p.rect_filled(track, 1.5, fade(ink_on(0.22), content_alpha));
                    let fill = match u.state.as_str() {
                        "out" => t.accent,
                        "low" => t.bg,
                        _ => ink_on(0.7),
                    };
                    let fw = METER * (u.fullest() / 100.0).clamp(0.0, 1.0);
                    if fw > 0.0 {
                        p.rect_filled(Rect::from_min_size(track.min, vec2(fw, 3.0)), 1.5, fade(fill, content_alpha));
                    }
                    // Under it, a thinner bar: how full the agent's context is after its last run.
                    if let Some(pct) = u.context_pct() {
                        let ctx = Rect::from_min_size(pos2(track.left(), track.bottom() + 2.0), vec2(METER, 1.5));
                        p.rect_filled(ctx, 0.75, fade(ink_on(0.22), content_alpha));
                        let cw = METER * (pct as f32 / 100.0).clamp(0.0, 1.0);
                        if cw > 0.0 {
                            p.rect_filled(Rect::from_min_size(ctx.min, vec2(cw, 1.5)), 0.75, fade(if pct >= 75.0 { t.accent } else { ink_on(0.55) }, content_alpha));
                        }
                    }
                    x += 4.0 + METER;
                }
                let tip_rect = Rect::from_x_y_ranges(gr.left()..=x, capsule.y_range());
                if iu.rect_contains_pointer(tip_rect) {
                    let extra = usage.map(|u| format!(" \u{b7} {} \u{b7} {}", u.why(), u.context_line())).unwrap_or_default();
                    hit.resp.clone().on_hover_text(format!("{}: {text}{extra}", name_of(wn, me)));
                }
                x += if i + 1 < lane.len() { 12.0 } else { 0.0 };
            }
            x += 12.0;
            p.line_segment([pos2(x, capsule.center().y - 7.0), pos2(x, capsule.center().y + 7.0)], Stroke::new(1.0, fade(ink_on(0.25), content_alpha)));
            x += 13.0;
            let hop_c = if snap.paused { t.accent } else { ink_on(0.75) };
            p.galley(pos2(x, capsule.center().y - hop_g.size().y / 2.0), paint::line(&iu, &hop, theme::mono(12.5), fade(hop_c, content_alpha), 200.0), hop_c);
            paint::focus_ring(&p, &hit.resp, t, 16.0);
            if hit.clicked() {
                let pointer = hit.pointer();
                self.toggle_island(pointer, now);
            }
            return;
        }

        // Open: one row per participant, then the wake budget and Pause/Resume.
        let inner = rect.shrink2(vec2(16.0, 12.0));
        iu.multiply_opacity(content_alpha);
        let p = iu.painter().clone();
        let mut y = inner.top();
        for (wn, full) in lane.iter().zip(&rows) {
            let is_running = wn != me && snap.agents.get(wn.as_str()).is_some_and(|a| a.running);
            let stop_w = if is_running { 48.0 } else { 0.0 };
            glyph::who(&p, Rect::from_min_size(pos2(inner.left() + 2.0, y + 5.0), vec2(10.0, 10.0)), wn, me, false, t.bg);
            let ng = paint::line(&iu, &name_of(wn, me), theme::sans(12.5), t.bg, 58.0);
            p.galley(pos2(inner.left() + 22.0, y + 1.0), ng, t.bg);
            let sg = paint::wrapped(&iu, full, theme::sans(12.5), ink_on(0.72), inner.width() - 88.0 - stop_w);
            let h = sg.size().y.max(20.0);
            p.galley(pos2(inner.left() + 88.0, y + 1.0), sg, t.bg);
            if is_running {
                let sr = Rect::from_min_size(pos2(inner.right() - 42.0, y), vec2(42.0, 20.0));
                let shit = Hit::new(&iu, sr, Id::unique(("island-stop", wn)), &format!("Stop {}", name_of(wn, me)));
                p.rect_stroke(sr, 10.0, Stroke::new(1.0, if shit.hot() { t.accent } else { ink_on(0.35) }), StrokeKind::Inside);
                paint::centered(&p, sr, "Stop", theme::sans(11.5), if shit.hot() { t.accent } else { t.bg });
                paint::focus_ring(&p, &shit.resp, t, 10.0);
                if shit.clicked() {
                    let (client, token, agent) = (self.client.clone(), snap.token.clone(), wn.to_string());
                    crate::net::background(move || client.interrupt(&token, &agent, None), |_| {});
                }
            }
            if let Some((current, list)) = pickable(wn) {
                // The model, as a pill that opens the list; a pick applies from the next run.
                let effort = snap.agents.get(wn.as_str()).and_then(|a| a.effort.clone()).map(|e| format!(" \u{b7} {e}")).unwrap_or_default();
                let label = format!("{current}{effort}");
                let g = paint::line(&iu, &label, theme::mono(11.5), t.bg, inner.width() - 88.0 - 14.0);
                let r = Rect::from_min_size(pos2(inner.left() + 88.0, y + h + 3.0), vec2(g.size().x + 18.0 + 12.0, 20.0));
                let hit = Hit::new(&iu, r, Id::unique(("island-model", wn)), &format!("{} model", name_of(wn, me)));
                p.rect_stroke(r, 10.0, Stroke::new(1.0, ink_on(if hit.hot() { 0.6 } else { 0.35 })), StrokeKind::Inside);
                let caret_at = pos2(r.left() + 9.0 + g.size().x + 8.0, r.center().y);
                p.galley(pos2(r.left() + 9.0, r.center().y - g.size().y / 2.0), g, t.bg);
                paint::caret(&p, caret_at, 7.0, ink_on(0.72));
                paint::focus_ring(&p, &hit.resp, t, 10.0);
                if hit.clicked() {
                    self.pick_open = if self.pick_open.as_deref() == Some(wn.as_str()) { None } else { Some(wn.to_string()) };
                    self.pick_page = 0;
                }
                // Painted from the state the card was measured with, so rows never overlap.
                let mut ey = r.bottom() + 4.0;
                if open_pick.as_deref() == Some(wn.as_str()) {
                    // The list opens in place: each model is its own button, so a screen reader
                    // or automation clicks it like any other.
                    let mut oy = r.bottom() + 4.0;
                    // The current model by exact id first; a pinned name by its alias target,
                    // never the moving `default` (the server matches the same way).
                    let chosen = crate::model::find_model(&list, &current);
                    let (per, pages) = paging.unwrap_or((list.len(), 1));
                    let page = self.pick_page.min(pages - 1);
                    for (k, m) in list.iter().enumerate().skip(page * per).take(per) {
                        let on = chosen == Some(k);
                        let text = if m.label.is_empty() { m.id.clone() } else { m.label.clone() };
                        let or = Rect::from_min_size(pos2(inner.left() + 88.0, oy), vec2((inner.width() - 88.0).min(220.0), OPTION_H - 2.0));
                        let oh = Hit::new(&iu, or, Id::unique(("island-model-pick", wn, m.id.as_str())), &text);
                        if oh.hot() || on {
                            p.rect_filled(or, 6.0, ink_on(if on { 0.22 } else { 0.12 }));
                        }
                        let og = paint::line(&iu, &text, theme::sans(12.5), if on { t.bg } else { ink_on(0.8) }, or.width() - 16.0);
                        p.galley(pos2(or.left() + 8.0, or.center().y - og.size().y / 2.0), og, t.bg);
                        paint::focus_ring(&p, &oh.resp, t, 6.0);
                        if oh.clicked() {
                            self.pick_open = None;
                            if !on {
                                let (c, token, handle, model, err) = (self.client.clone(), snap.token.clone(), wn.to_string(), m.id.clone(), self.model_error.clone());
                                err.lock().expect("model error").remove(&handle);
                                let who = handle.clone();
                                // Each agent keeps its own outcome: one agent's success never hides another's refusal.
                                crate::net::background(move || c.set_model(&token, &who, &model), move |r| {
                                    let mut errs = err.lock().expect("model error");
                                    match r {
                                        Ok(_) => errs.remove(&handle),
                                        Err(e) => errs.insert(handle, e),
                                    };
                                });
                            }
                        }
                        oy += OPTION_H;
                    }
                    if pages > 1 {
                        let text = format!("More models ({} of {pages}) \u{203a}", page + 1);
                        let mr = Rect::from_min_size(pos2(inner.left() + 88.0, oy), vec2((inner.width() - 88.0).min(220.0), OPTION_H - 2.0));
                        let mh = Hit::new(&iu, mr, Id::unique(("island-model-more", wn)), "More models");
                        if mh.hot() {
                            p.rect_filled(mr, 6.0, ink_on(0.12));
                        }
                        let mg = paint::line(&iu, &text, theme::sans(12.5), ink_on(0.65), mr.width() - 16.0);
                        p.galley(pos2(mr.left() + 8.0, mr.center().y - mg.size().y / 2.0), mg, t.bg);
                        paint::focus_ring(&p, &mh.resp, t, 6.0);
                        if mh.clicked() {
                            self.pick_page = (page + 1) % pages;
                        }
                        oy += OPTION_H;
                    }
                    ey = oy + 4.0;
                }
                if let Some(e) = model_error.get(wn.as_str()) {
                    let eg = paint::line(&iu, e, theme::sans(12.0), t.accent, inner.width() - 88.0);
                    p.galley(pos2(inner.left() + 88.0, ey), eg, t.accent);
                }
            }
            let h = h + pick_h(wn);
            // Hover a row for where its usage reading came from and how old it is.
            if let Some(u) = snap.usage.get(wn.as_str()) {
                let row = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), h));
                iu.interact(row, Id::unique(("island-usage", wn)), egui::Sense::hover()).on_hover_text(u.source_line(day));
            }
            y += h + 8.0;
        }
        for (g, line) in snap.gates.iter().zip(&gate_lines) {
            let lg = paint::wrapped(&iu, line, theme::sans(12.5), ink_on(0.85), inner.width());
            let h = lg.size().y;
            p.galley(pos2(inner.left(), y), lg, t.bg);
            y += h + 6.0;
            let mut gx = inner.left();
            for (label, approve) in [("Approve", true), ("Reject", false)] {
                let lg = paint::line(&iu, label, theme::sans(13.0), if approve { t.accent } else { t.bg }, 200.0);
                let r = Rect::from_min_size(pos2(gx, y), vec2(lg.size().x + 22.0, 26.0));
                gx = r.right() + 6.0;
                let hit = Hit::new(&iu, r, Id::unique(("island-gate", g.id.as_str(), approve)), label);
                p.rect_stroke(r, 13.0, Stroke::new(1.0, if approve { t.accent } else { ink_on(0.35) }), StrokeKind::Inside);
                p.galley(pos2(r.left() + 11.0, r.center().y - lg.size().y / 2.0), lg, t.bg);
                paint::focus_ring(&p, &hit.resp, t, 13.0);
                if hit.clicked() {
                    let (c, token, gate) = (self.client.clone(), snap.token.clone(), g.clone());
                    // A refusal (the change was replaced or decided elsewhere) needs no reply here:
                    // the next snapshot shows the card as it now is, and a failed commit says why in the chat.
                    crate::net::background(move || c.gate(&token, &gate, approve), |_| ());
                }
            }
            y += 26.0 + 10.0;
        }
        p.line_segment([pos2(inner.left(), y), pos2(inner.right(), y)], Stroke::new(1.0, ink_on(0.18)));
        y += 8.0;
        let mono_text = if snap.paused { "agents will not wake each other".to_string() } else { format!("wakes {} of {}", snap.hop, snap.budget) };
        let mg = paint::line(&iu, &mono_text, theme::mono(12.0), ink_on(0.72), inner.width() - 150.0);
        p.galley(pos2(inner.left(), y + 13.0 - mg.size().y / 2.0), mg, t.bg);
        let mut bx = inner.right();
        let mut pill = |label: &str, on: bool, id: &str| -> (bool, bool) {
            let g = paint::line(&iu, label, theme::sans(13.0), if on { t.accent } else { t.bg }, 200.0);
            let r = Rect::from_min_size(pos2(bx - g.size().x - 22.0, y), vec2(g.size().x + 22.0, 26.0));
            bx = r.left() - 6.0;
            let hit = Hit::new(&iu, r, Id::unique(id), label);
            p.rect_stroke(r, 13.0, Stroke::new(1.0, if on { t.accent } else { ink_on(0.35) }), StrokeKind::Inside);
            p.galley(pos2(r.left() + 11.0, r.center().y - g.size().y / 2.0), g, t.bg);
            paint::focus_ring(&p, &hit.resp, t, 13.0);
            (hit.clicked(), hit.pointer())
        };
        let (done, done_ptr) = pill("Done", false, "island-done");
        let (pause, _) = pill(if snap.paused { "Resume" } else { "Pause" }, snap.paused, "island-pause");
        if pause {
            let c = self.client.clone();
            let token = snap.token.clone();
            let paused = !snap.paused;
            crate::net::background(move || c.pause(&token, paused), |_| ());
        }
        if done {
            self.toggle_island(done_ptr, now);
        }
        let _ = Align2::CENTER_CENTER;
    }
}

pub fn lerp_rect(a: Rect, b: Rect, t: f32) -> Rect {
    Rect::from_min_max(a.min + (b.min - a.min) * t, a.max + (b.max - a.max) * t)
}

/// 0 → 1 over `dur` seconds after `delay`.
pub fn fade_progress(elapsed: f64, delay: f64, dur: f64) -> f32 {
    (((elapsed - delay) / dur).clamp(0.0, 1.0)) as f32
}
