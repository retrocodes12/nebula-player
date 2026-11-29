//! Signing the television in: it shows a code, the viewer approves it from a
//! phone or computer that is already signed in, and the account arrives here.
use crate::account::{self, Code, Poll, SITE};
use crate::render::{Renderer, BLACK, WHITE};
use crate::text::{Text, MONO, REGULAR};
use crate::ui::{px, Button, Nav, Screen, Services, CONTENT_X, INK_DIM, INK_FAINT};
use qrcode::{Color as Module, QrCode};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

enum Event {
    Code(Code),
    NoCode,
    Expired,
    Linked(String),
}

pub struct SignIn {
    rx: Receiver<Event>,
    /// Held while the screen is open: the code stops being asked about when it closes.
    _stop: Sender<()>,
    code: Option<String>,
    /// The code's QR picture: its width in modules and which are dark.
    qr: Option<(usize, Vec<bool>)>,
    status: String,
    expired: bool,
    /// Signed in: close and let the app load the account.
    done_at: Option<f32>,
}

/// The modules of a QR code for `text`: its width and one flag per module, row by row.
/// Draws a QR code on a white card `size` wide at (`x0`, `y0`), in 1080p units.
pub fn draw_qr(r: &mut crate::render::Renderer, s: f32, qr: &(usize, Vec<bool>), x0: f32, y0: f32, size: f32) {
    let (n, dark) = (qr.0, &qr.1);
    r.rrect(x0 * s, y0 * s, size * s, size * s, 18.0 * s, WHITE);
    let cell = (size - 60.0) / n as f32;
    for (i, _) in dark.iter().enumerate().filter(|(_, on)| **on) {
        // Whole pixels, and a hair of overlap, so no light seams cut the code.
        let (px0, py0) = (((x0 + 30.0 + (i % n) as f32 * cell) * s).floor(), ((y0 + 30.0 + (i / n) as f32 * cell) * s).floor());
        r.fill(px0, py0, (cell * s).ceil() + 0.5, (cell * s).ceil() + 0.5, BLACK);
    }
}

pub fn qr_modules(text: &str) -> Option<(usize, Vec<bool>)> {
    let code = QrCode::new(text.as_bytes()).ok()?;
    Some((code.width(), code.to_colors().into_iter().map(|c| c == Module::Dark).collect()))
}

/// The address the QR code opens: the web player with the code filled in.
pub fn link_for(code: &str) -> String {
    format!("{SITE}/player/?link={code}")
}

/// Asks for a code, then asks every three seconds whether it was approved, for as long as the screen that shows it
/// is open (it holds the other end of `stop`): before, a code left behind with Back went on being asked about until
/// it ran out, and with no connection for good.
fn start(agent: ureq::Agent) -> (Receiver<Event>, Sender<()>) {
    let (tx, rx) = channel();
    let (stop, stopped) = channel::<()>();
    std::thread::spawn(move || {
        let Some(code) = account::tv_code(&agent) else {
            let _ = tx.send(Event::NoCode);
            return;
        };
        let poll = code.poll.clone();
        if tx.send(Event::Code(code)).is_err() {
            return;
        }
        while stopped.recv_timeout(Duration::from_secs(3)) == Err(RecvTimeoutError::Timeout) {
            let event = match account::tv_poll(&agent, &poll) {
                Poll::Pending => continue,
                Poll::Expired => Event::Expired,
                Poll::Linked(creds) => {
                    account::save_creds(&creds);
                    Event::Linked(creds.name)
                }
            };
            let _ = tx.send(event);
            return;
        }
    });
    (rx, stop)
}

impl SignIn {
    pub fn new(sv: &Services) -> SignIn {
        let (rx, stop) = start(sv.agent.clone());
        SignIn { rx, _stop: stop, code: None, qr: None, status: "Getting a code…".into(), expired: false, done_at: None }
    }
}

