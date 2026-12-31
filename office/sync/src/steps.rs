//! The app's undo steps and Loro's. The app keeps its own list (whole old documents, with their
//! names for the Undo button); in a shared document one of those would take back everybody's work
//! since. So the app's undo is let through, and what it put in the document's place is replaced by
//! Loro's undo of what this person did in that step (live.rs).

use crate::shared::Shared;

/// An app counts its undo steps by a mark that is one higher with each (evicted ones included).
#[derive(Default)]
pub struct Steps {
    mark: u64,
    /// A step's mark, and how many steps Loro had before it.
    open: Vec<(u64, usize)>,
    /// Undone ones: how many redos Loro had before it; none for one that began and was undone
    /// between two looks, which Loro has never heard of.
    undone: Vec<Option<usize>>,
}

type Go = fn(&mut Shared) -> loro::LoroResult<bool>;
/// Goes back until `count` is `n`. Loro passes over a step that would change nothing (others have
/// written over it) and takes the one before it too: that one is done again.
fn back(sh: &mut Shared, n: usize, count: fn(&Shared) -> usize, go: Go, again: Go) {
    while count(sh) > n && go(sh).unwrap_or(false) {}
    while count(sh) < n && again(sh).unwrap_or(false) {}
}

impl Steps {
    pub fn new(mark: u64) -> Steps {
        Steps { mark, ..Default::default() }
    }

    /// The app's undos and redos (true) since, each with the mark before it. True: the app's
    /// document is one of its old ones now, and has to be made the shared one again.
    pub fn follow(&mut self, sh: &mut Shared, events: &[(bool, u64)]) -> bool {
        let mut any = false;
        for &(redo, mark) in events {
            if redo {
                // (what Loro doesn't know is a new step to it)
                let Some(Some(n)) = self.undone.pop() else { continue };
                self.open.push((mark + 1, sh.undo_count()));
                back(sh, n, Shared::redo_count, Shared::redo, Shared::undo);
                self.mark = mark + 1;
                any = true;
            } else if mark > self.mark {
                // a step that began since; that one ended the app's redos before it
                if self.undone.last().is_some_and(Option::is_some) {
                    self.undone.clear();
                }
                self.undone.push(None);
            } else {
                self.open.retain(|s| s.0 <= mark);
                if self.open.last().is_some_and(|s| s.0 == mark) {
                    let before = self.open.pop().map_or(0, |s| s.1);
                    self.undone.push(Some(sh.redo_count()));
                    back(sh, before, Shared::undo_count, Shared::undo, Shared::redo);
                }
                self.mark = mark.saturating_sub(1);
                any = true;
            }
        }
        any
    }

    /// The app changed the document outside of any step after an undo (it renews a field): were that
    /// a step for Loro, it would end the redo.
    pub fn aside(&self) -> bool {
        !self.undone.is_empty()
    }

    /// What the app has now belongs to its step `mark`.
    pub fn local(&mut self, sh: &mut Shared, mark: u64) {
        if mark > self.mark {
            sh.step();
            let n = sh.undo_count();
            self.open.extend((self.mark + 1..=mark).map(|m| (m, n)));
            self.undone.clear();
        } else {
            // steps joined into one: it goes back to where the first began
            self.open.retain(|s| s.0 <= mark);
        }
        self.mark = mark;
    }
}
