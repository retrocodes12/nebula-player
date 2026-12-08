//! How the add-ons page looks. The list: one row per add-on across the whole
//! width (its picture, its name, where it lives, whether it is on); only the
//! row the remote is on shows its actions. Above it, the ways to add one and
//! the account. The other modes (a phone pairing, typing, a question) each get
//! the same page frame.
use super::{configure, pointer, Addons, Mode, ROW_GAP, ROW_H, ROW_Y};
use crate::addonlist;
use crate::render::{Renderer, BLACK, WHITE};
use crate::text::{Text, BOLD, MEDIUM, MONO, MONO_WIDE, REGULAR, SEMIBOLD};
use crate::theme::{self, BODY, INK, INK2, INK3, LEFT, RIGHT, SMALL};
use crate::ui::{px, Services};


impl Addons {
    pub(super) fn paint(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        match &self.mode {
            Mode::Confirm { new, name, was, .. } => {
                theme::header(r, t, s, "Configure", &format!("Replace {was}?"));
                theme::para(r, t, s, LEFT, 146.0, 1200.0, &format!("{name} from {} will take its place.", configure::host_of(new)), INK2, 2);
                let w = theme::button(r, t, s, LEFT, 226.0, "Replace", true, true, Some(crate::point::id(pointer::CONFIRM, 0)));
                theme::button(r, t, s, LEFT + w + 16.0, 226.0, "Cancel", false, false, Some(crate::point::id(pointer::CONFIRM, 1)));
                theme::draw_facts(r, t, s, LEFT, 990.0, "OK: REPLACE \u{b7} BACK: CANCEL", INK3);
                return;
            }
            Mode::Share { qr, name, host, settings } => {
                theme::header(r, t, s, "Add-ons", &format!("Share {name}"));
                let mut y = theme::para(r, t, s, LEFT, 176.0, 900.0, "Scan the code with a phone’s camera. It opens this add-on’s link, its manifest.json, to install on another device or send to a friend.", INK2, 4) + 24.0;
                theme::draw_facts(r, t, s, LEFT, y, &host.to_uppercase(), theme::accent());
                y += 40.0;
                if *settings {
                    theme::para(r, t, s, LEFT, y, 900.0, "This link carries the add-on’s settings, and maybe a key to a paid service: share it with care.", [255, 159, 10, 255], 3);
                }
                theme::draw_facts(r, t, s, LEFT, 990.0, "OK OR BACK: DONE", INK3);
                crate::signin::draw_qr(r, s, qr, 1300.0, 146.0, 460.0);
                return;
            }
            Mode::Pair { qr, until, cfg, .. } => {
                let (eyebrow, title) = match cfg {
                    Some((_, name)) => ("Configure", name.clone()),
                    None => ("Add-ons", "Add from your phone".to_string()),
                };
                theme::header(r, t, s, eyebrow, &title);
                let steps: &[&str] = if cfg.is_some() {
                    &["On your phone, open the Camera and point it at this code.", "Tap the link. A small page opens with a button to this add-on\u{2019}s settings.", "Choose your settings there, copy the install link it gives you, paste it on the small page and tap Send to TV.", "The add-on changes here by itself. Its place, its On or Off and its Home rows stay as they are."]
                } else {
                    &["Scan the code with your phone\u{2019}s camera.", "Paste the add-on\u{2019}s address on the page that opens. It ends in /manifest.json.", "It appears here a few seconds after you send it."]
                };
                let mut y = 176.0;
                for (i, step) in steps.iter().enumerate() {
                    theme::draw_facts(r, t, s, LEFT, y, &format!("{:02}", i + 1), theme::accent());
                    y = theme::para(r, t, s, LEFT + 56.0, y, 900.0, step, INK2, 3) + 18.0;
                }
                theme::draw_facts(r, t, s, LEFT, y + 30.0, &format!("WAITING FOR YOUR PHONE \u{b7} {} S LEFT \u{b7} BACK: CANCEL", (until - sv.now).max(0.0) as i64), INK3);
                if let Some(qr) = qr {
                    crate::signin::draw_qr(r, s, qr, 1300.0, 146.0, 460.0);
                }
                return;
            }
            Mode::Type { keys, play } => {
                theme::header(r, t, s, "Add-ons", if *play { "Play an address" } else { "Type an add-on\u{2019}s address" });
                t.draw(r, REGULAR, px(SMALL, s), LEFT * s, 126.0 * s, if *play { "A video\u{2019}s web address, starting with https://" } else { "The address ends in /manifest.json; https:// is added for you." }, INK3);
                r.rrect(LEFT * s, 162.0 * s, (RIGHT - LEFT) * s, 76.0 * s, theme::R * s, theme::LIFT);
                r.rrect(LEFT * s, 236.0 * s, (RIGHT - LEFT) * s, 2.0 * s, 1.0 * s, theme::accent());
                let shown = if keys.text.is_empty() { "https://".to_string() } else { keys.text.clone() };
                // A long address keeps its end in view.
                let mut tail = shown.clone();
                while t.width(MONO, px(BODY, s), &tail) > (RIGHT - LEFT - 60.0) * s && tail.len() > 1 {
                    tail.remove(0);
                }
                t.draw(r, MONO, px(BODY, s), (LEFT + 26.0) * s, 210.0 * s, &tail, if keys.text.is_empty() { INK3 } else { INK });
                keys.draw(r, t, s, 530.0, 306.0);
                return;
            }
            Mode::List => {}
        }
        self.paint_list(r, t, sv);
    }

