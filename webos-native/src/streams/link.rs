//! A row that only opens a web page (a locked channel's "unlock" card, say):
//! on a TV the address becomes a code to scan with a phone, with Check again
//! to ask the add-ons once the viewer is done there, as the web player does.
use super::Streams;
use crate::render::{Renderer, WHITE};
use crate::signin::{draw_qr, qr_modules};
use crate::text::{Text, REGULAR, SEMIBOLD};
use crate::ui::{px, Button, Services, INK_DIM, INK_FAINT};

pub(super) struct Link {
    pub name: String,
    pub host: String,
    pub qr: (usize, Vec<bool>),
}

impl Link {
    pub fn new(name: &str, url: &str) -> Option<Link> {
        let host = url.split("://").nth(1).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("").to_string();
        Some(Link { name: if name.trim().is_empty() { "Open the page".into() } else { name.to_string() }, host, qr: qr_modules(url)? })
    }
}

impl Streams {
    /// A press while the code is up: OK asks the add-ons again, Back puts the code away.
    pub(super) fn link_key(&mut self, b: Button, sv: &Services) {
        match b {
            Button::Ok => {
                self.link = None;
                self.ask_again(sv);
            }
            Button::Back | Button::Exit => self.link = None,
            _ => {}
        }
    }

    pub(super) fn draw_link(&self, r: &mut Renderer, t: &mut Text, s: f32) {
        let Some(l) = &self.link else { return };
        r.fill(0.0, 0.0, 1920.0 * s, 1080.0 * s, [0, 0, 0, 225]);
        crate::point::cover_all(1920.0 * s, 1080.0 * s);
        r.rrect(360.0 * s, 250.0 * s, 1200.0 * s, 580.0 * s, crate::theme::R_PANEL * s, [24, 24, 28, 255]);
        draw_qr(r, s, &l.qr, 420.0, 310.0, 460.0);
        let x = 940.0;
        crate::theme::draw_facts(r, t, s, x, 336.0, &l.host.to_uppercase(), crate::theme::accent());
        t.draw(r, SEMIBOLD, px(crate::theme::HEAD, s), x * s, 384.0 * s, "Open on your phone", WHITE);
        let say = t.wrap(REGULAR, px(crate::theme::BODY, s), "Point your phone\u{2019}s camera at the code. When you are done there, choose Check again.", 560.0 * s, 4);
        for (i, line) in say.iter().enumerate() {
            t.draw(r, REGULAR, px(crate::theme::BODY, s), x * s, (434.0 + i as f32 * 35.0) * s, line, INK_DIM);
        }
        let name = t.ellipsis(REGULAR, px(crate::theme::SMALL, s), &l.name, 560.0 * s, false);
        t.draw(r, REGULAR, px(crate::theme::SMALL, s), x * s, 620.0 * s, &name, INK_FAINT);
        crate::theme::button(r, t, s, x, 680.0, "Check again", true, true, Some(crate::point::id(super::RECHECK, 0)));
    }
}
