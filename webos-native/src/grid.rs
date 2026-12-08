//! A grid of posters the focus walks through: search results, My List.
use crate::addon::Item;
use crate::card::{draw_poster, CARD_H, CARD_W};
use crate::images::Loader;
use crate::pics::Pics;
use crate::render::Renderer;
use crate::text::Text;
use crate::ui::{ease_unit, Button, Services};

const GAP: f32 = 24.0;
const PITCH_X: f32 = CARD_W + GAP;
const PITCH_Y: f32 = CARD_H + 112.0;
/// The pointer spots of a grid's cards (`point::id(GRID, cell)`); a screen with a grid gives its other spots other zones.
pub const GRID: u64 = 1;

pub enum Move {
    Stay,
    Open(Item),
    /// The focus left the grid through its left edge or its top.
    Left,
    Up,
}

pub struct Grid {
    cells: Vec<(Item, Option<Vec<String>>)>,
    cols: usize,
    x0: f32,
    y0: f32,
    focus: usize,
    lit: f32,
    scroll: f32,
    /// How fast `scroll` is moving (its spring).
    glide: f32,
    target: f32,
    pics: Pics,
    /// The grid is part of a page that scrolls with it: the lit row is brought up only as far as needed for it to
    /// show whole above this line (the og's scrolling into view), not to the grid's top.
    pub page_foot: Option<f32>,
    /// Columns this far apart (a grid as wide as the og's 1728 px spreads its cards).
    pitch_x: f32,
}

/// Where the focus goes from cell `at` in a grid of `len` cells and `cols` columns; None = it leaves the grid.
pub fn step(at: usize, len: usize, cols: usize, b: Button) -> Option<usize> {
    match b {
        Button::Right if at % cols + 1 < cols && at + 1 < len => Some(at + 1),
        Button::Right => Some(at),
        Button::Left if at % cols > 0 => Some(at - 1),
        Button::Up if at >= cols => Some(at - cols),
        // Down from a full row onto a short last row lands on its last card.
        Button::Down if at / cols < (len - 1) / cols => Some((at + cols).min(len - 1)),
        Button::Down => Some(at),
        _ => None,
    }
}

impl Grid {
    pub fn new(loader: &Loader, cols: usize, x0: f32, y0: f32) -> Grid {
        Grid { cells: Vec::new(), cols, x0, y0, focus: 0, lit: 0.0, scroll: 0.0, glide: 0.0, target: 0.0, pics: Pics::new(loader), page_foot: None, pitch_x: PITCH_X }
    }

    /// A grid `width` wide (its cards spread to fill it) on a page that scrolls with it.
    pub fn on_page(mut self, width: f32, foot: f32) -> Grid {
        self.pitch_x = if self.cols > 1 { (width - CARD_W) / (self.cols - 1) as f32 } else { PITCH_X };
        self.page_foot = Some(foot);
        self
    }

    /// How far the grid (and the page around it) has scrolled.
    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    /// The focus left the grid for the page above it: the page goes back to its top.
    pub fn rest(&mut self) {
        self.target = 0.0;
    }

    /// The focus comes into the grid (from above): the page brings its lit row into sight.
    pub fn enter(&mut self) {
        self.lit = 0.0;
        self.aim();
    }

    /// Where the grid starts on its page.
    pub fn place(&mut self, y0: f32) {
        self.y0 = y0;
    }

    fn aim(&mut self) {
        let row = (self.focus / self.cols) as f32;
        self.target = match self.page_foot {
            Some(foot) => (self.y0 + row * PITCH_Y + CARD_H + 80.0 - foot).max(0.0),
            None => row * PITCH_Y,
        };
    }

    pub fn set(&mut self, r: &mut Renderer, loader: &Loader, items: Vec<Item>) {
        self.pics.close(r);
        self.pics = Pics::new(loader);
        self.cells = items.into_iter().map(|i| (i, None)).collect();
        (self.focus, self.scroll, self.target) = (0, 0.0, 0.0);
    }

