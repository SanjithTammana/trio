//! The group chat as a lane log: a three-column gutter (you, Claude, Codex) carries each line's
//! sender as a solid glyph in its own lane and anyone it addresses as a hollow one, so who is
//! talking to whom reads down the page without colour. Click a line for its detail.

use crate::app::{Open, Panel, TrioApp};
use crate::model::{lanes, name_of, time_label, Message, Snapshot};
use crate::paint::{self, Hit};
use crate::theme::{self, mix, Tokens};
use crate::glyph;
use eframe::egui::{self, pos2, vec2, Id, Key, KeyboardShortcut, Modifiers, Painter, Rect, Stroke, StrokeKind, UiBuilder};
use std::sync::{Arc, Mutex};

/// The draft once a send of `sent` has landed: what was added after it stays; a draft that no
/// longer starts with what was sent (edited during the send) is left alone rather than lost.
fn after_send(draft: &str, sent: &str) -> String {
    match draft.strip_prefix(sent) {
        Some(rest) => rest.trim_start().to_string(),
        None => draft.to_string(),
    }
}

/// What the composer says about a draft's length: nothing while it is short, how much is left
/// near MAX, and past it the headline the message will have.
fn split_hint(draft: &str) -> Option<String> {
    let n = draft.trim().chars().count();
    if n > MAX {
        let (head, _) = crate::model::split_for_send(draft);
        Some(format!("Headline: {head}  \u{b7}  the full text opens as its detail"))
    } else if n + 20 > MAX {
        Some(format!("{} left before the first sentence becomes the headline", MAX - n))
    } else {
        None
    }
}

/// Past this many characters a message is split into a headline and its detail (`model::split_for_send`).
const MAX: usize = 140;
const COL: f32 = 1040.0;
/// Gutter width: 20 px per lane (you, then each agent).
fn gut(me: &str) -> f32 {
    20.0 * lanes(me).len() as f32
}
const GAP: f32 = 12.0;
const HEAD: f32 = 32.0;

/// One attached file on its way into the next message.
#[derive(Clone)]
pub enum Att {
    Sending,
    Ready(String),
    Failed(String),
}

#[derive(Default)]
pub struct ChatState {
    /// Files for the next message, as (name, state); filled from worker threads.
    /// Each is (id, name, state): the id, never the position, finds it again from a worker.
    pub attached: Arc<Mutex<Vec<(u64, String, Att)>>>,
    /// The attachments the send in flight carries: only these leave the list when it lands.
    sent_files: Vec<u64>,
    /// The draft as it was sent: only that leaves the box when the send lands (dictation or typing
    /// that arrived meanwhile stays).
    sent_draft: String,
    /// Read agents' replies aloud, and the last message already read (or skipped).
    pub read_aloud: bool,
    pub spoken_upto: Option<String>,
    pub speaker: Option<crate::speech::Speaker>,
    /// Speech to text on the device (whisper.cpp), when built with the `dictation` feature.
    #[cfg(feature = "dictation")]
    pub dictation: crate::dictate::Dictation,
    pub draft: String,
    pub focus: bool,
    busy: bool,
    pub(crate) error: Option<String>,
    sent: Arc<Mutex<Option<Result<(), String>>>>,
    to_bottom: bool,
    composer_h: f32,
}

/// Lane hairlines and the sender/addressee glyphs for one row.
#[allow(clippy::too_many_arguments)]
fn gutter(p: &Painter, rect: Rect, from: &str, to: &[String], me: &str, t: &Tokens, top: f32, sys: bool) {
    let lane_c = mix(t.line, 0.4, t.line2);
    for i in 0..lanes(me).len() {
        let x = rect.left() + 9.5 + 20.0 * i as f32;
        p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.0, lane_c));
    }
    for (i, l) in lanes(me).iter().enumerate() {
        let sender = from == l;
        let addressed = !sender && (to.iter().any(|w| w == l) || (l != me && (to.iter().any(|w| w == "both" || w == "all") || crate::model::roles_of(l).iter().any(|r| to.contains(r)))));
        if !(sender || addressed) {
            continue;
        }
        let g = Rect::from_min_size(pos2(rect.left() + 20.0 * i as f32 + 5.0, rect.top() + top), vec2(10.0, 10.0));
        p.rect_filled(g.expand(3.0), 0.0, t.bg);
        let c = if sys || addressed { t.ink3 } else { t.ink };
        glyph::who(p, g, l, me, addressed, c);
    }
}

