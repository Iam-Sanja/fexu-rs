// Only invoked by the disposable Compose drill. No configurable remote target.
const assert = require("node:assert/strict");
const { chromium } = require("@playwright/test");

const origin = "https://localhost:8443";
const create = origin + "/admin/models/categories/new";
const other = "https://localhost:9443";

async function submit(page, button, url, expectedOrigin, status) {
  const [response] = await Promise.all([
    page.waitForResponse(r => r.url() === url && r.request().method() === "POST"),
    button.click(),
  ]);
  console.log("Admin POST", new URL(url).pathname, response.status());
  const headers = await response.request().allHeaders();
  const site = headers["sec-fetch-site"];
  console.log("Fetch metadata:", site, "origin:", headers.origin);
  if (expectedOrigin === origin) {
    assert.equal(site, "same-origin");
  } else {
    assert.notEqual(site, "same-origin");
  }
  // The model page can suppress the Origin under no-referrer. Match the
  // same-origin Fetch Metadata exception exercised by browser_security.
  if (url === create && expectedOrigin === origin && headers.origin === "null") {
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
    env: { HOME: home, PATH: process.env.PATH, LANG: "C.UTF-8" },
  });
  try {
    const context = await browser.newContext({ javaScriptEnabled: false });
    assert.equal((await context.cookies()).length, 0);
    const page = await context.newPage();
    page.setDefaultTimeout(15000);
    const login = origin + "/admin/login";
    assert.equal((await page.goto(login)).status(), 200);
    await page.locator("#email").fill("deploy-admin@example.test");
    await page.locator("#password").fill(password);
    await submit(page, page.locator('form[action="/admin/login"] button[type=submit]'),
      login, origin, 303);
    const session = (await context.cookies(origin)).find(c => c.name === "fexu_session");
    assert.ok(session?.secure && session.httpOnly, "expected Secure HttpOnly session");
    assert.equal(new URL(page.url()).origin, origin);

    assert.equal((await page.goto(create)).status(), 200);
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
    console.log("PASS: Chromium saved through Caddy with a Secure HttpOnly session");
  } finally {
    await browser.close();
  }
}

run().catch(error => {
  // Avoid Playwright call logs containing form values.
  console.error("HTTPS admin check failed:", error.name, error.stack?.split("\n")
    .filter(line => line.includes("deployment-admin.cjs:")).join("\n"));
  process.exitCode = 1;
});
