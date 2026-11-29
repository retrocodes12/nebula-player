//! Settings › Support, as the web player has it on a TV: the supporter's own
//! status, or what supporting is and a code to open the page on a phone; a
//! supporter code redeemed with the remote; the wall of names.
use crate::account::{self, api};
use crate::keys::{Keyboard, Typed};
use crate::render::{Renderer, WHITE};
use crate::signin::{draw_qr, qr_modules};
use crate::text::{Text, MONO, REGULAR, SEMIBOLD};
use crate::ui::{px, Button, Nav, Screen, Services, CONTENT_X, INK_DIM, INK_FAINT};
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Receiver, Sender};

const SHORT: &str = "play.rifflehq.in/support";
const TIERS: [(&str, &str); 4] = [("supporter", "Supporter"), ("plus", "Supporter Plus"), ("founder", "Founder"), ("monthly", "Monthly Supporter")];

enum Msg {
    /// The public page (`/v1/support`): its link and the wall.
    Page(Value),
    /// This profile (`/v1/profile/me`).
    Me(Value),
    Said(String),
}

pub struct Support {
    page: Value,
    me: Value,
    rx: Receiver<Msg>,
    tx: Sender<Msg>,
    qr: Option<(usize, Vec<bool>)>,
    typing: Option<Keyboard>,
    note: (String, f32),
    signed_in: bool,
}

fn tier_name(t: &str) -> &'static str {
    TIERS.iter().find(|(k, _)| *k == t).map_or("Supporter", |(_, n)| n)
}

/// The words the service's refusals mean, as the web player says them.
fn said(status: u16, error: &str) -> String {
    match (status, error) {
        (0, "read-only") => "Not sent: this is a read-only run.".into(),
        (0, _) => "Could not reach the server.".into(),
        (429, _) => "Too many tries. Give it a minute.".into(),
        (_, "code not found") => "That code was not found. Check it against the thank-you note.".into(),
        (_, "already a supporter") => "You\u{2019}re already a supporter.".into(),
        (401, _) | (_, "no profile") => "Sign in first. The supporter mark lives on your profile, so it follows you to every device.".into(),
        _ => "That did not work. Try again.".into(),
    }
}

impl Support {
    pub fn new(sv: &Services) -> Support {
        let (tx, rx) = channel();
        let signed_in = account::load_creds().is_some();
        let me = Support { page: Value::Null, me: Value::Null, rx, tx, qr: qr_modules(&format!("https://{SHORT}")), typing: None, note: (String::new(), 0.0), signed_in };
        me.refresh(sv);
        me
    }

    fn refresh(&self, sv: &Services) {
        let (agent, tx, signed) = (sv.agent.clone(), self.tx.clone(), self.signed_in);
        std::thread::spawn(move || {
            if let Some(p) = api::get(&agent, "/v1/support", false) {
                let _ = tx.send(Msg::Page(p));
            }
            if signed {
                if let Some(m) = api::get(&agent, "/v1/profile/me", true) {
                    let _ = tx.send(Msg::Me(m));
                }
            }
        });
    }

    fn supporter(&self) -> Option<&Value> {
        self.me.get("supporter").filter(|s| s.is_object())
    }

    fn send(&mut self, sv: &Services, method: &'static str, path: &'static str, body: Value, done: &'static str) {
        let (agent, tx) = (sv.agent.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let words = match api::send(&agent, method, path, &body) {
                Ok(_) => done.to_string(),
                Err((status, error)) => said(status, &error),
            };
            let _ = tx.send(Msg::Said(words));
        });
    }
}

