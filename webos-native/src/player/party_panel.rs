//! The watch party's panel in the player (nebula-player's party card, on the TV): the code with its QR and link,
//! who is in it and what each is doing, the chat, and Write a message on the on-screen keyboard. The host can take
//! someone out from their row. Chat from others also passes over the picture for a moment while the panel is shut.
use super::pointer;
use super::PlayerScreen;
use crate::keys::{Keyboard, Typed};
use crate::render::{Renderer, WHITE};
use crate::sheet::{Pick, Sheet};
use crate::text::{Text, KICKER, MONO, REGULAR, SEMIBOLD};
use crate::theme;
use crate::ui::{px, Button, Services, INK_DIM, INK_FAINT};

const X: f32 = 1180.0;
const W: f32 = 680.0;
const ROW_H: f32 = 52.0;
/// How long a chat line passes over the picture, and how many at once.
const FEED_SECS: f32 = 6.0;
const FEED_MOST: usize = 3;
/// The party's invite address (the web player opens a party from it, as its QR does).
const INVITE: &str = "https://play.rifflehq.in/?party=";

#[derive(Default)]
pub(super) struct Panel {
    /// The lit row: 0 = Write a message, then the others in the party (the host's, to take one out).
    at: usize,
    typing: Option<Keyboard>,
    /// The QR of the invite, made once for its code.
    qr: Option<(String, (usize, Vec<bool>))>,
    /// The host's question before taking someone out: the sheet, and whose id.
    ask: Option<(Sheet, String)>,
}

impl PlayerScreen {
    pub(super) fn party_panel_open(&mut self) {
        self.party_panel = Some(Panel::default());
    }

    /// The others the host may take out, in the party's order: (id, name).
    fn removable(&self, sv: &Services) -> Vec<(String, String)> {
        sv.party.lock().ok().and_then(|g| g.as_ref().filter(|p| p.host).map(|p| p.members.iter().filter(|m| m.id != p.me).map(|m| (m.id.clone(), m.name.clone())).collect())).unwrap_or_default()
    }

    pub(super) fn party_panel_key(&mut self, b: Button, sv: &Services) {
        let removable = self.removable(sv);
        let rows = 1 + removable.len();
        let Some(panel) = self.party_panel.as_mut() else { return };
        if let Some((sheet, id)) = panel.ask.as_mut() {
            match sheet.key(b) {
                Pick::Stay => {}
                Pick::Closed => panel.ask = None,
                Pick::Chose(_) => {
                    let id = id.clone();
                    panel.ask = None;
                    if let Some(p) = sv.party.lock().ok().as_mut().and_then(|g| g.as_mut()) {
                        p.remove(&id);
                    }
                }
            }
            return;
        }
        if let Some(keys) = panel.typing.as_mut() {
            match keys.key(b) {
                Typed::Stay => {}
                Typed::Leave => panel.typing = None,
                Typed::Done => {
                    let text = keys.text.clone();
                    panel.typing = None;
                    if let Some(p) = sv.party.lock().ok().as_mut().and_then(|g| g.as_mut()) {
                        p.say_chat(&text);
                    }
                }
            }
            return;
        }
        match b {
            Button::Back | Button::Exit => self.party_panel = None,
            Button::Up if panel.at > 0 => panel.at -= 1,
            Button::Down if panel.at + 1 < rows => panel.at += 1,
            Button::Ok if panel.at == 0 => panel.typing = Some(Keyboard::for_words()),
            Button::Ok => {
                if let Some((id, name)) = removable.get(panel.at - 1).cloned() {
                    let sheet = Sheet::new(&format!("Take {name} out of the party?"), "They can come back with the code.", vec![("Take them out".to_string(), 1, true)]);
                    if let Some(panel) = self.party_panel.as_mut() {
                        panel.ask = Some((sheet, id));
                    }
                }
            }
            _ => {}
        }
    }

    /// The pointer on the panel (`pointer::PARTY`, row n), on its keyboard, or on its question.
    pub(super) fn party_panel_point(&mut self, id: u64) -> bool {
        let Some(panel) = self.party_panel.as_mut() else { return false };
        if let Some((sheet, _)) = panel.ask.as_mut() {
            return crate::point::zone(id) == crate::sheet::ZONE && sheet.point(crate::point::n(id));
        }
        if let Some(keys) = panel.typing.as_mut() {
            return Keyboard::owns(id) && keys.point(id);
        }
        if crate::point::zone(id) != pointer::PARTY {
            return false;
        }
        let n = crate::point::n(id) as usize;
        let changed = n != panel.at;
        panel.at = n;
        changed
    }

    /// Chat from someone else: it passes over the picture while the panel is shut.
    pub(super) fn party_feed_add(&mut self, name: &str, text: &str, now: f32) {
        self.party_feed.push((format!("{name}: {text}"), now));
        let over = self.party_feed.len().saturating_sub(FEED_MOST);
        self.party_feed.drain(..over);
    }

    pub(super) fn party_feed_busy(&mut self, now: f32) -> bool {
        self.party_feed.retain(|(_, at)| now - at < FEED_SECS);
        !self.party_feed.is_empty() || self.party_panel.is_some()
    }

