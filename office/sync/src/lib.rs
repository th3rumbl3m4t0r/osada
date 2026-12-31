//! osada's live editing of documents (the sync core). An office app's model is kept twice: as the
//! app has it, and as a Loro document (a CRDT) that everyone in the file's room shares. What the
//! person does is found as the difference of the app's model before and after, written into Loro as
//! small operations, and sent; what others send is merged by Loro and read back into the app's
//! model. osada itself only passes the updates on and keeps them (src/osada1/rooms.rs).

pub mod comments;
pub mod live;
pub mod node;
pub mod rich;
pub mod room;
pub mod rows;
pub mod shared;
pub mod steps;
pub mod value;

pub use loro;
