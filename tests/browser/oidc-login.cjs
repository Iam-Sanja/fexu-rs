// Invoked by the ignored Rust browser test with an ephemeral loopback port.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { createHash, X509Certificate } = require("node:crypto");
const { once } = require("node:events");
const http = require("node:http");
const https = require("node:https");
const { chromium } = require("playwright");

const app = "https://app.fexu.test";
const issuer = "https://identity.example.test";
const callback = app + "/oidc/callback";
const other = "https://untrusted.invalid/return";
const recovery = process.env.FEXU_TEST_RECOVERY;
const password = process.env.FEXU_TEST_PASSWORD;
delete process.env.FEXU_TEST_PASSWORD;
delete process.env.FEXU_TEST_RECOVERY;

let phase = "prepare local HTTPS";
const traffic = { authorizations: 0, callbacks: 0, crossSite: false, cookieLeak: false };

function localSites(port) {
  // One short-lived certificate for both reserved test names. Only its public
  // key is trusted by this Chromium process. No changes to the OS trust store.
  const pem = execFileSync("openssl", [
    "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
    "-subj", "/CN=app.fexu.test", "-addext",
    "subjectAltName=DNS:app.fexu.test,DNS:identity.example.test",
    "-keyout", "-", "-out", "-",
  ], { stdio: ["ignore", "pipe", "ignore"] });
  const key = new X509Certificate(pem).publicKey.export({ type: "spki", format: "der" });
  const pin = createHash("sha256").update(key).digest("base64");
  const server = https.createServer({ key: pem, cert: pem }, (req, res) => {
    const origin = "https://" + req.headers.host;
    const path = req.url.split("?")[0];
    const allowed = origin === issuer
      ? path === "/authorize"
      : origin === app && [
          "/", "/account.js", "/auth/login", "/auth/logout", "/auth/csrf", "/auth/oidc/identities",
          "/oidc", "/oidc/start", "/oidc/callback", "/oidc/mfa", "/oidc/link", "/oidc/review",
          "/oidc/confirm", "/oidc/cancel",
        ].includes(path);
    if (!allowed || req.headers.host !== req.socket.servername) {
      res.writeHead(404).end();
      return;
    }
    if (origin === issuer) {
      traffic.authorizations++;
      if (req.headers.cookie) traffic.cookieLeak = true;
    }
    if (path === "/oidc/callback") {
      traffic.callbacks++;
      traffic.crossSite = req.headers["sec-fetch-site"] === "cross-site";
    }
    const backend = http.request({
      hostname: "127.0.0.1", port, method: req.method, path: req.url, headers: req.headers,
    }, (reply) => {
      res.writeHead(reply.statusCode, reply.headers);
      reply.pipe(res);
    });
    backend.on("error", () => res.writeHead(502).end());
    req.pipe(backend);
  });
  return { server, pin };
}

async function cookie(context, name) {
  const cookies = await context.cookies(app);
  const selected = cookies.find((item) => item.name === name);
  assert.ok(selected && selected.secure && selected.httpOnly && selected.sameSite === "Lax");
  assert.equal(selected.domain, new URL(app).hostname);
  assert.equal(cookies.length, 1);
  return selected.value;
}