pub fn show(ui: &mut egui::Ui, app: &mut TrioApp, snap: &Snapshot, t: &Tokens, day: &str) -> Option<Open> {
    let me = snap.me.as_str();
    let area = ui.max_rect();
    let max_comp = (area.height() * 0.45).max(90.0);
    let comp_h = (if app.chat.composer_h > 0.0 { app.chat.composer_h } else { 110.0 }).min(max_comp);
    let log_rect = Rect::from_min_max(area.min, pos2(area.right(), area.bottom() - comp_h));
    let comp_rect = Rect::from_min_max(pos2(area.left(), log_rect.bottom()), area.max);
    let rows: Vec<&Message> = snap.messages.iter().filter(|m| !(m.kind == "status" && m.from != "trio")).collect();
    let mut open = None;

    // Settle a finished send.
    if let Some(r) = app.chat.sent.lock().expect("sent").take() {
        app.chat.busy = false;
        match r {
            Ok(()) => {
                let sent = std::mem::take(&mut app.chat.sent_draft);
                app.chat.draft = after_send(&app.chat.draft, &sent);
                let sent = std::mem::take(&mut app.chat.sent_files);
                app.chat.attached.lock().expect("attached").retain(|(id, _, _)| !sent.contains(id));
                app.chat.error = None;
                app.chat.to_bottom = true;
            }
            Err(e) => app.chat.error = Some(e),
        }
    }

    // ---------- log ----------
    let mut log = ui.new_child(UiBuilder::new().max_rect(log_rect).id_salt("log"));
    log.set_clip_rect(log_rect);
    let to_bottom = std::mem::take(&mut app.chat.to_bottom);
    egui::ScrollArea::vertical().id_salt("chat-log").stick_to_bottom(true).auto_shrink([false, false]).show(&mut log, |ui| {
        let full = ui.max_rect();
        let col_w = COL.min(full.width());
        let left = full.center().x - col_w / 2.0 + 16.0;
        let width = col_w - 32.0;
        let gw = gut(me);
        let text_x = left + gw + GAP;
        let text_w = width - gw - GAP;
        ui.allocate_exact_size(vec2(full.width(), HEAD), egui::Sense::hover());
        if rows.is_empty() {
            let (r, _) = ui.allocate_exact_size(vec2(full.width(), 120.0), egui::Sense::hover());
            let g = paint::wrapped(ui, "Nothing yet. Say something, or type trio in a Claude Code or Codex session in this folder.", theme::sans(14.0), t.ink3, width);
            ui.painter().galley(pos2(r.center().x - g.size().x / 2.0, r.top() + 48.0), g, t.ink3);
        }
        for (i, m) in rows.iter().enumerate() {
            let to = &m.mentions;
            if m.kind != "message" || m.from == "trio" {
                let mut job = egui::text::LayoutJob::default();
                if !m.summary.to_lowercase().starts_with(&m.from) {
                    job.append(&format!("{} ", name_of(&m.from, me)), 0.0, paint::fmt(theme::mono(11.5), t.ink2));
                }
                job.append(&format!("{} · {}", m.summary, time_label(&m.at, day)), 0.0, paint::fmt(theme::mono(11.5), t.ink3));
                job.wrap.max_width = text_w;
                let g = paint::job(ui, job);
                let h = g.size().y + 6.0;
                let (r, _) = ui.allocate_exact_size(vec2(full.width(), h), egui::Sense::hover());
                if ui.is_rect_visible(r) {
                    let p = ui.painter();
                    gutter(p, Rect::from_min_size(pos2(left, r.top()), vec2(gw, h)), &m.from, to, me, t, 7.0, true);
                    p.galley(pos2(text_x, r.top() + 3.0), g, t.ink3);
                }
                continue;
            }
            let prev = i.checked_sub(1).map(|j| rows[j]);
            let head = prev.is_none_or(|p| p.from != m.from || p.kind != "message" || p.at.get(..15) != m.at.get(..15));
            let mine = m.from == me;
            // Body: summary, then up to four item chips and "more ›" on the last line if they fit.
            let body_w = text_w;
            let g = paint::wrapped(ui, &m.summary, theme::sans(14.0), if mine { t.ink2 } else { t.ink }, body_w);
            let extras: Vec<(String, egui::Vec2)> = m.items.iter().take(4).map(|it| (it.clone(), paint::chip_size(ui, it))).collect();
            let more = m.has_detail.then(|| paint::line(ui, "more ›", theme::sans(12.0), t.ink3, 100.0));
            let extra_w: f32 = extras.iter().map(|(_, s)| s.x + 4.0).sum::<f32>() + if extras.is_empty() { 0.0 } else { 2.0 } + more.as_ref().map_or(0.0, |m| m.size().x + 6.0);
            let last_end = g.rows.last().map_or(0.0, |r| r.pos.x + r.row.size.x);
            let inline = last_end + extra_w <= body_w;
            let line_h = 14.0 * 1.45;
            let body_h = g.size().y.max(line_h) + if inline || extra_w == 0.0 { 0.0 } else { line_h };
            let hdr_h = if head { 3.0 + 18.0 } else { 0.0 };
            let pad = if head { 12.0 } else { 0.0 };
            let h = pad + hdr_h + body_h + 4.0;
            let (r, _) = ui.allocate_exact_size(vec2(full.width(), h), egui::Sense::hover());
            let body_rect = Rect::from_min_size(pos2(text_x - 8.0, r.top() + pad + hdr_h), vec2(body_w + 16.0, body_h + 4.0));
            app.anchors.insert(m.id.clone(), body_rect);
            if !ui.is_rect_visible(r) {
                continue;
            }
            let label = format!("{}: {}. Open detail", name_of(&m.from, me), m.summary);
            let hit = Hit::new(ui, body_rect, Id::unique(("msg", &m.id, i)), &label);
            let p = ui.painter();
            gutter(p, Rect::from_min_size(pos2(left, r.top()), vec2(gw, h)), &m.from, to, me, t, if head { 21.0 } else { 8.0 }, false);
            if head {
                let ng = paint::line(ui, &name_of(&m.from, me), theme::bold(12.5), t.ink, 300.0);
                let tg = paint::line(ui, &time_label(&m.at, day), theme::mono(11.0), t.ink3, 120.0);
                let y = r.top() + pad + 3.0;
                p.galley(pos2(text_x, y), ng.clone(), t.ink);
                p.galley(pos2(text_x + ng.size().x + 8.0, y + 2.0), tg, t.ink3);
            }
            if hit.hot() {
                p.rect_filled(body_rect, 6.0, t.sunk);
            }
            let bx = text_x;
            let by = body_rect.top() + 2.0;
            p.galley(pos2(bx, by), g.clone(), t.ink);
            let (mut cx, cy) = if inline { (bx + last_end + 6.0, by + g.size().y - line_h) } else { (bx, by + g.size().y) };
            for (it, s) in &extras {
                paint::chip(ui, p, pos2(cx, cy + (line_h - s.y) / 2.0), it, t, false);
                cx += s.x + 4.0;
            }
            if let Some(mg) = more {
                cx += if extras.is_empty() { 0.0 } else { 2.0 };
                p.galley(pos2(cx, cy + (line_h - mg.size().y) / 2.0), mg, t.ink3);
            }
            paint::focus_ring(p, &hit.resp, t, 6.0);
            if hit.clicked() {
                open = Some(Open { panel: Panel::Message((*m).clone()), from: body_rect, pointer: hit.pointer() });
            }
        }
        ui.allocate_exact_size(vec2(full.width(), 20.0), egui::Sense::hover());
        if to_bottom {
            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
        }

        // Sticky lanes head, painted over whatever scrolled under it.
        let clip = ui.clip_rect();
        let head = Rect::from_min_size(pos2(full.left(), clip.top()), vec2(full.width(), HEAD));
        let p = ui.painter().with_clip_rect(clip);
        p.rect_filled(head, 0.0, t.bg);
        for (i, l) in lanes(me).iter().enumerate() {
            let g = Rect::from_min_size(pos2(left + 20.0 * i as f32 + 5.0, head.top() + 13.0), vec2(10.0, 10.0));
            glyph::who(&p, g, l, me, false, t.ink3);
            let tip = ui.interact(g.expand(5.0), Id::unique(("lane", i)), egui::Sense::hover());
            tip.on_hover_text(name_of(l, me));
        }
        if !rows.is_empty() {
            let lg = paint::line(ui, &lanes(me).iter().map(|l| name_of(l, me)).collect::<Vec<_>>().join(" · "), theme::sans(11.0), t.ink3, text_w);
            p.galley(pos2(text_x, head.top() + 18.0 - lg.size().y / 2.0), lg, t.ink3);
        }
    });

    // ---------- composer ----------
    let p = ui.painter();
    p.rect_filled(comp_rect, 0.0, t.bg);
    p.line_segment([comp_rect.left_top(), comp_rect.right_top()], Stroke::new(1.0, t.line));
    let col_w = COL.min(comp_rect.width());
    let inner = Rect::from_min_max(pos2(comp_rect.center().x - col_w / 2.0 + 16.0, comp_rect.top() + 10.0), pos2(comp_rect.center().x + col_w / 2.0 - 16.0, comp_rect.bottom() - 14.0));
    let mut cu = ui.new_child(UiBuilder::new().max_rect(inner).id_salt("composer"));
    let start_y = inner.top();

    // Tools: @mentions and the length counter.
    let mut x = inner.left();
    let tools_y = start_y;
    // Every agent keeps its chip. One that is on or attached, or that already posts here (a room
    // whose agents join through their own sessions binds none), is live; the rest are drawn dim
    // and named "(off)", since nothing in this room would run them.
    let (on, live_roles) = crate::model::mentionable();
    let mut live: Vec<String> = on;
    for m in &snap.messages {
        if m.from != me && m.from != "trio" && !live.contains(&m.from) {
            live.push(m.from.clone());
        }
    }
    let mut chips: Vec<String> = Vec::new();
    for w in crate::model::agent_names().into_iter().chain(live.iter().cloned()).chain(live_roles.iter().cloned()).chain(["all".to_string()]) {
        if !chips.contains(&w) {
            chips.push(w);
        }
    }
    let is_live = |w: &str| live.iter().any(|l| l == w) || live_roles.iter().any(|r| r == w) || (w == "all" && !live.is_empty());
    if live.is_empty() {
        // Nobody would answer yet: the first chip adds an agent (the guide's agents step, for this room).
        let label = "+ Add an agent";
        let g = paint::line(&cu, label, theme::sans(12.5), t.ink, 160.0);
        let r = Rect::from_min_size(pos2(x, tools_y), g.size() + vec2(14.0, 2.0));
        x = r.right() + 4.0;
        let hit = Hit::new(&cu, r, Id::unique("mention-add-agent"), "Add an agent");
        let p = cu.painter();
        p.rect_stroke(r, 5.0, Stroke::new(1.0, if hit.hot() { t.ink2 } else { t.line2 }), StrokeKind::Inside);
        p.galley(pos2(r.left() + 7.0, r.top() + 1.0), g, t.ink);
        paint::focus_ring(p, &hit.resp, t, 5.0);
        if hit.clicked() {
            let _ = crate::home::spawn_window(&["--agents".to_string(), crate::roomid::display(app.client().room_dir())]);
        }
    }
    for w in chips.iter().map(String::as_str) {
        let label = format!("@{w}");
        let g = paint::line(&cu, &label, theme::mono(12.0), t.ink2, 100.0);
        let r = Rect::from_min_size(pos2(x, tools_y), g.size() + vec2(14.0, 2.0));
        x = r.right() + 4.0;
        let on = is_live(w);
        let name = if on { format!("Mention {}", name_of(w, me)) } else { format!("Mention {} (off)", name_of(w, me)) };
        let hit = Hit::new(&cu, r, Id::unique(("mention", w)), &name);
        if !on {
            hit.resp.clone().on_hover_text("Off in this room: add it, or let its own session join");
        }
        let p = cu.painter();
        p.rect_stroke(r, 5.0, Stroke::new(1.0, if hit.hot() { t.line2 } else { t.line }), StrokeKind::Inside);
        let ink = if !on { t.ink3 } else if hit.hot() { t.ink } else { t.ink2 };
        p.galley(pos2(r.left() + 7.0, r.top() + 1.0), paint::line(&cu, &label, theme::mono(12.0), ink, 100.0), t.ink2);
        paint::focus_ring(p, &hit.resp, t, 5.0);
        if hit.clicked() {
            let d = &mut app.chat.draft;
            if !d.contains(&label) {
                *d = format!("{label} {d}").trim_end().to_string() + " ";
            }
            app.chat.focus = true;
        }
    }
    // Not a limit: a message is a headline (what the chat, map and agents scan) plus a detail. A
    // short one is all headline; past MAX the first sentence becomes the headline and the whole
    // text its detail. So nothing shows until that is near, then where the split will fall.
    if let Some(hint) = split_hint(&app.chat.draft) {
        let room = (inner.width() - (x - inner.left()) - 8.0).max(80.0);
        let mut job = egui::text::LayoutJob::single_section(hint, paint::fmt(theme::sans(11.5), t.ink3));
        job.wrap = egui::text::TextWrapping::truncate_at_width(room);
        let cg = cu.fonts_mut(|f| f.layout_job(job));
        cu.painter().galley(pos2(inner.right() - cg.size().x, tools_y + 2.0), cg, t.ink3);
    }

    // The box: textarea and Send.
    let box_top = tools_y + 20.0 + 6.0;
    let send_g = paint::line(&cu, "Send", theme::sans(13.0), t.bg, 100.0);
    let send_w = send_g.size().x + 24.0;
    let text_w = inner.width() - 12.0 - 7.0 - 8.0 - send_w;
    let edit_id = Id::unique("composer-text");
    // Reserve the box shapes now so they sit under the text; filled in once its height is known.
    let box_bg = cu.painter().add(egui::Shape::Noop);
    let box_line = cu.painter().add(egui::Shape::Noop);
    let mut eu = cu.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(inner.left() + 12.0, box_top + 7.0), vec2(text_w, 180.0))).id_salt("edit"));
    let had_focus = eu.memory(|m| m.has_focus(edit_id));
    let enter = had_focus && eu.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift && !i.events.iter().any(|e| matches!(e, egui::Event::Ime(_))));
    let edit = egui::ScrollArea::vertical().id_salt("composer-scroll").max_height(180.0).auto_shrink([false, true]).show(&mut eu, |ui| {
        ui.add(
            egui::TextEdit::multiline(&mut app.chat.draft)
                .id(edit_id)
                .frame(egui::Frame::NONE)
                .font(theme::sans(14.0))
                .text_color(t.ink)
                .desired_width(text_w)
                .desired_rows(1)
                .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                .hint_text(egui::RichText::new("Message the room   ( / to focus, Enter to send, Shift+Enter for a new line )").color(t.ink3)),
        )
    });
    let resp = edit.inner;
    if app.chat.focus {
        resp.request_focus();
        app.chat.focus = false;
    }
    if resp.has_focus() && eu.input(|i| i.key_pressed(Key::Escape)) {
        resp.surrender_focus();
    }
    let text_h = edit.content_size.y.clamp(24.0, 180.0);
    let box_rect = Rect::from_min_size(pos2(inner.left(), box_top), vec2(inner.width(), text_h + 14.0));
    let p = cu.painter();
    p.set(box_bg, egui::epaint::RectShape::filled(box_rect, 10.0, t.surface));
    p.set(box_line, egui::epaint::RectShape::stroke(box_rect, 10.0, Stroke::new(1.0, if resp.has_focus() { t.ink3 } else { t.line2 }), StrokeKind::Inside));
    let send_rect = Rect::from_min_size(pos2(box_rect.right() - 7.0 - send_w, box_rect.bottom() - 7.0 - 26.0), vec2(send_w, 26.0));
    // A room whose attachments were turned off sends none: files staged before the change go.
    if !snap.attachments {
        app.chat.attached.lock().expect("attached").retain(|(_, _, a)| matches!(a, Att::Sending));
    }
    let mut bottom = box_rect.bottom();
    // Under the box: attach, read aloud, and the files waiting to go with the next message.
    let shown: Vec<(u64, String, Att)> = app.chat.attached.lock().expect("attached").clone();
    bottom = actions_row(ui, &cu, app, snap, t, inner, bottom, &shown, resp.has_focus());
    // Read again after the row: a drop, paste or removal this frame changes what Send takes.
    let files: Vec<(u64, String, Att)> = app.chat.attached.lock().expect("attached").clone();
    let ready: Vec<String> = files.iter().filter_map(|(_, _, a)| if let Att::Ready(l) = a { Some(l.clone()) } else { None }).collect();
    let ready_ids: Vec<u64> = files.iter().filter(|(_, _, a)| matches!(a, Att::Ready(_))).map(|(id, _, _)| *id).collect();
    let sending = files.iter().any(|(_, _, a)| matches!(a, Att::Sending));
    // A file that failed must be removed (or attached again) first: never send without it unsaid.
    let failed = files.iter().any(|(_, _, a)| matches!(a, Att::Failed(_)));
    let can = (!app.chat.draft.trim().is_empty() || !ready.is_empty()) && !app.chat.busy && !sending && !failed;
    let send_hit = Hit::with(&cu, send_rect, Id::unique("send"), if failed { "Send (remove the files that failed first)" } else { "Send" }, can);
    let alpha = if can { 1.0 } else { 0.3 };
    p.rect_filled(send_rect, 7.0, theme::fade(t.ink, alpha));
    p.galley(pos2(send_rect.left() + 12.0, send_rect.center().y - send_g.size().y / 2.0), paint::line(&cu, "Send", theme::sans(13.0), theme::fade(t.bg, alpha.max(0.6)), 100.0), t.bg);
    paint::focus_ring(p, &send_hit.resp, t, 7.0);
    if let Some(e) = &app.chat.error {
        let eg = paint::wrapped(&cu, e, theme::sans(12.5), t.accent, inner.width());
        p.galley(pos2(inner.left(), bottom + 6.0), eg.clone(), t.accent);
        bottom += 6.0 + eg.size().y;
    }
    if (enter || send_hit.clicked()) && can {
        if enter {
            // The Enter keystroke itself must not leave a newline behind.
            while app.chat.draft.ends_with('\n') {
                app.chat.draft.pop();
            }
        }
        app.chat.busy = true;
        app.chat.error = None;
        let c = app.client().clone();
        let token = snap.token.clone();
        let text = app.chat.draft.trim().to_string();
        let slot = app.chat.sent.clone();
        let ctx = ui.ctx().clone();
        app.chat.sent_files = ready_ids;
        app.chat.sent_draft = app.chat.draft.clone();
        crate::net::background(move || c.say_with(&token, &text, &ready), move |r| {
            *slot.lock().expect("sent") = Some(r);
            ctx.request_repaint();
        });
    }
    let h = bottom + 14.0 - comp_rect.top();
    if (h - app.chat.composer_h).abs() > 0.5 {
        app.chat.composer_h = h;
        ui.ctx().request_repaint();
    }
    open
}


