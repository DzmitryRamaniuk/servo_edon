use std::io::{self, Write};
use std::path::PathBuf;
use std::{env, fs};

use serde_json::{Value, json};
use url::Url;

/// An op failure, thrown in JavaScript as `Edon.errors[name]` or, for other
/// names, as the global error class of that name.
#[derive(Debug)]
pub(crate) struct OpError {
    pub(crate) name: &'static str,
    pub(crate) message: String,
}

impl OpError {
    pub(crate) fn type_error(message: impl Into<String>) -> Self {
        Self {
            name: "TypeError",
            message: message.into(),
        }
    }

    fn io(error: io::Error, action: &str) -> Self {
        let name = match error.kind() {
            io::ErrorKind::NotFound => "NotFound",
            io::ErrorKind::PermissionDenied => "PermissionDenied",
            io::ErrorKind::AlreadyExists => "AlreadyExists",
            _ => "Error",
        };
        Self {
            name,
            message: format!("{action}: {error}"),
        }
    }
}

type OpResult = Result<Value, OpError>;

pub(crate) fn run_sync(op: &str, args: &Value) -> OpResult {
    match op {
        "print" => {
            let text = string(args, "text")?;
            // Like other runtimes, keep going when the reader has gone away.
            let _ = if args["stderr"] == true {
                writeln!(io::stderr(), "{text}")
            } else {
                writeln!(io::stdout(), "{text}")
            };
            Ok(Value::Null)
        }
        "cwd" => env::current_dir()
            .map(|dir| json!(dir.to_string_lossy()))
            .map_err(|error| OpError::io(error, "cwd")),
        "env" => Ok(env::var_os(string(args, "name")?)
            .map_or(Value::Null, |value| json!(value.to_string_lossy()))),
        _ => Err(OpError::type_error(format!("unknown op: {op}"))),
    }
}

/// Ops that may block. These run on the thread pool.
pub(crate) fn run_async(op: &str, args: &Value) -> OpResult {
    match op {
        "readTextFile" => {
            let path = path(args)?;
            fs::read(&path)
                .map(|bytes| json!(String::from_utf8_lossy(&bytes)))
                .map_err(|error| OpError::io(error, &format!("open '{}'", path.display())))
        }
        "writeTextFile" => {
            let path = path(args)?;
            fs::write(&path, string(args, "text")?)
                .map(|()| Value::Null)
                .map_err(|error| OpError::io(error, &format!("write '{}'", path.display())))
        }
        _ => Err(OpError::type_error(format!("unknown op: {op}"))),
    }
}

fn string<'a>(args: &'a Value, name: &str) -> Result<&'a str, OpError> {
    args[name]
        .as_str()
        .ok_or_else(|| OpError::type_error(format!("{name} must be a string")))
}

/// The file named by `path`, or by the `file:` URL in `url`.
fn path(args: &Value) -> Result<PathBuf, OpError> {
    match args["url"].as_str() {
        Some(url) => Url::parse(url)
            .ok()
            .and_then(|url| url.to_file_path().ok())
            .ok_or_else(|| OpError::type_error(format!("not a file URL: {url}"))),
        None => string(args, "path").map(PathBuf::from),
    }
}
