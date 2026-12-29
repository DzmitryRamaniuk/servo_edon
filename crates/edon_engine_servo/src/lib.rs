//! Runs edon programs inside a page of a headless Servo.
//!
//! Servo offers embedders no way to add native functions to a page, so the
//! prelude's `host.call` is built on `window.prompt()`: it blocks the script,
//! hands a string to the embedder and returns the string it answers with.
//! Results of asynchronous ops come back through `evaluate_javascript`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};

use dpi::PhysicalSize;
use edon_core::{Engine, EngineError, Host, OpReply, PRELUDE};
use http::header::{CONTENT_TYPE, HeaderMap, HeaderValue};
use servo::{
    EmbedderControl, EventLoopWaker, Preferences, RenderingContext, ServoBuilder, SimpleDialog,
    SoftwareRenderingContext, WebResourceLoad, WebResourceResponse, WebView, WebViewBuilder,
    WebViewDelegate,
};
use url::Url;

/// The page hosting the program. The prelude hides stack frames from this URL.
const HOST_PAGE: &str = "file:///edon:prelude";

pub struct ServoEngine;

/// What can wake up the main thread.
enum Event {
    /// Servo has messages to process.
    Servo,
    /// An asynchronous op finished with this JSON result.
    OpCompleted(String),
}

impl Engine for ServoEngine {
    fn run(self: Box<Self>, host: Host) -> Result<i32, EngineError> {
        // Servo wants something to draw on, even though nothing is ever shown.
        let rendering_context = SoftwareRenderingContext::new(PhysicalSize::new(1, 1))
            .map_err(|error| EngineError(format!("cannot create a surface: {error:?}")))?;
        let rendering_context = Rc::new(rendering_context);
        rendering_context
            .make_current()
            .map_err(|error| EngineError(format!("cannot use the surface: {error:?}")))?;

        let (events, incoming) = channel();
        let servo = ServoBuilder::default()
            .preferences(Preferences::default())
            .event_loop_waker(Box::new(Waker(events.clone())))
            .build();
        let page = Rc::new(Page {
            host,
            events,
            outcome: RefCell::default(),
            blocked_call: RefCell::default(),
            started: Cell::new(false),
        });
        let webview = WebViewBuilder::new(&servo, rendering_context)
            .delegate(page.clone())
            .url(Url::parse(HOST_PAGE).expect("valid URL"))
            .build();

        run_event_loop(&servo, &webview, &page, &incoming)
    }
}

fn run_event_loop(
    servo: &servo::Servo,
    webview: &WebView,
    page: &Page,
    incoming: &Receiver<Event>,
) -> Result<i32, EngineError> {
    loop {
        servo.spin_event_loop();
        if let Some(outcome) = page.outcome.take() {
            return outcome;
        }
        // Sleep until something happens, then handle everything that did.
        let first = incoming.recv().expect("the page holds a sender");
        for event in std::iter::once(first).chain(incoming.try_iter()) {
            if let Event::OpCompleted(json) = event {
                // JSON is valid JavaScript, so it needs no further escaping.
                webview.evaluate_javascript(format!("__edonComplete({json})"), |_| {});
            }
        }
    }
}

#[derive(Clone)]
struct Waker(Sender<Event>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        // Fails only once the program is over.
        let _ = self.0.send(Event::Servo);
    }
}

struct Page {
    host: Host,
    events: Sender<Event>,
    /// Set when the program is over.
    outcome: RefCell<Option<Result<i32, EngineError>>>,
    /// The call that ended the program. It is never answered, so that no more
    /// of the program runs.
    blocked_call: RefCell<Option<SimpleDialog>>,
    started: Cell<bool>,
}

impl Page {
    fn finish(&self, outcome: Result<i32, EngineError>) {
        self.outcome.borrow_mut().get_or_insert(outcome);
    }

    fn html() -> String {
        // `prompt` and friends are removed: they are the engine's channel to
        // the host, not something for programs to use.
        format!(
            r#"<!DOCTYPE html><meta charset="utf-8"><script>{{
const nativePrompt = window.prompt.bind(window);
for (const name of ["alert", "confirm", "prompt"]) {{
  delete window[name];
  delete Window.prototype[name];
}}
const runtime = ({prelude}
)({{ call: (request) => nativePrompt(request) }});
Object.defineProperty(window, "__edonComplete", {{ value: runtime.complete }});
runtime.start();
}}</script>"#,
            // The leading comments and trailing newline are fine inside parentheses.
            prelude = PRELUDE
        )
    }
}

impl WebViewDelegate for Page {
    fn show_embedder_control(&self, _: WebView, control: EmbedderControl) {
        let EmbedderControl::SimpleDialog(SimpleDialog::Prompt(mut call)) = control else {
            return;
        };
        let events = self.events.clone();
        let complete = Box::new(move |json| {
            let _ = events.send(Event::OpCompleted(json));
        });
        match self.host.call(call.message(), complete) {
            OpReply::Json(json) => {
                call.set_current_value(&json);
                call.confirm();
            }
            OpReply::Exit(code) => {
                *self.blocked_call.borrow_mut() = Some(SimpleDialog::Prompt(call));
                self.finish(Ok(code));
            }
        }
    }

    fn load_web_resource(&self, _: WebView, load: WebResourceLoad) {
        let url = load.request().url.clone().into_url();
        if url.scheme() != "file" {
            return; // Let Servo handle it.
        }

        let (bytes, content_type) = if url.as_str() == HOST_PAGE {
            if self.started.replace(true) {
                self.finish(Err(EngineError("the program reloaded its page".into())));
            }
            (Self::html().into_bytes(), "text/html")
        } else {
            match self.host.load(&url) {
                Ok(source) => (source.bytes, source.content_type),
                Err(_) => {
                    // The host remembers the error and reports it if it is fatal.
                    load.intercept(WebResourceResponse::new(url)).cancel();
                    return;
                }
            }
        };

        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
        let mut response = load.intercept(WebResourceResponse::new(url).headers(headers));
        // Servo never finishes a response without any body data.
        response.send_body_data(if bytes.is_empty() {
            b"\n".to_vec()
        } else {
            bytes
        });
        response.finish();
    }

    fn notify_crashed(&self, _: WebView, reason: String, _: Option<String>) {
        self.finish(Err(EngineError(format!("Servo crashed: {reason}"))));
    }
}
