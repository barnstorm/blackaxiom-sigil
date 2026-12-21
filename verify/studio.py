"""Exercise SCRIBE's installed UI and the actual exported catalog. Requires Playwright and Edge."""
from pathlib import Path
from playwright.sync_api import sync_playwright, expect
import argparse
import json
import socket
import subprocess
import tempfile

parser = argparse.ArgumentParser()
parser.add_argument("--scribe", type=Path, required=True)
parser.add_argument("--sigil", type=Path, required=True)
parser.add_argument("--capture", type=Path)
parser.add_argument("--cycles",type=int,default=0,help="number of timed undo/redo pairs")
args = parser.parse_args()
with tempfile.TemporaryDirectory(prefix="sigil-studio-") as tmp:
    work = Path(tmp) / "project"
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    subprocess.run([args.scribe, "new", work, "--template", "blank"],check=True)
    server = subprocess.Popen([args.scribe, "studio", work, "--port", str(port)],stdout=subprocess.PIPE,text=True)
    try:
        assert "SCRIBE studio" in server.stdout.readline()
        with sync_playwright() as pw:
            browser = pw.chromium.launch(channel="msedge", headless=True)
            page = browser.new_page(viewport={"width":1440,"height":950})
            errors = []
            page.on("pageerror",lambda e: errors.append(str(e)))
            page.set_default_timeout(6000)
            page.goto(f"http://127.0.0.1:{port}")
            def press(label):
                page.get_by_role("button",name=label,exact=True).click()
            def enter(key,value):
                box=page.locator(f'[data-fk="cat.{key}"]')
                box.fill(value)
                box.press("Tab")
            def has(n):
                expect(page.locator("#drawer")).to_contain_text(f"{n} association")
            def timed(label, count):
                # Timestamp the actual click and wait for the matching drawer
                # AND two animation frames, including the server round trip.
                page.evaluate("""count => {
                  const done = () => document.querySelector('#drawer')?.innerText
                    .includes(count + ' association');
                  if (done()) throw Error('stale timing precondition');
                  window.drawMs = null;
                  document.addEventListener('click', () => {
                    const start = performance.now();
                    let frames = 0;
                    function check() {
                      frames = done() ? frames + 1 : 0;
                      if (frames >= 2) window.drawMs = performance.now() - start;
                      else requestAnimationFrame(check);
                    }
                    requestAnimationFrame(check);
                  }, {capture:true, once:true});
                }""", count)
                press(label)
                page.wait_for_function("window.drawMs !== null")
                has(count)
                return page.evaluate("window.drawMs")
            try:
                press("Catalog")
                enter("mark","coast:net_repair")
                press("+ Mark")
                expect(page.locator("#drawer")).to_contain_text("1 mark")
                for key,value in [("new.i","port"),("new.n","placement"),("new.l","p1")]:
                    enter(key,value)
                press("+ Register")
                expect(page.locator("#drawer")).to_contain_text("1 reference")
                press("+ Attach")
                has(1)
                press("Undo")
                has(0)
                press("Redo")
                has(1)
                if args.cycles:
                    samples = { "Undo": [], "Redo": [] }
                    for _ in range(args.cycles):
                        for op, count in [("Undo",0),("Redo",1)]:
                            samples[op].append(timed(op,count))
                    print("STUDIO_DRAW_MS",json.dumps(samples))
                page.reload()
                press("Catalog")
                has(1)
                if args.capture:
                    page.locator("#drawer").screenshot(path=args.capture)
                with page.expect_response("**/api/export") as response:
                    press("Export")
                assert response.value.ok, response.value.text()
                assert not errors, errors
            finally:
                if errors:
                    print(errors)
                browser.close()
        source, = (work/"dist").glob("*.sigil.json")
        found=json.loads(subprocess.check_output([args.sigil,"find",source,"mark","coast:net_repair"]))
        assert found==[{"instance_id":"port","namespace":"placement","local_id":"p1"}],found
        subprocess.run([args.scribe,"sigil","read",source],check=True)
        print("STUDIO_OK",found)
    finally:
        server.terminate()
        server.wait(timeout=10)
