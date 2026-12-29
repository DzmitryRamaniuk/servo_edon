// Builds edon's JavaScript environment. This file must not rely on anything
// engine-specific: all it gets is `host.call(json) -> json`.
(host) => {
  "use strict";

  const { parse, stringify } = JSON;
  const nativeSetTimeout = globalThis.setTimeout.bind(globalThis);

  const define = (target, properties) => {
    for (const [name, value] of Object.entries(properties)) {
      Object.defineProperty(target, name, {
        value,
        writable: true,
        configurable: true,
        enumerable: false,
      });
    }
  };

  // --- Ops ---------------------------------------------------------------

  const errors = {};
  for (const name of ["NotFound", "PermissionDenied", "AlreadyExists"]) {
    errors[name] = { [name]: class extends Error {} }[name];
    define(errors[name].prototype, { name });
  }

  const unwrap = ({ ok, err }) => {
    if (!err) return ok;
    const ErrorClass = errors[err.name] ?? (err.name === "TypeError" ? TypeError : Error);
    throw new ErrorClass(err.message);
  };

  const callSync = (op, args = {}) => unwrap(parse(host.call(stringify({ op, args }))));

  let nextId = 1;
  const inFlight = new Map();

  const callAsync = (op, args) =>
    track(
      new Promise((resolve, reject) => {
        const id = nextId++;
        inFlight.set(id, { resolve, reject });
        host.call(stringify({ op, args, id }));
      }),
    );

  const complete = (result) => {
    const { resolve, reject } = inFlight.get(result.id);
    inFlight.delete(result.id);
    try {
      resolve(unwrap(result));
    } catch (error) {
      reject(error);
    }
  };

  // --- Lifetime ----------------------------------------------------------
  // The program ends once its main module has run and nothing is pending.

  let pending = 0;
  let mainDone = false;
  let idleCheckScheduled = false;
  let exitCode = 0;

  const scheduleIdleCheck = (delay = 0) => {
    if (!mainDone || pending > 0 || idleCheckScheduled) return;
    idleCheckScheduled = true;
    nativeSetTimeout(() => {
      idleCheckScheduled = false;
      if (pending > 0) return;
      callSync("idle", { code: exitCode }); // Does not return if really idle.
      scheduleIdleCheck(10);
    }, delay);
  };

  const release = () => {
    pending--;
    scheduleIdleCheck();
  };

  function track(promise) {
    pending++;
    promise.then(release, release);
    return promise;
  }

  // Keep the program alive while promises returned by these methods settle.
  const trackMethods = (target, names) => {
    for (const name of names) {
      const method = target?.[name];
      if (typeof method !== "function") continue;
      define(target, {
        [name]: {
          [name](...args) {
            return track(Reflect.apply(method, this, args));
          },
        }[name],
      });
    }
  };

  const bodyMethods = ["arrayBuffer", "blob", "bytes", "formData", "json", "text"];
  trackMethods(globalThis, ["fetch"]);
  trackMethods(globalThis.Response?.prototype, bodyMethods);
  trackMethods(globalThis.Request?.prototype, bodyMethods);
  trackMethods(globalThis.Blob?.prototype, ["arrayBuffer", "bytes", "text"]);

  const timers = new Set();
  const settleTimer = (id) => {
    if (timers.delete(id)) release();
  };
  const timerFunctions = (setName, clearName, repeats) => {
    const nativeSet = globalThis[setName].bind(globalThis);
    const nativeClear = globalThis[clearName].bind(globalThis);
    define(globalThis, {
      [setName]: {
        [setName](callback, delay = 0, ...args) {
          if (typeof callback !== "function") {
            throw new TypeError(`${setName}: callback must be a function`);
          }
          const id = nativeSet(() => {
            try {
              Reflect.apply(callback, globalThis, args);
            } finally {
              if (!repeats) settleTimer(id);
            }
          }, delay);
          timers.add(id);
          pending++;
          return id;
        },
      }[setName],
      [clearName]: {
        [clearName](id) {
          nativeClear(id);
          settleTimer(id);
        },
      }[clearName],
    });
  };
  timerFunctions("setTimeout", "clearTimeout", false);
  timerFunctions("setInterval", "clearInterval", true);

  // --- Inspecting values -------------------------------------------------

  const isIdentifier = (key) => /^[A-Za-z_$][\w$]*$/.test(key);

  const formatError = (error) => {
    const title = `${error.name}: ${error.message}`;
    // SpiderMonkey stacks are `function@url:line:column` lines, without a title.
    let frames = String(error.stack ?? "")
      .split("\n")
      .filter((line) => line && !line.includes("edon:prelude"))
      .map((line) => {
        const at = line.indexOf("@");
        const name = line.slice(0, at);
        const place = line.slice(at + 1);
        return `\n    at ${name ? `${name} (${place})` : place}`;
      });
    if (error instanceof SyntaxError && error.fileName) {
      frames = [`\n    at ${error.fileName}:${error.lineNumber}:${error.columnNumber}`];
    }
    const cause = error.cause === undefined ? "" : `\nCaused by: ${inspect(error.cause)}`;
    return title + frames.join("") + cause;
  };

  function inspect(value, depth = 0, seen = []) {
    switch (typeof value) {
      case "string":
        return stringify(value);
      case "bigint":
        return `${value}n`;
      case "number":
        return Object.is(value, -0) ? "-0" : String(value);
      case "function": {
        const kind = /^class\b/.test(Function.prototype.toString.call(value)) ? "class" : "Function";
        return `[${kind}${value.name ? `: ${value.name}` : " (anonymous)"}]`;
      }
      case "object":
        break;
      default:
        return String(value);
    }
    if (value === null) return "null";
    if (seen.includes(value)) return "[Circular]";
    if (value instanceof Error) return formatError(value);
    if (value instanceof Date) return isNaN(value) ? "Invalid Date" : value.toISOString();
    if (value instanceof RegExp) return String(value);
    if (value instanceof URL) return `URL { ${stringify(value.href)} }`;

    const prototype = Object.getPrototypeOf(value);
    const constructorName =
      prototype === null ? "[Object: null prototype]" : (prototype.constructor?.name ?? "Object");
    const isList = Array.isArray(value) || (ArrayBuffer.isView(value) && !(value instanceof DataView));
    if (depth > 3) return isList ? "[Array]" : `[${constructorName}]`;

    const next = [...seen, value];
    const show = (item) => inspect(item, depth + 1, next);
    const items = [];
    let prefix = "";

    if (isList) {
      const shown = Math.min(value.length, 100);
      for (let i = 0; i < shown; i++) items.push(i in value ? show(value[i]) : "<empty>");
      if (value.length > shown) items.push(`... ${value.length - shown} more items`);
      if (constructorName !== "Array") prefix = `${constructorName}(${value.length}) `;
    } else {
      if (value instanceof Map) {
        for (const [key, item] of value) items.push(`${show(key)} => ${show(item)}`);
        prefix = `Map(${value.size}) `;
      } else if (value instanceof Set) {
        for (const item of value) items.push(show(item));
        prefix = `Set(${value.size}) `;
      } else if (constructorName !== "Object") {
        prefix = `${constructorName} `;
      }
      for (const key of Reflect.ownKeys(value)) {
        const property = Object.getOwnPropertyDescriptor(value, key);
        if (!property?.enumerable) continue;
        const label =
          typeof key === "symbol" ? `[${String(key)}]` : isIdentifier(key) ? key : stringify(key);
        items.push(`${label}: ${property.get ? "[Getter]" : show(property.value)}`);
      }
    }

    const [open, close] = isList ? ["[", "]"] : ["{", "}"];
    if (items.length === 0) return `${prefix}${open}${close}`;
    const line = `${prefix}${open} ${items.join(", ")} ${close}`;
    if (line.length <= 76 && !line.includes("\n")) return line;
    const indent = "  ".repeat(depth + 1);
    return `${prefix}${open}\n${items.map((item) => `${indent}${item},\n`).join("")}${"  ".repeat(depth)}${close}`;
  }

  const format = (args) => {
    const rest = [...args];
    const parts = [];
    if (typeof rest[0] === "string" && rest.length > 1) {
      const template = rest.shift();
      parts.push(
        template.replace(/%[sdifoOc%]/g, (directive) => {
          if (directive === "%%") return "%";
          if (rest.length === 0) return directive;
          const value = rest.shift();
          switch (directive) {
            case "%s":
              return typeof value === "string" ? value : inspect(value);
            case "%d":
            case "%i":
              return typeof value === "symbol" ? "NaN" : String(Math.trunc(Number(value)));
            case "%f":
              return typeof value === "symbol" ? "NaN" : String(Number(value));
            case "%c":
              return "";
            default:
              return inspect(value);
          }
        }),
      );
    }
    for (const value of rest) parts.push(typeof value === "string" ? value : inspect(value));
    return parts.join(" ");
  };

  // --- Console -----------------------------------------------------------

  let groupIndent = "";
  const printer =
    (stderr) =>
    (...args) => {
      const text = groupIndent + format(args).replaceAll("\n", `\n${groupIndent}`);
      callSync("print", { text, stderr });
    };
  const out = printer(false);
  const err = printer(true);
  const counts = new Map();
  const startTimes = new Map();

  const console = {
    log: out,
    info: out,
    debug: out,
    warn: err,
    error: err,
    dir: (value) => out(inspect(value)),
    table: (value) => out(value),
    trace: (...args) => err(`Trace: ${format(args)}\n${new Error().stack}`),
    assert: (condition, ...args) => {
      if (!condition) err(args.length ? `Assertion failed: ${format(args)}` : "Assertion failed");
    },
    count: (label = "default") => {
      counts.set(label, (counts.get(label) ?? 0) + 1);
      out(`${label}: ${counts.get(label)}`);
    },
    countReset: (label = "default") => void counts.delete(label),
    time: (label = "default") => void startTimes.set(label, performance.now()),
    timeEnd: (label = "default") => {
      if (!startTimes.has(label)) return err(`Timer '${label}' does not exist`);
      out(`${label}: ${(performance.now() - startTimes.get(label)).toFixed(3)}ms`);
      startTimes.delete(label);
    },
    group: (...args) => {
      if (args.length) out(...args);
      groupIndent += "  ";
    },
    groupEnd: () => {
      groupIndent = groupIndent.slice(2);
    },
  };

  // --- Edon --------------------------------------------------------------

  const { main, args, version } = callSync("bootstrap");

  const file = (path) => {
    if (path instanceof URL) return { url: path.href };
    if (typeof path === "string") return { path };
    throw new TypeError("path must be a string or a URL");
  };

  const toExitCode = (code) => {
    if (!Number.isInteger(code)) throw new TypeError("exit code must be an integer");
    return code;
  };

  const Edon = {
    version,
    mainModule: main,
    args: Object.freeze(args),
    errors: Object.freeze(errors),
    get exitCode() {
      return exitCode;
    },
    set exitCode(code) {
      exitCode = toExitCode(code);
    },
    exit(code = exitCode) {
      callSync("exit", { code: toExitCode(code) });
    },
    cwd: () => callSync("cwd"),
    env: Object.freeze({
      get: (name) => callSync("env", { name: String(name) }) ?? undefined,
    }),
    inspect: (value) => inspect(value),
    async readTextFile(path) {
      return callAsync("readTextFile", file(path));
    },
    async writeTextFile(path, text) {
      return callAsync("writeTextFile", { ...file(path), text: String(text) });
    },
  };

  define(globalThis, { console, Edon: Object.freeze(Edon) });

  // --- Running the program -----------------------------------------------

  const fatal = (error, kind = "Uncaught") =>
    callSync("fatal", { text: `${kind} ${inspect(error)}` });

  // Decide after every listener has had the chance to call preventDefault().
  const unlessHandled = (event, report) =>
    nativeSetTimeout(() => {
      if (!event.defaultPrevented) report();
    }, 0);

  globalThis.addEventListener("error", (event) =>
    unlessHandled(event, () => fatal(event.error ?? event.message)),
  );
  globalThis.addEventListener("unhandledrejection", (event) =>
    unlessHandled(event, () => fatal(event.reason, "Uncaught (in promise)")),
  );

  const start = () => {
    import(main).then(() => {
      mainDone = true;
      scheduleIdleCheck();
    }, (error) => fatal(error));
  };

  return { start, complete };
}
