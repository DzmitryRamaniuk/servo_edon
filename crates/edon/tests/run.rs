//! End-to-end tests. They check behaviour only through the command line, so
//! they apply unchanged to any engine.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};
use std::{env, fs, process};

struct Output {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// Write `files` to a fresh directory and run the first one there.
fn run(test: &str, files: &[(&str, &str)], args: &[&str]) -> (Output, PathBuf) {
    let dir = env::temp_dir().join(format!("edon-test-{}-{test}", process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    for (name, contents) in files {
        fs::write(dir.join(name), contents).unwrap();
    }

    let mut child = Command::new(env!("CARGO_BIN_EXE_edon"))
        .arg("run")
        .arg(files[0].0)
        .args(args)
        .current_dir(&dir)
        .env("EDON_TEST", "from env")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A program that never becomes idle must fail its test, not hang it.
    let deadline = Instant::now() + Duration::from_secs(60);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            child.kill().unwrap();
            break;
        }
        sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().unwrap();
    let output = Output {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    };
    (output, dir)
}

fn assert_prints(test: &str, files: &[(&str, &str)], expected: &str) {
    let (output, _) = run(test, files, &[]);
    assert_eq!(output.stdout, expected, "stderr: {}", output.stderr);
    assert_eq!(output.code, Some(0), "stderr: {}", output.stderr);
}

#[test]
fn modules() {
    assert_prints(
        "modules",
        &[
            (
                "main.js",
                r#"import { name } from "./dep.mjs";
                   import data from "./data.json" with { type: "json" };
                   import "./empty.js";
                   const late = await import("./late.js");
                   console.log(name, data.n, late.default);
                   console.log(import.meta.url === Edon.mainModule, import.meta.url.startsWith("file:///"));"#,
            ),
            ("dep.mjs", "export const name = 'dep';"),
            ("data.json", r#"{ "n": 42 }"#),
            ("empty.js", ""),
            ("late.js", "export default 'late';"),
        ],
        "dep 42 late\ntrue true\n",
    );
}

#[test]
fn event_loop_order() {
    assert_prints(
        "order",
        &[(
            "main.js",
            r#"setTimeout(() => console.log("timeout"), 0);
               setTimeout((a, b) => console.log(a, b), 30, "late", "args");
               queueMicrotask(() => console.log("microtask"));
               const cancelled = setTimeout(() => console.log("never"), 5);
               clearTimeout(cancelled);
               let n = 0;
               const id = setInterval(() => { if (++n === 3) { clearInterval(id); console.log("ticks", n); } }, 1);
               console.log("sync");"#,
        )],
        "sync\nmicrotask\ntimeout\nticks 3\nlate args\n",
    );
}

#[test]
fn work_that_is_not_awaited_still_finishes() {
    assert_prints(
        "unawaited",
        &[
            (
                "main.js",
                r#"import("./late.js");
                   async function main() {
                     await Edon.writeTextFile("out.txt", "héllo");
                     console.log(await Edon.readTextFile(new URL("out.txt", import.meta.url)));
                   }
                   main();"#,
            ),
            ("late.js", r#"setTimeout(() => console.log("late"), 200);"#),
        ],
        "héllo\nlate\n",
    );
}

#[test]
fn files() {
    let (output, dir) = run(
        "files",
        &[(
            "main.js",
            r#"await Edon.writeTextFile("a.txt", "line\n</script>\u2028\"end\"");
               console.log((await Edon.readTextFile("a.txt")).length);
               try { await Edon.readTextFile("missing"); }
               catch (e) { console.log(e instanceof Edon.errors.NotFound, e.name); }
               try { await Edon.readTextFile(1); }
               catch (e) { console.log(e instanceof TypeError); }"#,
        )],
        &[],
    );
    assert_eq!(
        output.stdout, "20\ntrue NotFound\ntrue\n",
        "{}",
        output.stderr
    );
    assert_eq!(
        fs::read_to_string(dir.join("a.txt")).unwrap(),
        "line\n</script>\u{2028}\"end\""
    );
}

#[test]
fn process_information() {
    let (output, _) = run(
        "process",
        &[(
            "main.js",
            r#"console.log(Edon.args, Edon.env.get("EDON_TEST"), Edon.env.get("EDON_NOPE"));"#,
        )],
        &["--flag", "x"],
    );
    assert_eq!(
        output.stdout, "[ \"--flag\", \"x\" ] from env undefined\n",
        "{}",
        output.stderr
    );
}

#[test]
fn console_formatting() {
    assert_prints(
        "console",
        &[(
            "main.js",
            r#"const o = { a: 1, "b-c": [1, "x"] }; o.self = o;
               console.log("%s is %d", "x", 4.5, o);
               console.log(new Map([["k", new Set([1])]]), new Uint8Array(2), null, -0, 1n);
               class Point { x = 1 } console.log(new Point(), Point, () => {});"#,
        )],
        "x is 4 { a: 1, \"b-c\": [ 1, \"x\" ], self: [Circular] }\n\
         Map(1) { \"k\" => Set(1) { 1 } } Uint8Array(2) [ 0, 0 ] null -0 1n\n\
         Point { x: 1 } [class: Point] [Function (anonymous)]\n",
    );
}

#[test]
fn exit_stops_immediately() {
    let (output, _) = run(
        "exit",
        &[(
            "main.js",
            r#"console.log("before"); Edon.exit(7); console.log("after");"#,
        )],
        &[],
    );
    assert_eq!((output.code, output.stdout.as_str()), (Some(7), "before\n"));
}

#[test]
fn exit_code_is_used_at_the_end() {
    let (output, _) = run("exit-code", &[("main.js", "Edon.exitCode = 3;")], &[]);
    assert_eq!(output.code, Some(3), "{}", output.stderr);
}

#[test]
fn uncaught_errors() {
    for (test, source, message) in [
        (
            "throw",
            "throw new TypeError('boom');",
            "Uncaught TypeError: boom",
        ),
        ("syntax", "let = ;", "Uncaught SyntaxError"),
        ("import", "import './nope.js';", "nope.js"),
        (
            "ts",
            "import './a.ts';",
            "TypeScript and JSX are not supported yet",
        ),
        (
            "timer",
            "setTimeout(() => { throw new Error('later'); }, 1); setInterval(() => {}, 1);",
            "Uncaught Error: later",
        ),
        (
            "rejection",
            "Promise.reject(new Error('no')); setInterval(() => {}, 1);",
            "Uncaught (in promise) Error: no",
        ),
    ] {
        let (output, _) = run(test, &[("main.js", source)], &[]);
        assert_eq!(output.code, Some(1), "{test}: {}", output.stderr);
        assert!(output.stderr.contains(message), "{test}: {}", output.stderr);
    }
}

#[test]
fn missing_file() {
    let output = Command::new(env!("CARGO_BIN_EXE_edon"))
        .args(["run", "/definitely/missing.js"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot run"));
}
