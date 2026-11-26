//! How the add-ons page looks. The list: one row per add-on across the whole
//! width (its picture, its name, where it lives, whether it is on); only the
//! row the remote is on shows its actions. Above it, the ways to add one and
//! the account. The other modes (a phone pairing, typing, a question) each get
//! the same page frame.
use super::{configure, pointer, Addons, Mode, ROW_GAP, ROW_H, ROW_Y, TOP};
use crate::addonlist;
use crate::render::{Renderer, BLACK, WHITE};
use crate::text::{Text, MEDIUM, MONO, REGULAR, SEMIBOLD};
use crate::theme::{self, BODY, INK, INK2, INK3, LEFT, RIGHT, SMALL};
use crate::ui::{px, Services};

/// Where the list stops (it scrolls under the line above it).
const LIST_TOP: f32 = 318.0;
const LIST_END: f32 = 1040.0;

impl Addons {
    pub(super) fn paint(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        match &self.mode {
            Mode::Confirm { new, name, was, .. } => {
                theme::header(r, t, s, "Configure", &format!("Replace {was}?"));
                theme::para(r, t, s, LEFT, 220.0, 1200.0, &format!("{name} from {} will take its place.", configure::host_of(new)), INK2, 2);
                let w = theme::button(r, t, s, LEFT, 300.0, "Replace", true, true, Some(crate::point::id(pointer::CONFIRM, 0)));
                theme::button(r, t, s, LEFT + w + 16.0, 300.0, "Cancel", false, false, Some(crate::point::id(pointer::CONFIRM, 1)));
                theme::draw_facts(r, t, s, LEFT, 990.0, "OK: REPLACE \u{b7} BACK: CANCEL", INK3);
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
                let mut y = 250.0;
                for (i, step) in steps.iter().enumerate() {
                    theme::draw_facts(r, t, s, LEFT, y, &format!("{:02}", i + 1), theme::accent());
                    y = theme::para(r, t, s, LEFT + 56.0, y, 900.0, step, INK2, 3) + 18.0;
                }
                theme::draw_facts(r, t, s, LEFT, y + 30.0, &format!("WAITING FOR YOUR PHONE \u{b7} {} S LEFT \u{b7} BACK: CANCEL", (until - sv.now).max(0.0) as i64), INK3);
                if let Some(qr) = qr {
                    crate::signin::draw_qr(r, s, qr, 1300.0, 220.0, 460.0);
                }
                return;
            }
            Mode::Type { keys, play } => {
                theme::header(r, t, s, "Add-ons", if *play { "Play an address" } else { "Type an add-on\u{2019}s address" });
                t.draw(r, REGULAR, px(SMALL, s), LEFT * s, 200.0 * s, if *play { "A video\u{2019}s web address, starting with https://" } else { "The address ends in /manifest.json; https:// is added for you." }, INK3);
                r.rrect(LEFT * s, 236.0 * s, (RIGHT - LEFT) * s, 76.0 * s, theme::R * s, theme::LIFT);
                r.rrect(LEFT * s, 310.0 * s, (RIGHT - LEFT) * s, 2.0 * s, 1.0 * s, theme::accent());
                let shown = if keys.text.is_empty() { "https://".to_string() } else { keys.text.clone() };
                // A long address keeps its end in view.
                let mut tail = shown.clone();
                while t.width(MONO, px(BODY, s), &tail) > (RIGHT - LEFT - 60.0) * s && tail.len() > 1 {
                    tail.remove(0);
                }
                t.draw(r, MONO, px(BODY, s), (LEFT + 26.0) * s, 284.0 * s, &tail, if keys.text.is_empty() { INK3 } else { INK });
                keys.draw(r, t, s, 530.0, 380.0);
                return;
            }
            Mode::List => {}
        }
        self.paint_list(r, t, sv);
    }