/// The dictate button: click to listen, click again to have the words typed into the draft.
#[cfg(feature = "dictation")]
fn dictation(cu: &egui::Ui, app: &mut TrioApp, snap: &Snapshot, x: &mut f32, action: &dyn Fn(&egui::Ui, &mut f32, &str, &str, bool) -> bool) {
    use crate::dictate::Phase;
    let d = &mut app.chat.dictation;
    if let Some(text) = d.poll() {
        let draft = &mut app.chat.draft;
        if !draft.is_empty() && !draft.ends_with(char::is_whitespace) {
            draft.push(' ');
        }
        draft.push_str(&text);
        app.chat.focus = true;
    }
    app.chat.dictation.seen();
    let phase = app.chat.dictation.phase();
    let label = match phase {
        Phase::Idle => "Dictate".to_string(),
        Phase::Preparing => "Getting ready\u{2026} \u{b7} click to cancel".to_string(),
        Phase::Fetching => format!("Getting the speech model ({} MB)\u{2026} \u{b7} click to cancel", crate::dictate::model().mb),
        // The dot grows with the microphone level, so it is plain that it hears.
        Phase::Listening => format!("{} Listening \u{b7} click to stop", if app.chat.dictation.level() > 0.05 { "\u{2022}" } else { "\u{b7}" }),
        Phase::Working => "Writing it down\u{2026}".to_string(),
    };
    if phase != Phase::Idle {
        cu.ctx().request_repaint_after(std::time::Duration::from_millis(80));
    }
    if action(cu, x, &label, "Dictate", phase == Phase::Listening) {
        let words = crate::dictate::vocabulary(snap.graph.items.iter().map(|i| i.id.as_str()).chain(snap.agents.keys().map(String::as_str)));
        app.chat.dictation.toggle(words);
    }
    if phase == Phase::Idle {
        let m = crate::dictate::model();
        let name = format!("Dictation model: {}", m.label);
        if action(cu, x, m.label, &name, false) {
            crate::dictate::set_model(crate::dictate::next_model(m));
        }
    }
    if let Some(e) = app.chat.dictation.error.take() {
        app.chat.error = Some(e);
    }
}