    pub(super) fn paint_party(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        if self.party_panel.is_none() {
            // The chat passing over the picture, newest at the foot.
            let mut y = 700.0;
            for (line, at) in self.party_feed.iter().rev() {
                let a = (1.0 - ((sv.now - at) - (FEED_SECS - 1.0)).max(0.0)).clamp(0.0, 1.0);
                let line = t.ellipsis(REGULAR, px(20.0, s), line, 900.0 * s, false);
                let w = t.width(REGULAR, px(20.0, s), &line) / s + 40.0;
                r.rrect(80.0 * s, (y - 34.0) * s, w * s, 48.0 * s, 24.0 * s, [0, 0, 0, (170.0 * a) as u8]);
                t.draw(r, REGULAR, px(20.0, s), 100.0 * s, (y - 3.0) * s, &line, crate::render::alpha(WHITE, a));
                y -= 58.0;
            }
            return;
        }
        let Ok(guard) = sv.party.lock() else { return };
        let Some(p) = guard.as_ref() else {
            drop(guard);
            self.party_panel = None;
            return;
        };
        let (code, members, chat, me, host) = (p.code.clone(), p.members.clone(), p.chat.clone(), p.me.clone(), p.host);
        drop(guard);
        let Some(panel) = self.party_panel.as_mut() else { return };
        if panel.qr.as_ref().is_none_or(|(c, _)| *c != code) && !code.is_empty() {
            panel.qr = crate::signin::qr_modules(&format!("{INVITE}{code}")).map(|q| (code.clone(), q));
        }
        crate::point::cover(X * s, 0.0, W * s, 1080.0 * s);
        r.rrect(X * s, 50.0 * s, W * s, 980.0 * s, theme::R_PANEL * s, [20, 20, 24, 238]);
        t.draw(r, SEMIBOLD, px(theme::HEAD, s), (X + 36.0) * s, 104.0 * s, "Watch together", WHITE);
        // The way in: the code, its QR, the address.
        if let Some((_, qr)) = &panel.qr {
            crate::signin::draw_qr(r, s, qr, X + 36.0, 130.0, 170.0);
        }
        t.draw(r, MONO, px(40.0, s), (X + 230.0) * s, 186.0 * s, &code, WHITE);
        t.draw(r, REGULAR, px(16.0, s), (X + 230.0) * s, 224.0 * s, &format!("play.rifflehq.in/?party={code}"), INK_DIM);
        t.draw(r, REGULAR, px(16.0, s), (X + 230.0) * s, 252.0 * s, "Scan it, or enter the code under Join a party.", INK_FAINT);
        // Who is in it.
        let mut y = 336.0;
        t.draw(r, KICKER, px(14.0, s), (X + 36.0) * s, y * s, "MEMBERS", INK_DIM);
        y += 16.0;
        let mut row = 1;
        for m in members.iter().take(7) {
            let mine = m.id == me;
            let lit = host && !mine && panel.at == row && panel.typing.is_none();
            if lit {
                r.rrect((X + 24.0) * s, y * s, (W - 48.0) * s, ROW_H * s, theme::R * s, [255, 255, 255, 40]);
            }
            let name = format!("{}{}{}", m.name, if m.host { " \u{b7} Host" } else { "" }, if mine { " (you)" } else { "" });
            let name = t.ellipsis(SEMIBOLD, px(20.0, s), &name, 400.0 * s, false);
            t.draw(r, SEMIBOLD, px(20.0, s), (X + 40.0) * s, (y + 33.0) * s, &name, WHITE);
            let doing = m.doing();
            let dw = t.width(REGULAR, px(17.0, s), doing) / s;
            t.draw(r, REGULAR, px(17.0, s), (X + W - 40.0 - dw) * s, (y + 33.0) * s, doing, INK_DIM);
            if host && !mine {
                crate::point::spot((X + 24.0) * s, y * s, (W - 48.0) * s, ROW_H * s, crate::point::id(pointer::PARTY, row as u64));
                row += 1;
            }
            y += ROW_H;
        }
        // The chat: as many of the newest lines as fit above Write a message.
        y += 24.0;
        t.draw(r, KICKER, px(14.0, s), (X + 36.0) * s, y * s, "CHAT", INK_DIM);
        y += 14.0;
        let room = ((930.0 - y) / 34.0).max(0.0) as usize;
        if chat.is_empty() {
            t.draw(r, REGULAR, px(17.0, s), (X + 36.0) * s, (y + 30.0) * s, "No messages yet.", INK_FAINT);
        }
        for said in chat.iter().skip(chat.len().saturating_sub(room)) {
            let line = t.ellipsis(REGULAR, px(18.0, s), &format!("{}  {}", said.name, said.text), (W - 72.0) * s, false);
            t.draw(r, REGULAR, px(18.0, s), (X + 36.0) * s, (y + 28.0) * s, &line, if said.by == me { INK_DIM } else { WHITE });
            y += 34.0;
        }
        let (bx, by) = (X + 36.0, 950.0);
        theme::button(r, t, s, bx, by, "Write a message", true, panel.at == 0 && panel.typing.is_none(), Some(crate::point::id(pointer::PARTY, 0)));
        // Typing: the keyboard on the picture's left, the words above it.
        if let Some(keys) = &panel.typing {
            r.rrect(140.0 * s, 300.0 * s, 940.0 * s, 700.0 * s, theme::R_PANEL * s, [20, 20, 24, 245]);
            crate::point::cover(140.0 * s, 300.0 * s, 940.0 * s, 700.0 * s);
            let shown = if keys.text.is_empty() { "Your message".to_string() } else { keys.text.clone() };
            let shown = t.ellipsis(REGULAR, px(24.0, s), &shown, 860.0 * s, false);
            t.draw(r, REGULAR, px(24.0, s), 180.0 * s, 360.0 * s, &shown, if keys.text.is_empty() { INK_FAINT } else { WHITE });
            r.rrect(180.0 * s, 378.0 * s, 860.0 * s, 2.0 * s, 1.0 * s, theme::accent());
            keys.draw(r, t, s, 180.0, 410.0);
        }
        if let Some((sheet, _)) = &panel.ask {
            sheet.draw(r, t, s);
        }
    }
}
