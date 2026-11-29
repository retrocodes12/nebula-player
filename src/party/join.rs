//! Joining a watch party from Settings: the code typed with the remote, then
//! the party's stream opens in the player and follows the host.
use super::{play_of, Event, Party};
use crate::keys::{Keyboard, Typed};
use crate::player::PlayerScreen;
use crate::render::{Renderer, WHITE};
use crate::text::{Text, MEDIUM, MONO, REGULAR};
use crate::ui::{px, Button, Nav, Screen, Services, CONTENT_X, INK_DIM, INK_FAINT};

pub struct Join {
    keys: Keyboard,
    note: String,
    waiting: bool,
}

impl Join {
    pub fn new(_sv: &Services) -> Join {
        Join { keys: Keyboard::default(), note: String::new(), waiting: false }
    }

    /// Already joining `code` (a launch that names it).
    pub fn joining(code: &str, sv: &Services) -> Join {
        let mut me = Join::new(sv);
        if let (Some(p), Ok(mut slot)) = (Party::join(&sv.agent, "Guest", code), sv.party.lock()) {
            *slot = Some(p);
            (me.waiting, me.note) = (true, "Joining\u{2026}".into());
        }
        me
    }
}

impl Screen for Join {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Inherit
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        if self.waiting {
            if matches!(b, Button::Back | Button::Exit) {
                if let Ok(mut slot) = sv.party.lock() {
                    *slot = None;
                }
                self.waiting = false;
            }
            return Nav::Stay;
        }
        match self.keys.key(b) {
            Typed::Leave => return Nav::Pop,
            Typed::Done => {
                let code: String = self.keys.text.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
                if !(4..=8).contains(&code.len()) {
                    self.note = "A watch party's code is five letters and numbers.".into();
                    return Nav::Stay;
                }
                let name = crate::account::load_creds().map(|c| c.name).filter(|n| !n.is_empty()).unwrap_or("Guest".into());
                match Party::join(&sv.agent, &name, &code) {
                    Some(p) => {
                        if let Ok(mut slot) = sv.party.lock() {
                            *slot = Some(p);
                        }
                        (self.waiting, self.note) = (true, "Joining\u{2026}".into());
                    }
                    None => self.note = "Watch party is not available in this run.".into(),
                }
            }
            Typed::Stay => {}
        }
        Nav::Stay
    }

    fn update(&mut self, _dt: f32, _sv: &Services) -> bool {
        self.waiting
    }

    fn pump(&mut self, _r: &mut Renderer, _t: &mut Text, _sv: &Services) -> bool {
        false
    }

    fn wants(&mut self, sv: &Services) -> Nav {
        if !self.waiting {
            return Nav::Stay;
        }
        let Ok(mut slot) = sv.party.lock() else { return Nav::Stay };
        let Some(p) = slot.as_mut() else { return Nav::Stay };
        for e in p.poll() {
            match e {
                Event::In(..) => {
                    let Some(play) = p.stream.as_ref().and_then(play_of) else {
                        self.note = "This party watches something this TV cannot open.".into();
                        continue;
                    };
                    self.waiting = false;
                    drop(slot);
                    return Nav::Replace(Box::new(PlayerScreen::new(play, sv)));
                }
                Event::Ended(why) => {
                    (self.waiting, self.note) = (false, why);
                    *slot = None;
                    return Nav::Stay;
                }
                _ => {}
            }
        }
        Nav::Stay
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        crate::theme::header(r, t, s, "Watch party", "Join a watch party");
        t.draw(r, REGULAR, px(crate::theme::SMALL, s), CONTENT_X * s, 200.0 * s, "The code is on the host's screen. Everyone watches together; play, pause and jumps follow the host.", INK_DIM);
        let shown = if self.keys.text.is_empty() { "ABCDE".to_string() } else { self.keys.text.to_uppercase() };
        t.draw(r, MONO, px(40.0, s), CONTENT_X * s, 290.0 * s, &shown, if self.keys.text.is_empty() { INK_FAINT } else { WHITE });
        if !self.note.is_empty() {
            t.draw(r, MEDIUM, px(crate::theme::SMALL, s), CONTENT_X * s, 340.0 * s, &self.note, INK_DIM);
        }
        if !self.waiting {
            self.keys.draw(r, t, s, 530.0, 380.0);
        }
    }

    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        !self.waiting && self.keys.point(id)
    }
}
