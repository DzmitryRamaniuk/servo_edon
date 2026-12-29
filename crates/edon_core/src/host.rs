use std::cell::{Cell, RefCell};

use serde_json::{Value, json};
use url::Url;

use crate::loader::{self, LoadError, Source};
use crate::ops::{self, OpError};
use crate::pool::Pool;

/// Receives the JSON result of an asynchronous op. Called on any thread.
pub type Completer = Box<dyn FnOnce(String) + Send>;

/// What the engine must do after [`Host::call`].
#[derive(Debug, PartialEq)]
pub enum OpReply {
    /// Return this JSON to the script.
    Json(String),
    /// Stop: the program is over and no more of its code may run.
    Exit(i32),
}

/// The system side of one running program.
pub struct Host {
    main_module: Url,
    args: Vec<String>,
    pool: Pool,
    /// Number of loads so far, and its value at the previous idle check.
    loads: Cell<u64>,
    loads_at_last_idle: Cell<u64>,
    load_errors: RefCell<Vec<LoadError>>,
}

impl Host {
    pub fn new(main_module: Url, args: Vec<String>) -> Self {
        Self {
            main_module,
            args,
            pool: Pool::new(),
            loads: Cell::new(0),
            loads_at_last_idle: Cell::new(0),
            load_errors: RefCell::default(),
        }
    }

    /// Load a module or other resource from a `file:` URL.
    pub fn load(&self, url: &Url) -> Result<Source, LoadError> {
        self.loads.set(self.loads.get() + 1);
        loader::load(url).inspect_err(|error| self.load_errors.borrow_mut().push(error.clone()))
    }

    /// Handle a `host.call` from the prelude.
    ///
    /// Requests are `{ op, args, id? }`. With an `id` the op is asynchronous:
    /// the reply is immediate and `complete` later receives `{ id, ok | err }`.
    /// Without one the reply is `{ ok | err }` and `complete` is dropped.
    pub fn call(&self, request: &str, complete: Completer) -> OpReply {
        let Ok(mut request) = serde_json::from_str::<Value>(request) else {
            return reply(Err(OpError::type_error("malformed op request")));
        };
        let args = request["args"].take();
        let op = request["op"].as_str().unwrap_or_default();

        if let Some(id) = request["id"].as_u64() {
            let op = op.to_owned();
            self.pool.spawn(move || {
                let mut result = to_json(ops::run_async(&op, &args));
                result["id"] = id.into();
                complete(result.to_string());
            });
            return reply(Ok(Value::Null));
        }

        match op {
            "bootstrap" => reply(Ok(json!({
                "main": self.main_module.as_str(),
                "args": self.args,
                "version": crate::VERSION,
            }))),
            "exit" => OpReply::Exit(exit_code(&args)),
            "idle" => {
                // Dynamic imports are invisible to the prelude, so a program is
                // only idle once no module was loaded between two checks.
                let loads = self.loads.get();
                if self.loads_at_last_idle.replace(loads) == loads {
                    OpReply::Exit(exit_code(&args))
                } else {
                    reply(Ok(Value::Null))
                }
            }
            "fatal" => {
                eprintln!("error: {}", args["text"].as_str().unwrap_or_default());
                for error in self.load_errors.borrow().iter() {
                    eprintln!("note: {error}");
                }
                OpReply::Exit(1)
            }
            _ => reply(ops::run_sync(op, &args)),
        }
    }
}

/// Exit codes are truncated to a byte, as the OS does.
fn exit_code(args: &Value) -> i32 {
    (args["code"].as_i64().unwrap_or(0) & 0xff) as i32
}

fn to_json(result: Result<Value, OpError>) -> Value {
    match result {
        Ok(value) => json!({ "ok": value }),
        Err(error) => json!({ "err": { "name": error.name, "message": error.message } }),
    }
}

fn reply(result: Result<Value, OpError>) -> OpReply {
    OpReply::Json(to_json(result).to_string())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    fn host() -> Host {
        Host::new(Url::parse("file:///main.js").unwrap(), vec!["a".into()])
    }

    fn call(host: &Host, request: Value) -> OpReply {
        host.call(&request.to_string(), Box::new(|_| {}))
    }

    #[test]
    fn unknown_op_is_an_error() {
        let OpReply::Json(json) = call(&host(), json!({ "op": "nope" })) else {
            panic!("expected JSON");
        };
        assert!(json.contains("unknown op: nope"), "{json}");
    }

    #[test]
    fn async_ops_complete_with_their_id() {
        let (sender, receiver) = channel();
        let request = json!({
            "op": "readTextFile", "id": 7, "args": { "path": "/definitely/missing" }
        });
        host().call(
            &request.to_string(),
            Box::new(move |json| sender.send(json).unwrap()),
        );
        let result: Value = serde_json::from_str(&receiver.recv().unwrap()).unwrap();
        assert_eq!(result["id"], 7);
        assert_eq!(result["err"]["name"], "NotFound");
    }

    #[test]
    fn idle_waits_for_module_loads_to_settle() {
        let host = host();
        let _ = host.load(&Url::parse("file:///definitely/missing.js").unwrap());
        let idle = json!({ "op": "idle", "args": { "code": 3 } });
        assert!(matches!(call(&host, idle.clone()), OpReply::Json(_)));
        assert_eq!(call(&host, idle), OpReply::Exit(3));
    }
}