    fn paint_list(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        theme::header(r, t, s, "Add-ons", "Your add-ons");
        let many = sv.profiles.lock().is_ok_and(|p| p.len() > 1);
        let (words, button) = match &self.signed_in {
            Some(name) if many => (format!("Signed in as {name} \u{b7} this list follows the profile to every device"), "Switch profile"),
            Some(name) => (format!("Signed in as {name} \u{b7} this list follows you to every device"), ""),
            None => ("Add-ons stay on this TV until you sign in".to_string(), "Sign in"),
        };
        theme::draw_facts(r, t, s, LEFT, 196.0, &words.to_uppercase(), INK3);
        // The ways to add one (the first row of the remote), and the account at its far end.
        let mut x = LEFT;
        for (i, label) in TOP.iter().enumerate() {
            x += theme::button(r, t, s, x, 228.0, label, i == 0, self.row == 0 && self.col == i, Some(crate::point::id(pointer::ROW, crate::point::pair(0, i)))) + 16.0;
        }
        if !button.is_empty() {
            let w = theme::button_w(t, s, button);
            theme::button(r, t, s, RIGHT - w, 228.0, button, false, self.row == 0 && self.col == TOP.len(), Some(crate::point::id(pointer::ROW, crate::point::pair(0, TOP.len()))));
        }
        theme::hairline(r, s, LEFT, 306.0, RIGHT - LEFT);
        let oy = -self.scroll;
        r.clip(Some([(LEFT - 8.0) * s, LIST_TOP * s, (RIGHT - LEFT + 16.0) * s, (LIST_END - LIST_TOP) * s]));
        for (i, e) in self.entries.iter().enumerate() {
            let y = ROW_Y + oy + i as f32 * (ROW_H + ROW_GAP);
            if y + ROW_H < LIST_TOP || y > LIST_END {
                continue;
            }
            let here = self.row == i + 1;
            r.rrect(LEFT * s, y * s, (RIGHT - LEFT) * s, ROW_H * s, theme::R * s, if here { [255, 255, 255, 26] } else { theme::LIFT });
            let tile = 56.0;
            let (tx, ty) = (LEFT + 22.0, y + (ROW_H - tile) / 2.0);
            match self.logos.get(i as u64, sv.now, sv.frame) {
                Some((tex, a)) => r.image(tex, tx * s, ty * s, tile * s, tile * s, theme::R * s, [0.0, 0.0, 1.0, 1.0], [255, 255, 255, (a * 255.0) as u8]),
                None => {
                    r.rrect(tx * s, ty * s, tile * s, tile * s, theme::R * s, [255, 255, 255, 20]);
                    let letter: String = e.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_default();
                    let lw = t.width(SEMIBOLD, px(26.0, s), &letter);
                    t.draw(r, SEMIBOLD, px(26.0, s), (tx + tile / 2.0) * s - lw / 2.0, (ty + 38.0) * s, &letter, theme::accent());
                }
            }
            let ink = if e.off { INK3 } else { INK };
            let name = t.ellipsis(MEDIUM, px(BODY, s), &e.name, 620.0 * s, false);
            t.draw(r, MEDIUM, px(BODY, s), (LEFT + 104.0) * s, (y + 42.0) * s, &name, ink);
            let short = t.ellipsis(MONO, px(theme::FACTS, s), &addonlist::short(&e.url).to_uppercase(), 620.0 * s, false);
            theme::draw_facts(r, t, s, LEFT + 104.0, y + 74.0, &short, INK3);
            if here {
                // The row the remote is on: its actions, right to left.
                let armed = self.armed.as_ref().is_some_and(|(url, until)| *url == e.url && sv.now < *until);
                let mut controls = vec!["Up", "Down", if e.off { "Turn on" } else { "Turn off" }, if armed { "Press again to remove" } else { "Remove" }];
                if self.configurable.contains(&e.url) {
                    controls.push("Configure");
                }
                let mut cx = RIGHT - 20.0;
                for (c, label) in controls.iter().enumerate().rev() {
                    cx -= theme::button_w(t, s, label);
                    theme::button(r, t, s, cx, y + (ROW_H - theme::CONTROL_H) / 2.0, label, false, self.col == c, Some(crate::point::id(pointer::ROW, crate::point::pair(i + 1, c))));
                    cx -= 12.0;
                }
            } else {
                // Its state, in words: on (the accent says so) or off.
                let word = if e.off { "Off" } else { "On" };
                let w = t.width(MEDIUM, px(SMALL, s), word) / s;
                t.draw(r, MEDIUM, px(SMALL, s), (RIGHT - 28.0 - w) * s, (y + 56.0) * s, word, if e.off { INK3 } else { INK2 });
                if !e.off {
                    theme::chosen_dot(r, s, RIGHT - 46.0 - w, y + 49.0);
                }
                // The whole row can be pointed at: it takes the remote to its first action.
                crate::point::spot(LEFT * s, y.max(LIST_TOP) * s, (RIGHT - LEFT) * s, ROW_H * s, crate::point::id(pointer::BODY, i as u64 + 1));
            }
        }
        r.clip(None);
        if self.busy {
            theme::draw_facts(r, t, s, LEFT, LIST_END + 20.0, "WORKING\u{2026}", INK3);
        }
        if sv.now < self.note.1 {
            theme::toast(r, t, s, &self.note.0);
        }
        let _ = (BLACK, WHITE);
    }
}
