// The disposable Compose drill supplies the optional LAN container address.
const assert = require("node:assert/strict");
const { chromium } = require("@playwright/test");

const lan = process.argv[3];
if (lan) {
  assert.equal(require("node:net").isIPv4(lan), true);
  assert.match(lan, /^(10\.|172\.(1[6-9]|2\d|3[01])\.|192\.168\.)/);
}
const origin = lan ? `http://${lan}:8080` : "https://localhost:8443";
const create = origin + "/admin/models/categories/new";
const other = lan ? `http://${lan}:8081` : "https://localhost:9443";

async function submit(page, button, url, expectedOrigin, status) {
  const [response] = await Promise.all([
    page.waitForResponse(r => r.url() === url && r.request().method() === "POST"),
    button.click(),
  ]);
  console.log("Admin POST", new URL(url).pathname, response.status());
  const headers = await response.request().allHeaders();
  const site = headers["sec-fetch-site"];
  console.log("Fetch metadata:", site, "origin:", headers.origin);
  if (!lan && expectedOrigin === origin) {
    assert.equal(site, "same-origin");
  } else if (expectedOrigin !== origin) {
    assert.notEqual(site, "same-origin");
  }
  // The model page can suppress the Origin under no-referrer. Match the
  // same-origin Fetch Metadata exception exercised by browser_security.
  if (!lan && url === create && expectedOrigin === origin && headers.origin === "null") {
    console.log("PASS: null Origin paired with same-origin Fetch Metadata");
  } else {
    assert.equal(headers.origin, expectedOrigin);
  }
  if (url === create) {
    assert.ok(headers.cookie?.includes("fexu_session="), "missing session on form POST");
  }
  assert.equal(response.status(), status);
}

async function run() {
  const password = process.env.FEXU_PASSWORD;
  const home = process.argv[2];
  assert.ok(home && password, "expected the Compose fixture");
  const browser = await chromium.launch({
    args: ["--no-proxy-server"],
    env: { HOME: home, PATH: process.env.PATH, LANG: "C.UTF-8" },
  });
  try {
    const context = await browser.newContext({ javaScriptEnabled: false });
    assert.equal((await context.cookies()).length, 0);
    const page = await context.newPage();
    page.setDefaultTimeout(15000);
    const login = origin + "/admin/login";
    const start = await page.goto(login);
    assert.equal(start.status(), 200);
    if (lan) {
      const remote = await start.serverAddr();
      assert.equal(remote.ipAddress, lan);
      assert.equal(remote.port, 8080);
      assert.equal(await page.evaluate(() => window.isSecureContext), false);
      console.log("Direct HTTP server:", remote.ipAddress, remote.port);
    }
    await page.locator("#email").fill("deploy-admin@example.test");
    await page.locator("#password").fill(password);
    await submit(page, page.locator('form[action="/admin/login"] button[type=submit]'),
      login, origin, 303);
    const session = (await context.cookies(origin)).find(c => c.name === "fexu_session");
    assert.ok(session?.httpOnly, "expected HttpOnly session");
    assert.equal(session.secure, !lan);
    assert.equal(new URL(page.url()).origin, origin);

    const model = await page.goto(create);
    assert.equal(model.status(), 200);
    if (lan) assert.equal(model.headers()["referrer-policy"], "same-origin");
    const form = page.locator('form[action="/admin/models/categories/new"]');
    const proof = await form.locator('input[name="csrf_token"]').inputValue();
    const key = await form.locator('input[name="_create_key"]').inputValue();
    assert.ok(proof && key);

    // Keep cookies and valid proofs constant. Only the submitting origin changes.
    // Playwright serves this page in memory without opening another listener.
    const foreign = await context.newPage();
    await foreign.route(other + "/", route => route.fulfill({
      contentType: "text/html",
      body: `<form method="post" action="${create}">
        <input name="csrf_token"><input name="_create_key"><input name="name">
        <button name="save" value="list">Save</button></form>`,
    }));
    await foreign.goto(other + "/");
    await foreign.locator('[name="csrf_token"]').fill(proof);
    await foreign.locator('[name="_create_key"]').fill(key);
    await foreign.locator('[name="name"]').fill("Proxy browser");
    await submit(foreign, foreign.locator("button"), create, other, 403);
    await foreign.close();
    console.log("PASS: Chromium rejected a different port with session and form proofs");

    await form.locator("#name").fill("Proxy browser");
    await submit(page, form.locator('div.actions button[value="list"]'), create, origin, 303);
    assert.equal(new URL(page.url()).origin, origin);
    await page.getByText("Proxy browser", { exact: true }).first().waitFor();
    console.log(lan
      ? "PASS: Chromium saved over direct LAN HTTP with the exact origin"
      : "PASS: Chromium saved through Caddy with a Secure HttpOnly session");
  } finally {
    await browser.close();
  }
}

run().catch(error => {
  // Avoid Playwright call logs containing form values.
  console.error("Admin check failed:", origin, error.name, error.stack?.split("\n")
    .filter(line => line.includes("deployment-admin.cjs:")).join("\n"));
  process.exitCode = 1;
});