/// Attach, read aloud, and the attached files. Returns the new bottom of the composer.
#[allow(clippy::too_many_arguments)]
fn actions_row(ui: &egui::Ui, cu: &egui::Ui, app: &mut TrioApp, snap: &Snapshot, t: &Tokens, inner: Rect, top: f32, files: &[(u64, String, Att)], typing: bool) -> f32 {
    let y = top + 6.0;
    let mut x = inner.left();
    let action = |cu: &egui::Ui, x: &mut f32, label: &str, name: &str, on: bool| -> bool {
        let g = paint::line(cu, label, theme::sans(12.5), if on { t.ink } else { t.ink2 }, 200.0);
        let r = Rect::from_min_size(pos2(*x, y), g.size() + vec2(14.0, 4.0));
        *x = r.right() + 6.0;
        let hit = Hit::new(cu, r, Id::unique(("composer-action", name)), name);
        let p = cu.painter();
        if on {
            p.rect_filled(r, 6.0, t.surface);
        }
        p.rect_stroke(r, 6.0, Stroke::new(1.0, if hit.hot() { t.line2 } else { t.line }), StrokeKind::Inside);
        p.galley(pos2(r.left() + 7.0, r.top() + 2.0), g, t.ink2);
        paint::focus_ring(p, &hit.resp, t, 6.0);
        hit.clicked()
    };
    if HAS_PICKER && snap.attachments && action(cu, &mut x, "Attach files\u{2026}", "Attach files", false) {
        pick_files(app, snap);
    }
    #[cfg(feature = "dictation")]
    dictation(cu, app, snap, &mut x, &action);
    let speak_label = if app.chat.read_aloud { "Reading replies aloud" } else { "Read replies aloud" };
    if action(cu, &mut x, speak_label, speak_label, app.chat.read_aloud) {
        app.chat.read_aloud = !app.chat.read_aloud;
        // From now on: never read the history out.
        app.chat.spoken_upto = snap.messages.last().map(|m| m.id.clone());
        if app.chat.read_aloud {
            app.chat.speaker.get_or_insert_with(crate::speech::Speaker::new);
        } else if let Some(s) = &app.chat.speaker {
            s.stop();
        }
    }
    // Files dropped on the window, or an image pasted while typing.
    let dropped = ui.ctx().input(|i| i.raw.dropped_files.clone());
    if !dropped.is_empty() {
        if snap.attachments {
            for f in dropped {
                let path = f.path();
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
                // Streamed from disk on a worker: a large drop never stalls the window or fills memory.
                let src = if path.as_os_str().is_empty() { f.bytes().map(crate::net::Upload::Bytes) } else { Ok(crate::net::Upload::File(path.to_path_buf())) };
                match src {
                    Ok(src) => upload(app, snap, name, src),
                    Err(e) => app.chat.error = Some(format!("{name}: {e}")),
                }
            }
        } else {
            app.chat.error = Some("Attachments are off in this room: turn them on in the room menu".into());
        }
    }
    // Text pastes as usual; an image on the clipboard (a screenshot) arrives as its own event and
    // is attached as a PNG.
    let pasted: Vec<std::sync::Arc<egui::ColorImage>> =
        ui.ctx().input(|i| i.events.iter().filter_map(|e| if let egui::Event::PasteImage(img) = e { Some(img.clone()) } else { None }).collect());
    if typing && snap.attachments {
        for img in pasted {
            match png_of(&img) {
                Some(png) => upload(app, snap, format!("pasted-{}.png", chrono::Local::now().format("%H%M%S")), crate::net::Upload::Bytes(png)),
                None => app.chat.error = Some("the pasted image could not be read".into()),
            }
        }
    }
    let mut bottom = y + 22.0;
    // The files waiting to go, each with a way to take it back.
    if !files.is_empty() {
        let mut fx = inner.left();
        let mut fy = bottom + 6.0;
        let mut remove: Option<u64> = None;
        for (id, name, state) in files.iter() {
            let (label, ink) = match state {
                Att::Sending => (format!("{name}  sending\u{2026}"), t.ink3),
                Att::Ready(_) => (format!("{name}  \u{d7}"), t.ink2),
                Att::Failed(e) => (format!("{name}: {e}  \u{d7}"), t.accent),
            };
            let g = paint::line(cu, &label, theme::mono(11.5), ink, inner.width() - 20.0);
            let mut r = Rect::from_min_size(pos2(fx, fy), g.size() + vec2(14.0, 4.0));
            if r.right() > inner.right() && fx > inner.left() {
                fx = inner.left();
                fy += 24.0;
                r = Rect::from_min_size(pos2(fx, fy), g.size() + vec2(14.0, 4.0));
            }
            fx = r.right() + 6.0;
            let hit = Hit::new(cu, r, Id::unique(("attached", *id)), &format!("Remove {name}"));
            let p = cu.painter();
            p.rect_stroke(r, 6.0, Stroke::new(1.0, if hit.hot() { t.line2 } else { t.line }), StrokeKind::Inside);
            p.galley(pos2(r.left() + 7.0, r.top() + 2.0), g, ink);
            paint::focus_ring(p, &hit.resp, t, 6.0);
            if hit.clicked() && !matches!(state, Att::Sending) {
                remove = Some(*id);
            }
            bottom = r.bottom();
        }
        if let Some(id) = remove {
            // The copy stays in .trio/files; it just will not be named in the message.
            app.chat.attached.lock().expect("attached").retain(|(x, _, _)| *x != id);
        }
    }
    bottom
}

