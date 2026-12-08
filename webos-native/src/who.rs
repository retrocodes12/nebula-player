//! Who's watching: the profiles on the account (up to six, each with its own
//! history, list and settings), the picker, and a profile's four-digit PIN.
use crate::account;
use crate::gl;
use crate::render::{Color, Renderer, BLACK, WHITE};
use crate::text::{Text, BOLD, SEMIBOLD};
use crate::ui::{px, Button, Nav, Screen, Services};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub color: Color,
    /// The name of its picture, when it has one this build knows.
    pub pic: String,
    /// A PIN's salt and hash, when the profile is locked.
    pub lock: Option<(String, String)>,
    /// It uses the first profile's add-ons.
    pub shares: bool,
}

const COLORS: [(&str, &str); 5] = [("b", "#0A84FF"), ("c", "#30D158"), ("d", "#BF5AF2"), ("e", "#FF9F0A"), ("f", "#FF375F")];

fn color_of(hex: &str) -> Option<Color> {
    let h = hex.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let part = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?, 255])
}

fn hex8(v: &Value) -> Option<String> {
    v.as_str().filter(|s| s.len() == 8 && s.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))).map(str::to_string)
}

/// The account's profiles from its two documents: `viewers` lists the first two,
/// `people` the others and everyone's extras. An account with neither has one profile.
pub fn profiles(viewers: &str, people: &str, account_name: &str) -> Vec<Profile> {
    let viewers: Value = serde_json::from_str(viewers).unwrap_or(Value::Null);
    let people: Value = serde_json::from_str(people).unwrap_or(Value::Null);
    let mut out: Vec<Profile> = Vec::new();
    let lists = [(&viewers["list"], ["a", "b"].as_slice()), (&people["list"], ["c", "d", "e", "f"].as_slice())];
    for (list, allowed) in lists {
        for v in list.as_array().into_iter().flatten() {
            let Some(id) = v["id"].as_str().filter(|id| allowed.contains(id)) else { continue };
            if out.iter().any(|p| p.id == id) {
                continue;
            }
            let nth = 2 + ["b", "c", "d", "e", "f"].iter().position(|x| *x == id).unwrap_or(0);
            let name = v["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).map(str::to_string).unwrap_or_else(|| if id == "a" { Some(account_name).filter(|n| !n.is_empty()).unwrap_or("You").to_string() } else { format!("Profile {nth}") });
            let fallback = COLORS.iter().find(|(i, _)| *i == id).map_or("#636366", |(_, c)| c);
            let extra = &people["x"][id];
            out.push(Profile {
                id: id.to_string(),
                name,
                color: v["av"].as_str().and_then(color_of).or(color_of(fallback)).unwrap_or([99, 99, 102, 255]),
                pic: extra["pic"].as_str().filter(|p| crate::who_pics::path(p).is_some()).unwrap_or("").to_string(),
                lock: hex8(&v["lock"]["s"]).zip(hex8(&v["lock"]["h"])),
                shares: id != "a" && extra["share"].as_i64() == Some(1),
            });
        }
    }
    if !out.iter().any(|p| p.id == "a") {
        out.insert(0, Profile { id: "a".into(), name: Some(account_name).filter(|n| !n.is_empty()).unwrap_or("You").to_string(), color: [99, 99, 102, 255], pic: String::new(), lock: None, shares: false });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// A PIN as the account stores it: FNV-1a over "salt:pin", a thousand rounds, eight hex digits.
pub fn pin_hash(salt: &str, pin: &str) -> String {
    let text = format!("{salt}:{pin}");
    let mut h: u32 = 2_166_136_261;
    for _ in 0..1000 {
        for c in text.bytes() {
            h = (h ^ c as u32).wrapping_mul(16_777_619);
        }
    }
    format!("{h:08x}")
}

/// The keypad under the PIN: digits, then delete and cancel.
const PAD: [&str; 12] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "Delete", "0", "Cancel"];

struct Pin {
    typed: String,
    key: usize,
    wrong_until: f32,
}

pub struct Who {
    list: Vec<Profile>,
    at: usize,
    pin: Option<Pin>,
    /// Each profile's picture as a texture (0 = none).
    faces: Vec<u32>,
    drawn: bool,
    /// The focus is on "Manage Profiles" under the circles.
    manage: bool,
}

impl Who {
    pub fn new(sv: &Services) -> Who {
        let list = sv.profiles.lock().map(|p| p.clone()).unwrap_or_default();
        let here = account::viewer().0;
        let at = list.iter().position(|p| p.id == here).unwrap_or(0);
        Who { faces: vec![0; list.len()], list, at, pin: None, drawn: false, manage: false }
    }

    fn pick(&self) -> Nav {
        let Some(p) = self.list.get(self.at) else { return Nav::Pop };
        if account::viewer() == (p.id.clone(), p.shares) {
            return Nav::Pop;
        }
        account::set_viewer(&p.id, p.shares);
        Nav::Reload
    }
}

impl Screen for Who {
    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        if let Some(mut pin) = self.pin.take() {
            let (col, row) = (pin.key % 3, pin.key / 3);
            let mut open = true;
            match b {
                Button::Back | Button::Exit => open = false,
                Button::Left if col > 0 => pin.key -= 1,
                Button::Right if col < 2 => pin.key += 1,
                Button::Up if row > 0 => pin.key -= 3,
                Button::Down if row < 3 => pin.key += 3,
                Button::Ok => match PAD[pin.key] {
                    "Delete" => {
                        pin.typed.pop();
                    }
                    "Cancel" => open = false,
                    digit => {
                        pin.typed.push_str(digit);
                        if pin.typed.len() == 4 {
                            let right = self.list.get(self.at).and_then(|p| p.lock.as_ref()).is_some_and(|(salt, hash)| &pin_hash(salt, &pin.typed) == hash);
                            if right {
                                return self.pick();
                            }
                            (pin.typed, pin.wrong_until) = (String::new(), sv.now + 2.5);
                        }
                    }
                },
                _ => {}
            }
            if open {
                self.pin = Some(pin);
            }
            return Nav::Stay;
        }
        if self.manage {
            match b {
                Button::Up => self.manage = false,
                Button::Back | Button::Exit => return Nav::Pop,
                Button::Ok => return Nav::Push(Box::new(crate::profiles::Profiles::new())),
                _ => {}
            }
            return Nav::Stay;
        }
        match b {
            Button::Back | Button::Exit => return Nav::Pop,
            Button::Left if self.at > 0 => self.at -= 1,
            Button::Right if self.at + 1 < self.list.len() => self.at += 1,
            Button::Down => self.manage = true,
            Button::Ok => {
                if self.list.get(self.at).is_some_and(|p| p.lock.is_some()) {
                    self.pin = Some(Pin { typed: String::new(), key: 4, wrong_until: 0.0 });
                } else {
                    return self.pick();
                }
            }
            _ => {}
        }
        Nav::Stay
    }

    fn update(&mut self, _dt: f32, sv: &Services) -> bool {
        !self.drawn || self.pin.as_ref().is_some_and(|p| sv.now < p.wrong_until)
    }

    fn pump(&mut self, r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        // The pictures are drawn once, at the size they show.
        let size = (120.0 * sv.s) as usize;
        let mut made = false;
        for (i, p) in self.list.iter().enumerate() {
            if self.faces[i] == 0 {
                if let Some(d) = crate::who_pics::path(&p.pic) {
                    self.faces[i] = r.texture(size as i32, size as i32, gl::ALPHA, Some(&crate::svg::fill(d, 24.0, size)));
                    made = true;
                }
            }
        }
        made
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        self.drawn = true;
        // `#who` the og's way: the mark, the question, a circle per profile (its colour at a fifth, a ring of it,
        // its picture or initial in it; the lit one inside a white ring), names under, "Manage Profiles" below.
        let mark = "Nebula";
        let mw = t.width(BOLD, px(34.0, s), mark) / s;
        let mx = 960.0 - (16.0 + 8.0 + mw) / 2.0;
        t.draw(r, BOLD, px(22.0, s), mx * s, 274.0 * s, "\u{25c6}", crate::theme::accent());
        t.draw(r, BOLD, px(34.0, s), (mx + 24.0) * s, 272.0 * s, mark, WHITE);
        let title = "Who's watching?";
        let w = t.width(BOLD, px(46.0, s), title);
        t.draw(r, BOLD, px(46.0, s), 960.0 * s - w / 2.0, 354.2 * s, title, WHITE);
        // Six fit one line: the tiles shrink when there are more than three (`#who.many`).
        let n = self.list.len().max(1) as f32;
        let (tile, gap, av, mono, letter) = if n > 3.0 { (210.0, 60.0, 192.0, 174.0, 72.0) } else { (250.0, 100.0, 222.0, 204.0, 84.0) };
        let x0 = 960.0 - (n * tile + n * gap) / 2.0 + gap / 2.0;
        let top = 424.0;
        for (i, p) in self.list.iter().enumerate() {
            let lit = i == self.at && self.pin.is_none() && !self.manage;
            let cx = x0 + i as f32 * (tile + gap) + tile / 2.0;
            let (ax, ay) = (cx - av / 2.0, top);
            crate::point::spot((cx - tile / 2.0) * s, top * s, tile * s, (av + 80.0) * s, crate::point::id(1, i as u64));
            if lit {
                r.ring(ax * s, ay * s, av * s, av * s, av / 2.0 * s, 6.0 * s, WHITE);
            } else if i == self.at {
                r.ring(ax * s, ay * s, av * s, av * s, av / 2.0 * s, 6.0 * s, [255, 255, 255, 51]);
            }
            let (mx, my) = (cx - mono / 2.0, ay + (av - mono) / 2.0);
            r.rrect(mx * s, my * s, mono * s, mono * s, mono / 2.0 * s, crate::render::alpha(p.color, 0.2));
            r.ring(mx * s, my * s, mono * s, mono * s, mono / 2.0 * s, 2.0 * s, crate::render::alpha(p.color, 0.6));
            let cy = ay + av / 2.0;
            if self.faces[i] != 0 {
                let f = mono * 112.0 / 204.0;
                r.glyph(self.faces[i], (cx - f / 2.0) * s, (cy - f / 2.0) * s, f * s, f * s, [0.0, 0.0, 1.0, 1.0], p.color);
            } else {
                let l: String = p.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_default();
                let lw = t.width(BOLD, px(letter, s), &l);
                t.draw(r, BOLD, px(letter, s), cx * s - lw / 2.0, (cy + letter * 0.36) * s, &l, p.color);
            }
            let name = t.ellipsis(SEMIBOLD, px(24.0, s), &p.name, tile * s, false);
            let nw = t.width(SEMIBOLD, px(24.0, s), &name);
            t.draw(r, SEMIBOLD, px(24.0, s), cx * s - nw / 2.0, (ay + av + 18.0 + 24.1) * s, &name, WHITE);
            if p.lock.is_some() {
                crate::vicon::draw(r, &crate::vicon::LOCK, cx * s, (ay + av + 18.0 + 31.0 + 6.0 + 12.0) * s, 22.0 * s, crate::theme::INK2);
            }
        }
        // "Manage Profiles" (`.who-btn`): an outlined pill, lit with the og's soft ring.
        let words = "Manage Profiles";
        let bw = t.width(SEMIBOLD, px(22.0, s), words) / s + 80.0;
        let (bx, by, bh) = (960.0 - bw / 2.0, 781.0, 62.0);
        r.ring(bx * s, by * s, bw * s, bh * s, bh / 2.0 * s, (1.0 * s).max(1.0), [255, 255, 255, 26]);
        if self.manage {
            r.rrect(bx * s, by * s, bw * s, bh * s, bh / 2.0 * s, [255, 255, 255, 30]);
            r.ring((bx - 3.0) * s, (by - 3.0) * s, (bw + 6.0) * s, (bh + 6.0) * s, (bh / 2.0 + 3.0) * s, 3.0 * s, WHITE);
        }
        t.draw(r, SEMIBOLD, px(22.0, s), (bx + 40.0) * s, (by + 16.0 + 22.1) * s, words, if self.manage { WHITE } else { crate::theme::INK2 });
        crate::point::spot(bx * s, by * s, bw * s, bh * s, crate::point::id(3, 0));

        let Some(pin) = &self.pin else { return };
        r.fill(0.0, 0.0, 1920.0 * s, 1080.0 * s, [0, 0, 0, 252]);
        crate::point::cover_all(1920.0 * s, 1080.0 * s);
        let who = self.list.get(self.at).map_or("", |p| p.name.as_str());
        let head = if sv.now < pin.wrong_until { "That is not the PIN. Try again.".to_string() } else { format!("Enter the PIN for {who}") };
        let hw = t.width(SEMIBOLD, px(36.0, s), &head);
        t.draw(r, SEMIBOLD, px(36.0, s), 960.0 * s - hw / 2.0, 250.0 * s, &head, WHITE);
        for i in 0..4 {
            let x = 960.0 - 105.0 + i as f32 * 60.0;
            if i < pin.typed.len() {
                r.rrect(x * s, 300.0 * s, 30.0 * s, 30.0 * s, 15.0 * s, WHITE);
            } else {
                r.ring(x * s, 300.0 * s, 30.0 * s, 30.0 * s, 15.0 * s, 2.0 * s, [255, 255, 255, 120]);
            }
        }
        for (i, label) in PAD.iter().enumerate() {
            let (x, y) = (960.0 - 255.0 + (i % 3) as f32 * 174.0, 390.0 + (i / 3) as f32 * 112.0);
            let lit = i == pin.key;
            r.rrect(x * s, y * s, 162.0 * s, 100.0 * s, 22.0 * s, if lit { WHITE } else { [255, 255, 255, 22] });
            crate::point::spot(x * s, y * s, 162.0 * s, 100.0 * s, crate::point::id(2, i as u64));
            let size = if label.len() > 1 { 22.0 } else { 38.0 };
            let lw = t.width(SEMIBOLD, px(size, s), label);
            t.draw(r, SEMIBOLD, px(size, s), (x + 81.0) * s - lw / 2.0, (y + 50.0 + size * 0.36) * s, label, if lit { BLACK } else { WHITE });
        }
    }

    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        let at = crate::point::n(id) as usize;
        match (crate::point::zone(id), &mut self.pin) {
            (2, Some(pin)) if at < PAD.len() && pin.key != at => pin.key = at,
            (1, None) if at < self.list.len() && (self.at != at || self.manage) => (self.at, self.manage) = (at, false),
            (3, None) if !self.manage => self.manage = true,
            _ => return false,
        }
        true
    }

    fn close(&mut self, r: &mut Renderer) {
        for tex in self.faces.drain(..).filter(|t| *t != 0) {
            r.delete_texture(tex);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_colour_must_be_six_hex_digits() {
        assert_eq!(color_of("#0A84FF"), Some([10, 132, 255, 255]));
        assert_eq!(color_of("#\u{20ac}abc"), None);
        assert_eq!(color_of("#zzzzzz"), None);
    }

    use super::*;
    use serde_json::json;

    #[test]
    fn the_pin_hash_matches_the_other_apps() {
        assert_eq!(pin_hash("0a1b2c3d", "1234"), "10100505");
        assert_eq!(pin_hash("ffffffff", "0000"), "11ce4385");
        assert_eq!(pin_hash("00000000", "9999"), "e4f71e45");
    }

    #[test]
    fn profiles_come_from_both_documents() {
        let viewers = json!({ "at": 5, "list": [{ "id": "a", "name": "Sam", "av": "#112233" }, { "id": "b", "name": "", "av": "#0A84FF", "lock": { "s": "0a1b2c3d", "h": "10100505" } }, { "id": "z", "name": "Bad" }] }).to_string();
        let people = json!({ "at": 6, "list": [{ "id": "d", "name": "Kid" }, { "id": "b", "name": "Not here" }], "x": { "a": { "pic": "rocket" }, "d": { "pic": "nothing-like-it", "share": 1 }, "b": { "share": 1 } } }).to_string();
        let list = profiles(&viewers, &people, "sam");
        assert_eq!(list.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["a", "b", "d"]);
        assert_eq!((list[0].name.as_str(), list[0].color, list[0].pic.as_str(), list[0].shares), ("Sam", [0x11, 0x22, 0x33, 255], "rocket", false));
        assert_eq!((list[1].name.as_str(), list[1].lock.clone(), list[1].shares), ("Profile 2", Some(("0a1b2c3d".to_string(), "10100505".to_string())), true));
        assert_eq!((list[2].name.as_str(), list[2].pic.as_str(), list[2].shares, list[2].color), ("Kid", "", true, [0xBF, 0x5A, 0xF2, 255]));
    }

    #[test]
    fn an_account_without_profiles_has_one() {
        let list = profiles("", "", "sam");
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].id.as_str(), list[0].name.as_str()), ("a", "sam"));
        assert_eq!(profiles("not json", "{}", "")[0].name, "You");
    }
}
