//! An app's open document and the room's, kept the same.

use std::sync::Arc;

use loro::{Frontiers, LoroResult, VersionVector};
use serde_json::Value;

use crate::comments::{Done, Op};
use crate::shared::{Changes, Shared};
use crate::steps::Steps;

/// Somebody else in the document.
#[derive(Clone, Debug, PartialEq)]
pub struct Other {
    pub slot: u32,
    pub user: String,
    pub at: Value,
}

/// What an app's side does (osada-word, osada-grid, osada-deck).
pub trait Model: Sized {
    /// The app's open document with what belongs to it (its session).
    type App;
    /// A place in the document kept over a change.
    type Held;
    /// As osada calls it.
    const NAME: &'static str;
    /// The document's shape in Loro: clients with different ones can't share a room.
    const SHAPE: u32;

    /// Another app of the kind, to open a file in aside.
    fn fresh(app: &Self::App) -> Self::App;
    /// Goes up whenever the app's document or selection may have changed.
    fn rev(app: &Self::App) -> u64;
    /// Which of the app's documents is in front.
    fn which(_: &Self::App) -> u64 {
        1
    }
    /// Whether the app still has document `n` open.
    fn has(_: &Self::App, _n: u64) -> bool {
        true
    }
    /// All of the document is in the file.
    fn saved(_: &mut Self::App) {}
    /// It has something its person did not save, as the app sees it.
    fn dirty(_: &Self::App) -> bool {
        false
    }
    /// The open document is the file `name`: that is what saving it in the app writes.
    fn named(_: &mut Self::App, _name: &str) {}
    /// Osada is gone from under the open document: it is one of this computer's now, not in a file
    /// yet.
    fn lost(_: &mut Self::App) {}
    /// Who works in the app, as comments and tracked changes are signed.
    fn author(_: &mut Self::App, _name: &str) {}
    /// The document may be changed, or not (now): the app itself refuses where it can.
    fn allow(_may: bool) {}
    /// Opens a file in the app.
    fn open(app: &mut Self::App, name: &str, file: &[u8]) -> Result<(), String>;
    /// The open document as a file of `name`'s kind; `stamp`: as a save (who and when in it).
    fn save(app: &mut Self::App, name: &str) -> Result<Vec<u8>, String>;
    /// Before anything of the person's in this frame: new things get ids of this client's own.
    fn begin(sh: &Shared, app: &mut Self::App);

    /// `app` has another version of the document `was` has, read from another file: what is the same
    /// in both gets the names it has there, where files don't keep names.
    fn align(_was: &Self::App, _app: &mut Self::App) {}
    /// A copy of the open document in an app of its own, where `align` changes more than what it
    /// says of how it came to be (none: it does not).
    fn twin(_app: &Self::App) -> Option<Self::App> {
        None
    }
    /// The app's document written into an empty room.
    fn seed(sh: &Shared, app: &Self::App) -> LoroResult<Self>;
    /// The room's document put into the app, which has the file it began with open.
    fn attach(sh: &Shared, app: &mut Self::App) -> Self;
    /// What the person changed, written into the room's. False: nothing.
    fn out(&mut self, sh: &Shared, app: &Self::App) -> LoroResult<bool>;
    /// The app's document is as this last had it.
    fn same(&self, app: &Self::App) -> bool;
    /// The room's changes put into the app. `held`: where the person was; none after an undo, which
    /// goes to what it changed.
    fn take(&mut self, sh: &Shared, ch: &Changes, app: &mut Self::App, held: Option<Self::Held>);

    /// Right after `out`: what it needs in the room that is of no undo step. Whether there was any.
    fn besides(&self, _: &Shared) -> LoroResult<bool> {
        Ok(false)
    }

    /// Something is in the document twice (two people put it back at once), so what is done to one
    /// is done to the other: the app is given it again after each change.
    fn twice(&self) -> bool {
        false
    }

    /// Comments that were made elsewhere, put into the document as theirs who made them.
    fn comments(_: &mut Self::App, _: &[Op]) -> Vec<Done> {
        Vec::new()
    }

    /// The app's count of its undo steps, and the undos and redos since the last call (steps.rs).
    fn mark(app: &Self::App) -> u64;
    fn steps(app: &mut Self::App) -> Vec<(bool, u64)>;

    fn hold(&self, sh: &Shared, app: &Self::App) -> Self::Held;
    /// Where the person is, for the others (their `Other::at`).
    fn place(&self, sh: &Shared, app: &Self::App) -> Value;
    fn show(&mut self, sh: &Shared, app: &mut Self::App, others: &[Other]);

    /// Pictures the room does not have yet, by hash.
    fn uploads(&mut self) -> Vec<(String, Arc<Vec<u8>>)>;
    /// One it has (the room may ask again).
    fn bytes(&self, hash: &str) -> Option<Arc<Vec<u8>>>;
    /// Pictures to get from it.
    fn wanted(&self) -> Vec<String>;
    fn blob(&mut self, sh: &Shared, hash: &str, bytes: Vec<u8>, app: &mut Self::App) -> bool;
}

pub struct Live<M: Model> {
    pub sh: Shared,
    pub model: M,
    steps: Steps,
    seeded: VersionVector,
}

/// A random-looking number nobody else has: Loro's id of this client in this session.
pub type Peer = u64;