    fn paint_list(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        let oy = -self.scroll;
        let lit = |me: &Addons, row: usize, col: usize| me.row == row && me.col == col && !me.lifted;
        t.draw(r, BOLD, px(theme::TITLE, s), LEFT * s, (theme::TITLE_Y + oy) * s, "Add-ons", INK);
        t.draw(r, REGULAR, px(19.0, s), LEFT * s, (99.0 + 21.4 + oy) * s, "Add an add-on and its catalogs show up on Home. Every format plays, decrypted on-device.", INK2);
        // Panel 1: the address, the ways to add one, play something directly.
        panel(r, s, 156.0 + oy, 296.0);
        label(r, t, s, 185.0 + oy, "ADD-ON MANIFEST URL");
        field(r, t, s, 219.0 + oy, 1030.0, "https://your-addon/.../manifest.json", lit(self, 0, 0), crate::point::id(pointer::ROW, crate::point::pair(0, 0)));
        let w = theme::button(r, t, s, PX, 292.0 + oy, "Add via phone", true, lit(self, 1, 0), Some(crate::point::id(pointer::ROW, crate::point::pair(1, 0))));
        theme::button(r, t, s, PX + w + 10.0, 291.0 + oy, "Add typed URL", false, lit(self, 1, 1), Some(crate::point::id(pointer::ROW, crate::point::pair(1, 1))));
        r.fill(PX * s, (366.0 + oy) * s, 1030.0 * s, (1.0 * s).max(1.0), theme::HAIR);
        let lw = t.draw(r, MONO_WIDE, px(14.0, s), PX * s, (392.0 + 14.1 + oy) * s, "OR PLAY SOMETHING DIRECTLY", INK3) / s;
        text_button(r, t, s, PX + lw + 6.0, 381.0 + oy, "Play a URL", lit(self, 2, 0), crate::point::id(pointer::ROW, crate::point::pair(2, 0)));
        // Panel 2: the account.
        panel(r, s, 468.0 + oy, 220.0);
        label(r, t, s, 497.0 + oy, "SYNC BETWEEN DEVICES");
        let words = match &self.signed_in {
            Some(name) => format!("Signed in as {name}. Your profiles, add-ons, progress, My List and settings follow you to every device you sign in on."),
            None => "Profiles, add-ons, progress, your list and settings stay on this device until you sign in.".to_string(),
        };
        let mut y = 523.0 + oy;
        for line in t.wrap(REGULAR, px(19.0, s), &words, 1030.0 * s, 2) {
            t.draw(r, REGULAR, px(19.0, s), PX * s, (y + 21.4) * s, &line, INK2);
            y += 28.5;
        }
        if self.signed_in.is_some() {
            let w = theme::button(r, t, s, PX, 596.0 + oy, "Manage profile", false, lit(self, 3, 0), Some(crate::point::id(pointer::ROW, crate::point::pair(3, 0))));
            theme::button(r, t, s, PX + w + 10.0, 596.0 + oy, "Sync now", false, lit(self, 3, 1), Some(crate::point::id(pointer::ROW, crate::point::pair(3, 1))));
        } else {
            theme::button(r, t, s, PX, 596.0 + oy, "Sign in", false, lit(self, 3, 0), Some(crate::point::id(pointer::ROW, crate::point::pair(3, 0))));
        }
        // Panel 3: the watch party.
        panel(r, s, 704.0 + oy, 195.0);
        label(r, t, s, 733.0 + oy, "WATCH PARTY");
        field(r, t, s, 767.0 + oy, 865.0, "Party code", lit(self, 4, 0), crate::point::id(pointer::ROW, crate::point::pair(4, 0)));
        theme::button(r, t, s, PX + 875.0, 769.0 + oy, "Join party", true, lit(self, 4, 1), Some(crate::point::id(pointer::ROW, crate::point::pair(4, 1))));
        t.draw(r, REGULAR, px(19.0, s), PX * s, (839.0 + 21.4 + oy) * s, "To start one: play a stream, then press Party in the player. Friends enter your code here and watch in sync.", INK2);
        // Your add-ons.
        t.draw(r, SEMIBOLD, px(21.0, s), LEFT * s, (928.0 + 21.1 + oy) * s, "Your add-ons", INK);
        t.draw(r, REGULAR, px(16.0, s), (LEFT + 2.0) * s, (967.0 + 20.6 + oy) * s, "Move one with its handle to rank them. Home rows follow this order, and streams, artwork and subtitles come from the highest add-on that has them.", INK2);
        for (i, e) in self.entries.clone().iter().enumerate() {
            let row = super::FIRST + i;
            let y = ROW_Y + oy + i as f32 * (ROW_H + ROW_GAP);
            if y + ROW_H < 0.0 || y > 1080.0 {
                continue;
            }
            let here = self.row == row;
            let (x, w) = (LEFT, 1100.0);
            r.rrect(x * s, y * s, w * s, ROW_H * s, 18.0 * s, if here { theme::L2 } else { theme::L1 });
            r.ring(x * s, y * s, w * s, ROW_H * s, 18.0 * s, (1.0 * s).max(1.0), if here { [255, 255, 255, 56] } else { [255, 255, 255, 15] });
            if here && self.lifted {
                r.ring((x - 3.0) * s, (y - 3.0) * s, (w + 6.0) * s, (ROW_H + 6.0) * s, 21.0 * s, 3.0 * s, WHITE);
            }
            crate::point::spot(x * s, y * s, w * s, ROW_H * s, crate::point::id(pointer::BODY, row as u64));
            // Its picture (`.addon-logo`), else its initial on the accent.
            let tile = 64.0;
            let (tx, ty) = (x + 22.0, y + 22.0);
            match self.logos.get(i as u64, sv.now, sv.frame) {
                Some((tex, a)) => r.image(tex, tx * s, ty * s, tile * s, tile * s, 14.0 * s, [0.0, 0.0, 1.0, 1.0], [255, 255, 255, (a * 255.0) as u8]),
                None => {
                    r.rrect(tx * s, ty * s, tile * s, tile * s, 14.0 * s, theme::accent());
                    let letter: String = e.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_default();
                    let lw = t.width(SEMIBOLD, px(19.0, s), &letter) / s;
                    t.draw(r, SEMIBOLD, px(19.0, s), (tx + tile / 2.0 - lw / 2.0) * s, (ty + tile / 2.0 + 7.0) * s, &letter, WHITE);
                }
            }
            let ink = if e.off { INK3 } else { INK };
            // Its controls, right to left: remove, on or off, Configure, the handle.
            let ctls = self.ctls(e);
            let armed = self.armed.as_ref().is_some_and(|(url, until)| *url == e.url && sv.now < *until);
            let mut cx = x + w - 22.0;
            let mut places = vec![0.0; ctls.len()];
            for (c, ctl) in ctls.iter().enumerate().rev() {
                let on = here && self.col == c && !self.lifted;
                let id = crate::point::id(pointer::ROW, crate::point::pair(row, c));
                match ctl {
                    super::Ctl::Remove => {
                        cx -= 40.0;
                        let (bx, by) = (cx, y + (ROW_H - 40.0) / 2.0);
                        r.rrect(bx * s, by * s, 40.0 * s, 40.0 * s, 20.0 * s, if on || armed { [255, 69, 58, 255] } else { [255, 255, 255, 15] });
                        crate::vicon::draw(r, &crate::vicon::CLOSE, (bx + 20.0) * s, (by + 20.0) * s, 17.0 * s, if on || armed { WHITE } else if here { INK2 } else { INK3 });
                        crate::point::spot(bx * s, by * s, 40.0 * s, 40.0 * s, id);
                        cx -= 14.0;
                    }
                    super::Ctl::Toggle => {
                        let word = if e.off { "Off" } else { "On" };
                        let cw = theme::chip_w(t, s, word);
                        cx -= cw;
                        theme::chip(r, t, s, cx, y + (ROW_H - theme::CHIP_H) / 2.0, word, false, on, Some(id));
                        cx -= 8.0;
                    }
                    super::Ctl::Share => {
                        let cw = theme::chip_w(t, s, "Share");
                        cx -= cw;
                        theme::chip(r, t, s, cx, y + (ROW_H - theme::CHIP_H) / 2.0, "Share", false, on, Some(id));
                        cx -= 8.0;
                    }
                    super::Ctl::Configure => {
                        let cw = theme::chip_w(t, s, "Configure") + 20.0;
                        cx -= cw;
                        let cy = y + (ROW_H - theme::CHIP_H) / 2.0;
                        r.ring(cx * s, cy * s, cw * s, theme::CHIP_H * s, theme::CHIP_H / 2.0 * s, (1.0 * s).max(1.0), theme::HAIR);
                        if on {
                            r.ring((cx - 4.0) * s, (cy - 4.0) * s, (cw + 8.0) * s, (theme::CHIP_H + 8.0) * s, (theme::CHIP_H / 2.0 + 4.0) * s, 4.0 * s, [255, 255, 255, 89]);
                        }
                        crate::vicon::draw(r, &crate::vicon::GEAR, (cx + 30.0) * s, (cy + theme::CHIP_H / 2.0) * s, 14.0 * s, if on { INK } else { INK2 });
                        t.draw(r, MEDIUM, px(18.0, s), (cx + 43.0) * s, (cy + 12.0 + 18.1) * s, "Configure", if on { INK } else { INK2 });
                        crate::point::spot(cx * s, cy * s, cw * s, theme::CHIP_H * s, id);
                        cx -= 14.0;
                    }
                    super::Ctl::Grip => {
                        cx -= 46.0;
                        let (gx, gy) = (cx, y + (ROW_H - 52.0) / 2.0);
                        if on {
                            r.rrect(gx * s, gy * s, 46.0 * s, 52.0 * s, 9.0 * s, WHITE);
                        }
                        crate::vicon::draw(r, &crate::vicon::GRIP, (gx + 23.0) * s, (gy + 26.0) * s, 22.0 * s, if on { BLACK } else if here && self.lifted { INK } else { INK2 });
                        crate::point::spot(gx * s, gy * s, 46.0 * s, 52.0 * s, id);
                        cx -= 8.0;
                    }
                }
                places[c] = cx;
            }
            let room = cx - (x + 100.0) - 14.0;
            let name = t.ellipsis(SEMIBOLD, px(21.0, s), &e.name, room * s, false);
            t.draw(r, SEMIBOLD, px(21.0, s), (x + 100.0) * s, (y + 30.0 + 21.1) * s, &name, ink);
            let short = t.ellipsis(REGULAR, px(15.0, s), &addonlist::short(&e.url), room * s, false);
            t.draw(r, REGULAR, px(15.0, s), (x + 100.0) * s, (y + 60.0 + 15.1) * s, &short, INK2);
            if armed {
                t.draw(r, MONO_WIDE, px(13.0, s), (x + 100.0) * s, (y + ROW_H - 8.0) * s, "PRESS AGAIN TO REMOVE", [255, 69, 58, 255]);
            }
        }
        if self.busy {
            t.draw(r, MONO_WIDE, px(14.0, s), LEFT * s, 1056.0 * s, "WORKING\u{2026}", INK3);
        }
        if sv.now < self.note.1 {
            theme::toast(r, t, s, &self.note.0);
        }
    }
}

