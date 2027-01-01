//! Wire codec: bounded framing, a value tokenizer, typed responses, command
//! argument encoding, UID sets, modified UTF-7, and new-folder name validation.

pub(crate) mod command;
pub(crate) mod framer;
pub mod mutf7;
pub mod names;
pub(crate) mod response;
pub(crate) mod uidset;
pub(crate) mod value;
