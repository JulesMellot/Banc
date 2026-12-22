//! What to ask the depot next, when several cards wait for its word.

use std::collections::VecDeque;

use banc_proto::local::{Content, DEPOT_PAGE};

/// Files that the depot does not have, one after the other, before leaving a
/// card for the next look: it receives them in about the same order.
const MISSES: usize = 16;
/// Of the first page. Each one doubles, so that a card the depot has not
/// begun to receive costs a few questions only.
const FIRST_PAGE: usize = 16;

/// The files to ask about, one of each card in turn: a card that the depot
/// does not have cannot keep it from being asked about the others.
pub struct Questions {
    cards: Vec<Waiting>,
    page: usize,
}

struct Waiting {
    files: VecDeque<Content>,
    misses: usize,
}

impl Questions {
    /// The files of each card, in the order the depot should receive them.
    pub fn new(cards: impl IntoIterator<Item = VecDeque<Content>>) -> Self {
        let cards = cards.into_iter();
        Self {
            cards: cards.map(|files| Waiting { files, misses: 0 }).collect(),
            page: FIRST_PAGE,
        }
    }

    /// The next files, with the number of their card. Empty: nothing more
    /// to ask for now.
    pub fn next_page(&mut self) -> Vec<(usize, Content)> {
        let mut page = Vec::new();
        loop {
            let before = page.len();
            for (number, card) in self.cards.iter_mut().enumerate() {
                if page.len() == self.page {
                    self.page = (self.page * 2).min(DEPOT_PAGE);
                    return page;
                }
                if card.misses < MISSES {
                    page.extend(card.files.pop_front().map(|file| (number, file)));
                }
            }
            if page.len() == before {
                return page;
            }
        }
    }

    /// Takes the answers to a page, in its order. Without any, the depot
    /// does not answer: `false`, and nothing more to ask.
    pub fn answered(&mut self, page: &[(usize, Content)], held: &[Option<bool>]) -> bool {
        for ((number, file), held) in page.iter().zip(held) {
            let card = &mut self.cards[*number];
            match held {
                Some(true) => card.misses = 0,
                Some(false) => card.misses += 1,
                // After the others: perhaps on a depot that is off.
                None => card.files.push_back(*file),
            }
        }
        held.iter().any(Option::is_some)
    }
}

#[cfg(test)]
mod tests {
    use banc_blobs::Hash;

    use super::*;

    fn card(name: &str, files: usize) -> VecDeque<Content> {
        let file = |n| Content {
            hash: Hash::of(format!("{name}{n}").as_bytes()),
            size: 1,
        };
        (0..files).map(file).collect()
    }

    /// Asks everything, and gives the number of files asked of each card.
    fn ask(cards: &[VecDeque<Content>], held: impl Fn(usize) -> Option<bool>) -> Vec<usize> {
        let mut asked = vec![0; cards.len()];
        let mut questions = Questions::new(cards.to_vec());
        for _ in 0..1_000 {
            let page = questions.next_page();
            assert!(page.len() <= DEPOT_PAGE);
            for (number, _) in &page {
                asked[*number] += 1;
            }
            let held: Vec<_> = page.iter().map(|(number, _)| held(*number)).collect();
            if page.is_empty() || !questions.answered(&page, &held) {
                return asked;
            }
        }
        panic!("asks without an end");
    }

    #[test]
    fn every_file_that_the_depot_has_is_asked_once() {
        let cards = [card("a", 3_000), card("b", 7), card("c", 0)];
        assert_eq!(ask(&cards, |_| Some(true)), [3_000, 7, 0]);
        assert_eq!(ask(&[], |_| Some(true)), [0; 0]);
    }

    #[test]
    fn a_card_that_the_depot_does_not_have_leaves_room_for_the_others() {
        let cards = [card("a", 100_000), card("b", 500), card("c", 2)];
        // From the first page on, whatever the time left after it.
        let mut questions = Questions::new(cards.to_vec());
        let page = questions.next_page();
        assert_eq!(page.iter().filter(|(number, _)| *number == 1).count(), 7);

        let asked = ask(&cards, |number| Some(number != 0));
        assert!((MISSES..100).contains(&asked[0]), "{asked:?}");
        assert_eq!(asked[1..], [500, 2]);
    }

    #[test]
    fn a_depot_that_is_off_is_left_alone() {
        let cards = [card("a", 100_000), card("b", 500)];
        assert_eq!(ask(&cards, |_| None), [8, 8]);
    }

    /// The files of one card are on another depot, which is off.
    #[test]
    fn a_file_without_an_answer_comes_after_the_others() {
        let mut questions = Questions::new([card("a", 20), card("b", 40)]);
        let mut held = 0;
        for _ in 0..10 {
            let page = questions.next_page();
            let answers: Vec<_> = page
                .iter()
                .map(|(number, _)| (*number == 1).then_some(true))
                .collect();
            held += answers.iter().flatten().count();
            if !questions.answered(&page, &answers) {
                break;
            }
        }
        assert_eq!(held, 40);
    }
}