/// Send a file to the room on a worker thread, tracking it in the attached list.
fn upload(app: &TrioApp, snap: &Snapshot, name: String, src: crate::net::Upload) {
    let list = app.chat.attached.clone();
    let id = next_id();
    list.lock().expect("attached").push((id, name.clone(), Att::Sending));
    let (c, token, max) = (app.client().clone(), snap.token.clone(), snap.attach_max_mb);
    crate::net::background(move || c.attach(&token, &name, src, max), move |r| settle(&list, id, r));
}

/// Where the system has a file picker (Windows and macOS through rfd).
const HAS_PICKER: bool = cfg!(any(windows, target_os = "macos"));

fn next_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Record an upload's outcome on its own entry, if it is still listed.
fn settle(list: &Mutex<Vec<(u64, String, Att)>>, id: u64, r: Result<String, String>) {
    if let Some(slot) = list.lock().expect("attached").iter_mut().find(|(x, _, _)| *x == id) {
        slot.2 = match r {
            Ok(line) => Att::Ready(line),
            Err(e) => Att::Failed(e),
        };
    }
    crate::net::wake_ui();
}

/// The system's file picker, off the UI thread; each file chosen is uploaded.
fn pick_files(app: &TrioApp, snap: &Snapshot) {
    #[cfg(any(windows, target_os = "macos"))]
    {
        let (list, c, token, max) = (app.chat.attached.clone(), app.client().clone(), snap.token.clone(), snap.attach_max_mb);
        std::thread::spawn(move || {
            let Some(paths) = crate::effects::outside("file dialog", || rfd::FileDialog::new().set_title("Attach files").pick_files(), || None) else { return };
            // Every chosen file is listed (as sending) before the first uploads, so Send waits for
            // the whole selection.
            let batch: Vec<(u64, String, std::path::PathBuf)> = paths
                .into_iter()
                .map(|p| (next_id(), p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into()), p))
                .collect();
            list.lock().expect("attached").extend(batch.iter().map(|(id, name, _)| (*id, name.clone(), Att::Sending)));
            crate::net::wake_ui();
            for (id, name, p) in batch {
                let r = c.attach(&token, &name, crate::net::Upload::File(p), max);
                settle(&list, id, r);
            }
        });
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (app, snap);
    }
}