/// The panels' inner edge (`.panel`: 35 px in from its side).
const PX: f32 = 171.0;

/// A panel (`.panel`): a faint ground with a hairline edge, 1100 wide.
fn panel(r: &mut Renderer, s: f32, y: f32, h: f32) {
    r.rrect(LEFT * s, y * s, 1100.0 * s, h * s, 16.0 * s, [255, 255, 255, 8]);
    r.ring(LEFT * s, y * s, 1100.0 * s, h * s, 16.0 * s, (1.0 * s).max(1.0), theme::HAIR);
}

/// A panel's mono label (`.panel > .lbl`).
fn label(r: &mut Renderer, t: &mut Text, s: f32, y: f32, words: &str) {
    t.draw(r, MONO_WIDE, px(14.0, s), PX * s, (y + 14.1) * s, words, INK3);
}

/// A text field (`.field`): grey, rounded, its hint in the faintest ink; lit, a soft white ring.
#[allow(clippy::too_many_arguments)]
fn field(r: &mut Renderer, t: &mut Text, s: f32, y: f32, w: f32, hint: &str, lit: bool, id: u64) {
    r.rrect(PX * s, y * s, w * s, 56.0 * s, 12.0 * s, theme::FILL);
    if lit {
        r.ring((PX - 4.0) * s, (y - 4.0) * s, (w + 8.0) * s, 64.0 * s, 16.0 * s, 4.0 * s, [255, 255, 255, 77]);
    }
    t.draw(r, REGULAR, px(20.0, s), (PX + 18.0) * s, (y + 15.0 + 20.1) * s, hint, INK3);
    crate::point::spot(PX * s, y * s, w * s, 56.0 * s, id);
}

/// A text button (`.textbtn`): words; lit, white in a soft ring.
fn text_button(r: &mut Renderer, t: &mut Text, s: f32, x: f32, y: f32, words: &str, lit: bool, id: u64) {
    let w = t.width(MEDIUM, px(17.0, s), words) / s + 20.0;
    if lit {
        r.rrect(x * s, y * s, w * s, 40.0 * s, 20.0 * s, theme::FILL);
        r.ring((x - 4.0) * s, (y - 4.0) * s, (w + 8.0) * s, 48.0 * s, 24.0 * s, 4.0 * s, [255, 255, 255, 89]);
    }
    t.draw(r, MEDIUM, px(17.0, s), (x + 10.0) * s, (y + 9.0 + 17.1) * s, words, if lit { INK } else { INK2 });
    crate::point::spot(x * s, y * s, w * s, 40.0 * s, id);
}