impl Screen for SignIn {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Inherit
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        match b {
            Button::Back | Button::Exit => Nav::Pop,
            Button::Ok if self.expired => {
                *self = SignIn::new(sv);
                Nav::Stay
            }
            _ => Nav::Stay,
        }
    }

    fn update(&mut self, _dt: f32, _sv: &Services) -> bool {
        false
    }

    fn pump(&mut self, _r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        let Ok(event) = self.rx.try_recv() else { return false };
        match event {
            Event::Code(c) => {
                self.qr = qr_modules(&link_for(&c.code));
                self.code = Some(c.code);
                self.status = "Waiting for you to approve it…".into();
            }
            Event::NoCode => {
                self.status = "The sign-in service did not answer. Press OK to try again.".into();
                self.expired = true;
            }
            Event::Expired => {
                self.status = "This code ran out. Press OK for a new one.".into();
                self.expired = true;
            }
            Event::Linked(name) => {
                self.status = if name.is_empty() { "Signed in.".into() } else { format!("Signed in as {name}.") };
                self.done_at = Some(sv.now + 1.2);
            }
        }
        true
    }

    fn wants(&mut self, sv: &Services) -> Nav {
        match self.done_at {
            Some(at) if sv.now >= at => Nav::Reload,
            _ => Nav::Stay,
        }
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        crate::theme::header(r, t, s, "Your account", "Sign in to Nebula");
        let steps = ["Your add-ons, your list and where you stopped watching come with your account.", "On a phone or computer where you are signed in, scan the code on the right,", "or open play.rifflehq.in, go to Profile, and type this under Code from the TV:"];
        for (i, line) in steps.iter().enumerate() {
            t.draw(r, REGULAR, px(crate::theme::BODY, s), CONTENT_X * s, (176.0 + 38.0 * i as f32) * s, line, INK_DIM);
        }
        if let Some(code) = &self.code {
            let spaced: String = code.chars().map(|c| format!("{c} ")).collect();
            t.draw(r, MONO, px(110.0, s), CONTENT_X * s, 506.0 * s, spaced.trim_end(), if self.expired { INK_FAINT } else { WHITE });
        }
        t.draw(r, REGULAR, px(crate::theme::BODY, s), CONTENT_X * s, 606.0 * s, &self.status, WHITE);
        if self.expired {
            // "Press OK for a new one": a click on it does the same.
            crate::point::spot(CONTENT_X * s, 566.0 * s, (t.width(REGULAR, px(22.0, s), &self.status) / s + 20.0) * s, 60.0 * s, crate::point::id(1, 0));
        }
        t.draw(r, MONO, px(crate::theme::FACTS, s), CONTENT_X * s, 990.0 * s, "BACK: NOT NOW", INK_FAINT);
        if let (Some((n, dark)), false) = (&self.qr, self.expired) {
            // A white card with a quiet border, as scanners expect.
            let (size, x0, y0) = (420.0, 1300.0, 226.0);
            r.rrect(x0 * s, y0 * s, size * s, size * s, 18.0 * s, WHITE);
            let cell = (size - 60.0) / *n as f32;
            for (i, on) in dark.iter().enumerate() {
                if *on {
                    let (cx, cy) = ((i % n) as f32, (i / n) as f32);
                    // Whole pixels, and a hair of overlap, so no light seams cut the code.
                    let (px0, py0) = (((x0 + 30.0 + cx * cell) * s).floor(), ((y0 + 30.0 + cy * cell) * s).floor());
                    r.fill(px0, py0, (cell * s).ceil() + 0.5, (cell * s).ceil() + 0.5, BLACK);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_becomes_a_square_qr_with_finder_corners() {
        let (n, dark) = qr_modules(&link_for("ABC123")).unwrap();
        assert_eq!(dark.len(), n * n);
        assert!(n >= 21);
        // The three finder patterns start with a dark module in their corner; the fourth corner has none.
        assert!(dark[0] && dark[n - 1] && dark[n * (n - 1)]);
        assert_eq!(link_for("ABC123"), "https://play.rifflehq.in/player/?link=ABC123");
    }
}
