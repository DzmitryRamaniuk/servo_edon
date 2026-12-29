//! Everything in edon that does not depend on a particular JavaScript engine.
//!
//! An engine needs only three things to run edon programs:
//!
//! 1. evaluate [`PRELUDE`] with a `host.call(json) -> json` function, and pass
//!    each call to [`Host::call`];
//! 2. hand the JSON given to an op's [`Completer`] to the prelude's `complete`
//!    function, on the JavaScript thread;
//! 3. resolve `file:` module requests with [`Host::load`].

mod engine;
mod host;
mod loader;
mod ops;
mod pool;

pub use engine::{Engine, EngineError};
pub use host::{Completer, Host, OpReply};
pub use loader::{LoadError, Source};

/// JavaScript that builds the `Edon` namespace, console and timers on top of
/// `host.call`. It is a function expression: `(host) => ({ start, complete })`.
pub const PRELUDE: &str = include_str!("prelude.js");

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