/// A pasted image as a PNG.
fn png_of(img: &egui::ColorImage) -> Option<Vec<u8>> {
    let [w, h] = img.size;
    let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, u32::try_from(w).ok()?, u32::try_from(h).ok()?);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().ok()?;
        wr.write_image_data(&rgba).ok()?;
    }
    Some(out)
}

/// Read new replies aloud (called each frame; cheap when nothing is new).
pub fn read_new(app: &mut TrioApp, snap: &Snapshot) {
    if !app.chat.read_aloud {
        return;
    }
    let me = snap.me.as_str();
    let start = match &app.chat.spoken_upto {
        Some(id) => match snap.messages.iter().position(|m| &m.id == id) {
            Some(i) => i + 1,
            // The place was lost (history replaced or replayed): carry on from the newest, silently.
            None => snap.messages.len(),
        },
        // Turned on in an empty room: everything that arrives is new.
        None => 0,
    };
    let fresh: Vec<&Message> = snap.messages[start.min(snap.messages.len())..].iter().filter(|m| m.from != me && m.from != "trio" && m.kind != "status").collect();
    if let Some(last) = snap.messages.last() {
        app.chat.spoken_upto = Some(last.id.clone());
    }
    // Only the newest reply is spoken: each new one cuts the last.
    if let (Some(m), Some(s)) = (fresh.last(), &app.chat.speaker) {
        s.say(&crate::speech::spoken(&name_of(&m.from, me), &m.summary));
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_landed_send_keeps_what_was_added_meanwhile() {
        assert_eq!(after_send("PRG1 go", "PRG1 go"), "");
        assert_eq!(after_send("PRG1 go and rerun lot A", "PRG1 go"), "and rerun lot A");
        assert_eq!(after_send("PRG2 changed", "PRG1 go"), "PRG2 changed");
    }

    #[test]
    fn the_length_hint_is_quiet_then_shows_the_headline() {
        assert_eq!(split_hint("PRG1 look at lot A"), None, "a short message says nothing");
        assert!(split_hint(&"a".repeat(130)).unwrap().starts_with("10 left"));
        let long = format!("Stalls on lot A look shifted by half a pitch. {}", "More detail here. ".repeat(10));
        assert_eq!(split_hint(&long).unwrap(), "Headline: Stalls on lot A look shifted by half a pitch.  \u{b7}  the full text opens as its detail");
    }
}
