//! Home's Continue Watching row, kept in step with the account's progress.
use super::*;

impl Home {
    /// Sets what Continue Watching shows (the first row; gone when the list is empty).
    /// A title that was already there keeps its picture.
    pub fn set_continue(&mut self, r: &mut Renderer, list: Vec<(Item, f32)>) {
        let old = self.rows.iter().position(|row| row.order == 0);
        let (mut kept, gen) = old.map(|i| (std::mem::take(&mut self.rows[i].cards), self.rows[i].gen + 1)).unwrap_or_default();
        let cards: Vec<Card> = list
            .into_iter()
            .map(|(item, part)| match kept.iter().position(|c| c.item.id == item.id && c.item.kind == item.kind && matches!(c.tex, Tex::Ready { .. })) {
                Some(i) => Card { part, ..kept.swap_remove(i) },
                None => Card { item, tex: Tex::None, label: None, part },
            })
            .collect();
        for card in kept {
            if let Tex::Ready { tex, .. } = card.tex {
                r.delete_texture(tex);
                self.posters -= 1;
            }
        }
        match (old, cards.is_empty()) {
            (Some(i), true) => {
                self.rows.remove(i);
                self.focus_row = self.focus_row.saturating_sub(1);
            }
            (Some(i), false) => {
                let row = &mut self.rows[i];
                (row.focus, row.gen) = (row.focus.min(cards.len() - 1), gen);
                row.cards = cards;
            }
            (None, false) => {
                self.rows.insert(0, RowView { order: 0, gen, title: "Continue Watching".into(), from: String::new(), more: None, see_all: false, two_lines: false, cards, focus: 0, scroll: 0.0, glide: 0.0, target: 0.0 });
                self.focus_row = if self.touched { self.focus_row + 1 } else { 0 };
            }
            (None, true) => {}
        }
        if !self.rows.is_empty() {
            self.focus_row = self.focus_row.min(self.rows.len() - 1);
            self.refocus();
        }
    }
}