async function flow(browser) {
  const context = await browser.newContext();
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  let unexpected = false;
  page.on("request", (request) => {
    if (![app, issuer].includes(new URL(request.url()).origin)) unexpected = true;
  });
  phase = "anonymous session";
  await page.goto(app + "/oidc");
  const original = await cookie(context, "oidctest_anonymous");
  const stillAnonymous = async () => {
    assert.ok((await cookie(context, "oidctest_anonymous")) === original);
    assert.equal(await page.evaluate(() => document.cookie), "");
  };

  for (const kind of ["missing", "invalid"]) {
    phase = kind + " CSRF";
    await page.locator("[name=csrf]").evaluate((input, mode) => {
      if (mode === "missing") input.remove();
      else input.value = "invalid";
    }, kind);
    const [response] = await Promise.all([
      page.waitForResponse((response) => response.url() === app + "/oidc/start"),
      page.getByRole("button", { name: "Sign in" }).click(),
    ]);
    assert.equal(response.status(), 403);
    assert.equal(traffic.authorizations, 0);
    await stillAnonymous();
    await page.goto(app + "/oidc");
  }

  phase = "fixed authorization redirect";
  await page.locator("form").evaluate((form, target) => {
    form.action = "/oidc/start?redirect_uri=" + encodeURIComponent(target);
  }, other);
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.getByRole("button", { name: "Approve" }).waitFor();
  const auth = new URL(page.url());
  assert.equal(auth.origin + auth.pathname, issuer + "/authorize");
  assert.deepEqual(auth.searchParams.getAll("redirect_uri"), [callback]);
  assert.equal(auth.searchParams.get("code_challenge_method"), "S256");
  assert.ok(!auth.searchParams.has("code_verifier"));
  assert.equal((await context.cookies(issuer)).length, 0);

  phase = "issuer rejects a replaced or duplicate callback URI";
  for (const mode of ["set", "append"]) {
    const status = await page.evaluate(async ({ mode, target }) => {
      const url = new URL(location.href);
      url.searchParams[mode]("redirect_uri", target);
      return (await fetch(url, { method: "POST", redirect: "manual" })).status;
    }, { mode, target: other });
    assert.equal(status, 400);
  }
  assert.equal(traffic.callbacks, 0);

  phase = "cross-site callback";
  await page.getByRole("button", { name: "Approve" }).click();
  await page.locator("[name=code]").waitFor();
  const returned = new URL(page.url());
  assert.equal(returned.origin + returned.pathname, callback);
  assert.ok(returned.searchParams.has("code"));
  assert.ok(returned.searchParams.get("state") === auth.searchParams.get("state"));
  assert.equal(traffic.callbacks, 1);
  assert.equal(traffic.crossSite, true);
  assert.equal(traffic.cookieLeak, false);
  await stillAnonymous();

  phase = "failed factor keeps the anonymous cookie";
  const retry = await context.newPage();
  await retry.goto(app);
  const bad = await retry.evaluate(async (fields) => {
    const body = new URLSearchParams({ ...fields, code: "invalid" });
    const response = await fetch("/oidc/mfa", { method: "POST", body, redirect: "manual" });
    return [response.status, response.headers.get("cache-control")];
  }, {
    csrf: await page.locator("[name=csrf]").inputValue(),
    challenge: await page.locator("[name=challenge]").inputValue(),
  });
  assert.deepEqual(bad, [403, "no-store"]);
  await retry.close();
  await stillAnonymous();

  phase = "successful local factor rotates the browser session";
  await page.locator("[name=code]").fill(recovery);
  await page.getByRole("button", { name: "Verify" }).click();
  await page.getByText("Signed in", { exact: true }).waitFor();
  assert.ok(page.url() === app + "/");
  const issued = await cookie(context, "oidctest_session");
  assert.ok(issued !== original);
  assert.equal(await page.evaluate(() => document.cookie), "");

  phase = "callback replay";
  const replay = await page.goto(returned.href);
  assert.equal(replay.status(), 403);
  assert.ok((await cookie(context, "oidctest_session")) === issued);
  assert.equal(unexpected, false);
  await context.close();
}

async function linkAndSignIn(browser) {
  const context = await browser.newContext();
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  const button = (name) => page.getByRole("button", { name, exact: true });
  const verify = async (label) => {
    await page.locator("[name=password]").fill(password);
    await page.getByRole("checkbox").check();
    await button(label).click();
  };
  const logout = async () => {
    await button("Sign out").click();
    await button("Sign in locally").waitFor();
    assert.equal((await context.cookies(app)).length, 0);
  };
  phase = "local account sign-in";
  await page.goto(app);
  await page.getByLabel("Email").fill("linked@example.test");
  await page.getByLabel("Password").fill(password);
  await button("Sign in locally").click();
  await button("Sign out").waitFor();
  const original = await cookie(context, "oidctest_session");

  for (const cancel of [true, false]) {
    phase = cancel ? "cancel after preview" : "confirm reviewed link";
    await page.getByRole("link", { name: "Link an identity" }).click();
    await verify("Start linking");
    await button("Approve").click();
    await button("Review identity").click();
    await page.getByText("subject-1", { exact: true }).waitFor();
    assert.equal(page.url(), app + "/oidc/review");
    if (cancel) {
      await button("Cancel").click();
      await page.getByText("No identities on this page.").waitFor();
    } else {
      await verify("Confirm link");
      await button("Unlink").waitFor();
    }
    assert.equal(page.url(), app + "/auth/oidc/identities");
    assert.ok((await cookie(context, "oidctest_session")) === original);
    await page.goto(app);
  }
  phase = "logout and sign in with linked identity";
  await logout();
  await page.getByRole("link", { name: "Sign in with OpenID Connect" }).click();
  await button("Sign in").click();
  await button("Approve").click();
  await button("Sign out").waitFor();
  assert.ok((await cookie(context, "oidctest_session")) !== original);
  assert.equal(traffic.cookieLeak, false);
  assert.equal(traffic.callbacks, 3);
  await logout();
  await context.close();
}

async function main() {
  const port = Number(process.argv[2]);
  assert.ok(Number.isInteger(port) && port > 0 && port < 65536 && Boolean(recovery) !== Boolean(password));
  const { server, pin } = localSites(port);
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  let browser;
  try {
    phase = "launch Chromium";
    const local = "127.0.0.1:" + server.address().port;
    browser = await chromium.launch({
      args: [
        "--no-proxy-server",
        "--ignore-certificate-errors-spki-list=" + pin,
        "--host-resolver-rules=MAP app.fexu.test " + local +
          ", MAP identity.example.test " + local + ", MAP * ~NOTFOUND",
      ],
    });
    if (password) await linkAndSignIn(browser);
    else await flow(browser);
  } finally {
    if (browser) await browser.close();
    server.close();
    server.closeAllConnections();
  }
}

// Browser errors may include full URLs or field contents. Only report the phase.
main().catch((error) => {
  console.error("OIDC browser failure during " + phase + " (" + error.name + ")");
  process.exitCode = 1;
});