    /// Adds a further page of titles after the ones shown.
    pub fn append(&mut self, items: Vec<Item>) {
        self.cells.extend(items.into_iter().map(|i| (i, None)));
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    /// The focus is within three rows of the end: time to ask for more.
    pub fn near_end(&self) -> bool {
        !self.cells.is_empty() && self.focus + 3 * self.cols >= self.cells.len()
    }

    pub fn has(&self, item: &Item) -> bool {
        self.cells.iter().any(|(c, _)| c.id == item.id && c.kind == item.kind)
    }

    /// The title the focus is on.
    pub fn focused(&self) -> Option<&Item> {
        self.cells.get(self.focus).map(|c| &c.0)
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub fn key(&mut self, b: Button) -> Move {
        if self.cells.is_empty() {
            return if b == Button::Left { Move::Left } else { Move::Up };
        }
        if b == Button::Ok {
            return Move::Open(self.cells[self.focus].0.clone());
        }
        match step(self.focus, self.cells.len(), self.cols, b) {
            Some(to) => {
                if to != self.focus {
                    (self.focus, self.lit) = (to, 0.0);
                    self.aim();
                }
                Move::Stay
            }
            None if b == Button::Left => Move::Left,
            None if b == Button::Up => Move::Up,
            None => Move::Stay,
        }
    }

    /// The pointer rests on a cell: it takes the focus, the grid does not scroll. True when the focus moved.
    pub fn point(&mut self, id: u64) -> bool {
        let at = crate::point::n(id) as usize;
        if crate::point::zone(id) != GRID || at >= self.cells.len() || at == self.focus {
            return false;
        }
        (self.focus, self.lit) = (at, 0.0);
        true
    }

    /// The grid's own spot `id`.
    pub fn owns(id: u64) -> bool {
        crate::point::zone(id) == GRID
    }

    pub fn update(&mut self, dt: f32, focused: bool, sv: &Services) -> bool {
        crate::ui::spring(&mut self.scroll, &mut self.glide, self.target, crate::ui::GLIDE, dt) | ease_unit(&mut self.lit, if focused { 1.0 } else { 0.0 }, 20.0, dt) | self.pics.busy(sv.now)
    }

    pub fn pump(&mut self, r: &mut Renderer, sv: &Services) -> bool {
        self.pics.pump(r, sv.now, sv.frame)
    }

    pub fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        for (i, (item, label)) in self.cells.iter_mut().enumerate() {
            let x = self.x0 + (i % self.cols) as f32 * self.pitch_x;
            let y = self.y0 + (i / self.cols) as f32 * PITCH_Y - self.scroll;
            if y > 1080.0 + PITCH_Y || y + PITCH_Y < -PITCH_Y {
                continue;
            }
            self.pics.want(i as u64, &item.poster, (CARD_W * s) as u32, (CARD_H * s) as u32);
            let shown = self.pics.get(i as u64, sv.now, sv.frame);
            draw_poster(r, t, item, label, 0.0, shown, x, y, s, if i == self.focus { self.lit } else { 0.0 });
            crate::point::spot(x * s, y * s, CARD_W * s, (CARD_H + 90.0) * s, crate::point::id(GRID, i as u64));
        }
    }

    pub fn close(&mut self, r: &mut Renderer) {
        self.pics.close(r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_focus_walks_a_grid_and_leaves_by_the_left_and_the_top() {
        // 7 cells in 3 columns: rows 0 1 2 / 3 4 5 / 6
        assert_eq!(step(0, 7, 3, Button::Right), Some(1));
        assert_eq!(step(2, 7, 3, Button::Right), Some(2));
        assert_eq!(step(6, 7, 3, Button::Right), Some(6));
        assert_eq!(step(3, 7, 3, Button::Left), None);
        assert_eq!(step(1, 7, 3, Button::Up), None);
        assert_eq!(step(4, 7, 3, Button::Up), Some(1));
        assert_eq!(step(1, 7, 3, Button::Down), Some(4));
        assert_eq!(step(5, 7, 3, Button::Down), Some(6));
        assert_eq!(step(6, 7, 3, Button::Down), Some(6));
    }
}
