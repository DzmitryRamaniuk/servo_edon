use std::fmt;

use crate::Host;

/// A JavaScript engine able to run one edon program.
pub trait Engine {
    /// Run the program described by `host` until it exits, returning its exit
    /// code. Must be called on the main thread.
    fn run(self: Box<Self>, host: Host) -> Result<i32, EngineError>;
}

/// The engine itself failed, as opposed to the program it was running.
#[derive(Debug)]
pub struct EngineError(pub String);

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EngineError {}
