#!/usr/bin/env python3
"""Runs every test of the lock core in its web version, inside a real browser.

    checks/web-tests.py firefox    (or chrome)
    checks/web-tests.py open       prints an address to open in any browser here

The tests are the same files `cargo test` uses. This copies them into
core/target, marks each one so a web page can call it, builds them, and fails
if any test fails or is missing. Needs wasm-bindgen-cli, see PACKAGES.md.
"""

import http.server
import json
import pathlib
import queue
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import tomllib

CORE = pathlib.Path(__file__).resolve().parent.parent / "core"
WORK = CORE / "target" / "web-tests"
PAGE = WORK / "page"
BINDGEN = "0.2.131"
BROWSERS = {
    "firefox": ["firefox", "--headless", "--no-remote", "--profile"],
    "chrome": ["google-chrome", "--headless=new", "--no-first-run", "--user-data-dir="],
}
SECONDS = 180

# Without this, a failed test would only say "unreachable".
HOOK = """
mod web {
    use wasm_bindgen::prelude::*;
    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = globalThis)]
        fn why(text: &str);
    }
    #[wasm_bindgen(start)]
    pub fn start() {
        std::panic::set_hook(Box::new(|panic| why(&panic.to_string())));
    }
}
"""

HTML = """<!doctype html><meta charset="utf-8"><title>Side Door web tests</title>
<h1>Side Door web tests</h1><pre id="out">Running...\n</pre>
<script type="module">
const out = document.getElementById("out"), failed = [], ran = [];
let why = "";
globalThis.why = text => { why = text; };
try {
  for (const part of ["unit", "outside"]) {
    const tests = await import(`./${part}/tests.js`);
    await tests.default();
    for (const name of Object.keys(tests).filter(name => name.startsWith("test_"))) {
      why = "";
      try { tests[name](); } catch (error) { failed.push([part + " " + name, why || String(error)]); }
      ran.push(part + " " + name);
      await new Promise(next => setTimeout(next));
    }
  }
} catch (error) { failed.push(["the page itself", String(error)]); }
out.textContent += `${ran.length} ran, ${failed.length} failed\\n`
  + failed.map(test => test.join(": ")).join("\\n");
await fetch("/done", { method: "POST",
  body: JSON.stringify({ ran, failed, browser: navigator.userAgent }) });
</script>
"""


def mark(code, place):
    """Lets a page call each test. Returns the code and how many there are."""
    found = code.count("#[test]")
    code, marked = re.subn(
        r"#\[test\]\n(\s*)fn (\w+)\(\)",
        lambda m: f"#[wasm_bindgen::prelude::wasm_bindgen(js_name = test_{place}_{m[2]})]\n"
        f"{m[1]}pub fn {m[2]}()",
        code,
    )
    if marked != found:
        sys.exit(f"{place}: {found} tests, but only {marked} could be marked")
    return code, found


def write_crate(name, manifest, files):
    crate = WORK / name
    shutil.rmtree(crate, ignore_errors=True)
    for path, text in {"Cargo.toml": manifest, **files}.items():
        path = crate / path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    # Start from the core's own exact versions.
    shutil.copy(CORE / "Cargo.lock", crate)


def write_crates():
    settings = '\n[lib]\ncrate-type = ["cdylib"]\n[workspace]\n[profile.dev]\nopt-level = 2\n'
    total = 0

    # The tests inside src/, which can see the core's private parts.
    files = {}
    for path in sorted((CORE / "src").iterdir()):
        text = path.read_text()
        if path.suffix == ".rs":
            text, count = mark(text.replace("#[cfg(test)]\n", ""), path.stem)
            total += count
        files["src/" + path.name] = text
    files["src/lib.rs"] += HOOK
    manifest = (CORE / "Cargo.toml").read_text()
    manifest = manifest[: manifest.index("[lints.rust]")].replace('"side-door-core"', '"unit"')
    bindgen = f'wasm-bindgen = "={BINDGEN}"\n'
    manifest = manifest.replace("[dependencies]\n", "[dependencies]\n" + bindgen, 1)
    write_crate("unit", manifest + settings, files)

    # The tests in tests/, which use the core like the guest page will.
    files = {"src/common.rs": (CORE / "tests/common/mod.rs").read_text()}
    names = []
    for path in sorted((CORE / "tests").glob("*.rs")):
        text, count = mark(path.read_text(), path.stem)
        files[f"src/{path.name}"] = text.replace("\nmod common;\n", "\nuse crate::common;\n")
        names.append(path.stem)
        total += count
    files["src/lib.rs"] = "mod common;\n" + "".join(f"mod {n};\n" for n in names) + HOOK
    manifest = '[package]\nname = "outside"\nversion = "0.0.0"\nedition = "2021"\n[dependencies]\n'
    manifest += f'{bindgen}side-door-core = {{ path = "{CORE}" }}\n'
    write_crate("outside", manifest + settings, files)
    return total


def packages(lock):
    found = tomllib.loads(lock.read_text())["package"]
    return {(p["name"], p["version"], p.get("checksum")) for p in found if "source" in p}


def build(name):
    crate = WORK / name
    target = WORK / "target"
    # The lock file needs this crate's own name added, and nothing else.
    subprocess.run(["cargo", "metadata", "--format-version=1"], cwd=crate, check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    extra = packages(crate / "Cargo.lock") - packages(CORE / "Cargo.lock")
    if extra:
        sys.exit(f"{name} would use packages the core doesn't: {sorted(extra)}")
    subprocess.run(["cargo", "build", "--quiet", "--locked", "--target=wasm32-unknown-unknown",
                    "--target-dir", target], cwd=crate, check=True)
    subprocess.run(["wasm-bindgen", "--target=web", "--no-typescript", "--out-name=tests",
                    "--out-dir", PAGE / name,
                    target / f"wasm32-unknown-unknown/debug/{name}.wasm"], check=True)


def serve(done):
    class Handler(http.server.SimpleHTTPRequestHandler):
        def __init__(self, *args):
            super().__init__(*args, directory=PAGE)

        def do_POST(self):
            done.put(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
            self.send_response(204)
            self.end_headers()

        def log_message(self, *args):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{server.server_port}/"


def main():
    if len(sys.argv) != 2 or sys.argv[1] not in [*BROWSERS, "open"]:
        sys.exit(__doc__)
    version = subprocess.run(["wasm-bindgen", "--version"], capture_output=True, text=True)
    if version.stdout.split()[1:] != [BINDGEN]:
        sys.exit(f"needs wasm-bindgen-cli {BINDGEN}, found: {version.stdout.strip()}")

    total = write_crates()
    for name in ("unit", "outside"):
        build(name)
    (PAGE / "index.html").write_text(HTML)

    done = queue.Queue()
    address = serve(done)
    browser = None
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as profile:
        if sys.argv[1] == "open":
            print("Open this in a browser on this computer:", address, flush=True)
        else:
            command = BROWSERS[sys.argv[1]]
            if command[-1].endswith("="):
                command = [*command[:-1], command[-1] + profile, address]
            else:
                command = [*command, profile, address]
            browser = subprocess.Popen(command, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            result = done.get(timeout=SECONDS)
        except queue.Empty:
            sys.exit(f"no answer from the browser in {SECONDS} seconds")
        finally:
            if browser:
                browser.terminate()
                browser.wait()

    print(result["browser"])
    for name, why in result["failed"]:
        print(f"FAILED {name}\n  {why}")
    ran = len(set(result["ran"]))
    print(f"{ran} of {total} tests ran, {len(result['failed'])} failed")
    if result["failed"] or ran != total:
        sys.exit(1)


main()