impl Screen for Support {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Inherit
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        if let Some(keys) = &mut self.typing {
            match keys.key(b) {
                Typed::Stay => {}
                Typed::Leave => self.typing = None,
                Typed::Done => {
                    let code = keys.text.trim().to_uppercase();
                    self.typing = None;
                    if !code.is_empty() {
                        self.note = ("Checking the code\u{2026}".into(), sv.now + 20.0);
                        self.send(sv, "POST", "/v1/support/redeem", json!({ "code": code }), "Thank you. The supporter mark is on your profile now.");
                    }
                }
            }
            return Nav::Stay;
        }
        match b {
            Button::Back | Button::Exit => return Nav::Pop,
            Button::Ok if self.supporter().is_some() => {
                let wall = !self.supporter().is_some_and(|s| s["wall"] == true);
                self.send(sv, "PUT", "/v1/support", json!({ "wall": wall }), if wall { "Your name is on the wall." } else { "Your name is off the wall." });
            }
            Button::Ok if self.signed_in => self.typing = Some(Keyboard::default()),
            Button::Ok => return Nav::Push(Box::new(crate::signin::SignIn::new(sv))),
            _ => {}
        }
        Nav::Stay
    }

    fn update(&mut self, _dt: f32, sv: &Services) -> bool {
        sv.now < self.note.1
    }

    fn pump(&mut self, _r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        let mut changed = false;
        while let Ok(m) = self.rx.try_recv() {
            changed = true;
            match m {
                Msg::Page(p) => self.page = p,
                Msg::Me(m) => self.me = m,
                Msg::Said(words) => {
                    self.note = (words, sv.now + 7.0);
                    self.refresh(sv);
                }
            }
        }
        changed
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        crate::theme::header(r, t, s, "Settings \u{b7} About", "Support");
        let mut y = 236.0;
        let para = |r: &mut Renderer, t: &mut Text, y: &mut f32, text: &str, size: f32, ink| {
            for line in t.wrap(REGULAR, px(size.max(crate::theme::SMALL), s), text, 1000.0 * s, 6) {
                t.draw(r, REGULAR, px(size.max(crate::theme::SMALL), s), CONTENT_X * s, *y * s, &line, ink);
                *y += size.max(crate::theme::SMALL) * 1.5;
            }
        };
        match self.supporter() {
            Some(sup) => {
                t.draw(r, SEMIBOLD, px(crate::theme::HEAD, s), CONTENT_X * s, y * s, &format!("You\u{2019}re a {}", tier_name(sup["tier"].as_str().unwrap_or("supporter"))), WHITE);
                y += 50.0;
                para(r, t, &mut y, "Thank you. This is what keeps Nebula going.", 22.0, INK_DIM);
                y += 20.0;
                t.draw(r, SEMIBOLD, px(crate::theme::BODY, s), CONTENT_X * s, y * s, "Your name on the wall", WHITE);
                t.draw(r, REGULAR, px(crate::theme::SMALL, s), CONTENT_X * s, (y + 30.0) * s, "In Settings \u{203a} Support on every device, and on the website", INK_FAINT);
                crate::theme::button(r, t, s, CONTENT_X + 760.0, y - 30.0, if sup["wall"] == true { "Show" } else { "Hide" }, true, true, Some(crate::point::id(1, 0)));
                y += 80.0;
            }
            None => {
                para(r, t, &mut y, "Every feature stays free for everyone. Supporting keeps the sync server and the site running, and you get a small thank-you: a mark beside your name, more accent colours, your name on the wall if you like, and with Supporter Plus or the monthly plan (from $1.50), a vote on what gets built next, early builds and a private recap of your month.", 22.0, INK_DIM);
                y += 20.0;
                t.draw(r, SEMIBOLD, px(crate::theme::BODY, s), CONTENT_X * s, y * s, "Have a supporter code?", WHITE);
                y += 30.0;
                if self.signed_in {
                    para(r, t, &mut y, "It comes with the thank-you. One code, typed once on any signed-in device. The mark follows your profile.", 18.0, INK_FAINT);
                    crate::theme::button(r, t, s, CONTENT_X, y, "Redeem", true, true, Some(crate::point::id(1, 0)));
                } else {
                    para(r, t, &mut y, "Sign in first. The supporter mark lives on your profile, so it follows you to every device.", 18.0, INK_FAINT);
                    crate::theme::button(r, t, s, CONTENT_X, y, "Sign in", true, true, Some(crate::point::id(1, 0)));
                }
                y += 90.0;
            }
        }
        // The page on a phone, when the service names one.
        if self.page["url"].as_str().is_some_and(|u| u.starts_with("https://")) && self.supporter().is_none() {
            if let Some(qr) = &self.qr {
                draw_qr(r, s, qr, 1360.0, 190.0, 380.0);
            }
            t.draw(r, MONO, px(crate::theme::SMALL, s), 1360.0 * s, 620.0 * s, SHORT, WHITE);
            let tail = if self.signed_in { " The code lands on this profile by itself." } else { "" };
            for (i, line) in t.wrap(REGULAR, px(crate::theme::SMALL, s), &format!("Open it on your phone. It takes a minute.{tail}"), 400.0 * s, 3).iter().enumerate() {
                t.draw(r, REGULAR, px(crate::theme::SMALL, s), 1360.0 * s, (660.0 + i as f32 * 30.0) * s, line, INK_DIM);
            }
        }
        // The wall: founders first.
        let names = |founders: bool| -> Vec<String> {
            self.page["wall"].as_array().into_iter().flatten().filter(|w| (w["tier"] == "founder") == founders).filter_map(|w| w["name"].as_str().filter(|n| !n.is_empty()).map(|n| n.chars().take(40).collect())).collect()
        };
        for (label, list) in [("Founders", names(true)), ("Thanks to", names(false))] {
            if list.is_empty() || y > 960.0 {
                continue;
            }
            t.draw(r, MONO, px(crate::theme::FACTS, s), CONTENT_X * s, y * s, &label.to_uppercase(), crate::theme::accent());
            y += 30.0;
            para(r, t, &mut y, &list.join(", "), 20.0, INK_DIM);
            y += 16.0;
        }
        if let Some(keys) = &self.typing {
            r.fill(0.0, 0.0, 1920.0 * s, 1080.0 * s, [0, 0, 0, 252]);
            crate::point::cover_all(1920.0 * s, 1080.0 * s);
            crate::theme::header(r, t, s, "Support", "Your supporter code");
            let shown = if keys.text.is_empty() { "NEB-XXXX-XXXX".to_string() } else { keys.text.to_uppercase() };
            t.draw(r, MONO, px(crate::theme::HEAD, s), CONTENT_X * s, 260.0 * s, &shown, if keys.text.is_empty() { INK_FAINT } else { WHITE });
            keys.draw(r, t, s, 530.0, 380.0);
        }
        if sv.now < self.note.1 {
            crate::theme::toast(r, t, s, &self.note.0);
        }
    }

    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        self.typing.as_mut().is_some_and(|k| k.point(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_read_as_the_web_player_says_them() {
        assert_eq!(said(404, "code not found"), "That code was not found. Check it against the thank-you note.");
        assert_eq!(said(0, "read-only"), "Not sent: this is a read-only run.");
        assert_eq!(tier_name("plus"), "Supporter Plus");
        assert_eq!(tier_name("odd"), "Supporter");
    }
}