impl<M: Model> Live<M> {
    /// The first in the room: the document is the file the app has open. With the snapshot that is
    /// the room's beginning.
    pub fn seed(slot: u32, peer: Peer, app: &mut M::App) -> LoroResult<(Live<M>, Vec<u8>)> {
        let mut sh = Shared::new(slot, peer)?;
        M::begin(&sh, app);
        let model = M::seed(&sh, app)?;
        let snap = sh.snapshot()?;
        sh.all_sent();
        M::steps(app);
        Ok((Live { steps: Steps::new(M::mark(app)), seeded: sh.vv(), sh, model }, snap))
    }

    /// Into a room that is: the app has its first file open, `log` is what came since.
    pub fn attach(slot: u32, peer: Peer, app: &mut M::App, log: &[Vec<u8>]) -> LoroResult<Live<M>> {
        let mut sh = Shared::new(slot, peer)?;
        for (i, u) in log.iter().enumerate() {
            match sh.import(u) {
                // the beginning has to be there; one after it that fits for nobody is no change
                Err(e) if i == 0 => return Err(e),
                Err(e) => log::warn!("osada: an update is left out: {e}"),
                Ok(()) => {}
            }
        }
        sh.changes();
        M::begin(&sh, app);
        let model = M::attach(&sh, app);
        M::steps(app);
        Ok(Live { steps: Steps::new(M::mark(app)), seeded: Default::default(), sh, model })
    }

    /// Takes over what the person did since the last call (every frame). True: it changed the document.
    pub fn local(&mut self, app: &mut M::App) -> LoroResult<bool> {
        let events = M::steps(app);
        let mut did = false;
        if self.steps.follow(&mut self.sh, &events) {
            let ch = self.sh.changes();
            did = !ch.is_empty();
            self.model.take(&self.sh, &ch, app, None);
        }
        self.steps.local(&mut self.sh, M::mark(app));
        if self.model.out(&self.sh, app)? {
            did = true;
            if self.steps.aside() {
                self.sh.commit_seed();
            } else {
                self.sh.commit();
            }
            if self.model.besides(&self.sh)? {
                self.sh.commit_seed();
            }
            if self.model.twice() {
                let held = self.model.hold(&self.sh, app);
                self.model.take(&self.sh, &Changes::default(), app, Some(held));
            }
        }
        M::begin(&self.sh, app);
        Ok(did)
    }

    /// `f` changes the app's document, which is nothing the person did: no step of theirs to undo.
    pub fn aside<T>(&mut self, app: &mut M::App, f: impl FnOnce(&mut M::App) -> T) -> LoroResult<T> {
        self.local(app)?;
        let r = f(app);
        if self.model.out(&self.sh, app)? {
            self.sh.commit_seed();
            if self.model.besides(&self.sh)? {
                self.sh.commit_seed();
            }
        }
        M::begin(&self.sh, app);
        Ok(r)
    }

    /// Takes others' updates in. Err: one is missing in between. `whole`: this is all there is, and
    /// one that does not fit then is left out, as it is by everybody.
    pub fn hear<'a>(&mut self, app: &mut M::App, updates: impl IntoIterator<Item = &'a [u8]>, whole: bool) -> LoroResult<()> {
        self.local(app)?;
        let held = self.model.hold(&self.sh, app);
        let mut r = Ok(());
        for u in updates {
            r = self.sh.import(u);
            if whole {
                if let Err(e) = std::mem::replace(&mut r, Ok(())) {
                    log::warn!("osada: an update is left out: {e}");
                }
            }
            if r.is_err() {
                break;
            }
        }
        let ch = self.sh.changes();
        if !ch.is_empty() {
            self.model.take(&self.sh, &ch, app, Some(held));
        }
        r
    }

    /// The document may not be changed (now): the app gets it as it was.
    pub fn put_back(&mut self, app: &mut M::App) {
        M::steps(app);
        if !self.model.same(app) {
            let held = self.model.hold(&self.sh, app);
            self.model.take(&self.sh, &Changes::default(), app, Some(held));
        }
        self.steps = Steps::new(M::mark(app));
    }

    /// The app has another document, whose difference to the room's is the person's doing.
    pub fn follow(&mut self, app: &mut M::App) -> LoroResult<()> {
        M::steps(app);
        self.model.out(&self.sh, app)?;
        self.model.besides(&self.sh)?;
        self.sh.commit_seed();
        M::begin(&self.sh, app);
        self.steps = Steps::new(M::mark(app));
        Ok(())
    }

    /// What the document's beginning is (right after `seed`, whatever was put on top since).
    pub fn seeded_vv(&self) -> VersionVector {
        self.seeded.clone()
    }

    /// The person's changes for the room, when there are any.
    pub fn outgoing(&mut self) -> Option<Vec<u8>> {
        self.sh.outgoing()
    }

    /// Another version of the file takes its place in the document: what it changed against the
    /// version of `since`, as an update to go next to everything done since (none: nothing).
    /// `theirs` and `then` are apps of their own: one with that file open, one with the document's
    /// first file.
    pub fn difference(&self, since: &Frontiers, then: &mut M::App, theirs: &mut M::App, peer: Peer) -> LoroResult<Option<Vec<u8>>> {
        let mut old = self.sh.as_of(since, self.sh.slot, peer)?;
        // ids it makes: a name of their own, below any slot's
        old.slot = 0;
        let mut model = M::attach(&old, then);
        old.all_sent();
        M::align(then, theirs);
        model.out(&old, theirs)?;
        model.besides(&old)?;
        Ok(old.outgoing())
    }
}
