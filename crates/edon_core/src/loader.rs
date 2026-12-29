use std::fmt;
use std::fs;

use url::Url;

/// The contents of a module or other local resource.
#[derive(Debug)]
pub struct Source {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
}

#[derive(Clone, Debug)]
pub struct LoadError(pub(crate) String);

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LoadError {}

pub(crate) fn load(url: &Url) -> Result<Source, LoadError> {
    let path = url
        .to_file_path()
        .map_err(|()| LoadError(format!("not a local file URL: {url}")))?;
    let content_type = match path.extension().and_then(|e| e.to_str()) {
        Some("js" | "mjs") => "text/javascript",
        Some("json") => "application/json",
        Some("wasm") => "application/wasm",
        Some("ts" | "mts" | "tsx" | "jsx") => {
            return Err(LoadError(format!(
                "TypeScript and JSX are not supported yet: {}",
                path.display()
            )));
        }
        _ => "text/plain",
    };
    let bytes = fs::read(&path)
        .map_err(|error| LoadError(format!("cannot load {}: {error}", path.display())))?;
    Ok(Source {
        bytes,
        content_type,
    })
}
