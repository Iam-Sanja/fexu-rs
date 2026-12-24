"""Exercise the disposable 0.2.0 API binary on Linux before and after upgrade."""

import argparse
import http.client
from http.cookies import SimpleCookie
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time
import tomllib

from v012_fullstack_upgrade_lib import ensure_csrf_key


def check_ping(port: int) -> None:
    client = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        client.request("GET", "/api/v1/ping")
        response = client.getresponse()
        if response.status != 200 or response.headers.get_content_type() != "application/json":
            raise RuntimeError(f"unexpected ping response: {response.status} {response.getheader('Content-Type')}")
        payload = json.load(response)
        if not isinstance(payload, dict) or payload.get("ok") is not True:
            raise RuntimeError("expected a JSON object with boolean ok=true")
    finally:
        client.close()


def read_product(client: http.client.HTTPConnection, path: str, product_id: str, cookie: str) -> None:
    client.request("GET", path, headers={"Cookie": f"fexu_session={cookie}"})
    result = client.getresponse()
    if result.status != 200 or result.headers.get_content_type() != "application/json":
        raise RuntimeError(f"expected product JSON, got HTTP {result.status}")
    row = json.load(result)
    if row.get("id") != product_id or row.get("name") != "published-api-row":
        raise RuntimeError("API did not return the original product UUID and name")


def check_product(port: int, password: str, previous: str | None) -> str:
    product_id = "00000000-0000-0000-0000-0000000007ea"
    path = f"/api/v1/products/{product_id}"
    client = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        client.request("GET", path)
        denied = client.getresponse()
        body = denied.read()
        if denied.status != 401 or b"published-api-row" in body:
            raise RuntimeError(f"expected protected product access, got {denied.status}")

        # A fresh login must not mask a lost session during the upgrade.
        if previous is not None:
            read_product(client, path, product_id, previous)
            print("PASS: original 0.2.0 session read the upgraded product")

        client.request(
            "POST",
            "/auth/login",
            body=json.dumps({"email": "upgrade-api@example.test", "password": password}),
            headers={"Content-Type": "application/json", "Origin": f"http://127.0.0.1:{port}"},
        )
        login = client.getresponse()
        login.read()
        cookies = SimpleCookie()
        for header in login.headers.get_all("Set-Cookie", []):
            cookies.load(header)
        session = cookies.get("fexu_session")
        if login.status != 200 or not session or not session.value:
            raise RuntimeError(f"API login failed to issue a session (HTTP {login.status})")

        read_product(client, path, product_id, session.coded_value)
        return session.coded_value
    finally:
        client.close()


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("phase", choices=("published", "upgraded"))
    parser.add_argument("session_file", type=Path)
    args = parser.parse_args()
    previous = None
    if args.phase == "upgraded":
        previous = args.session_file.read_text(encoding="ascii")
        args.session_file.unlink()
        if not previous:
            raise RuntimeError("missing published API session")

    project = Path.cwd()
    package = tomllib.loads(Path("Cargo.toml").read_text())["package"]
    binary = Path(os.environ["CARGO_TARGET_DIR"]) / "debug" / package["default-run"]
    config = project / "fexu.toml"
    original = config.read_bytes()
    default = b'host = "127.0.0.1"\nport = 3000\n'
    if original.count(default) != 1:
        raise RuntimeError("expected the generated loopback server configuration")
    password = os.environ.pop("FEXU_API_TEST_PASSWORD")
    env = dict(os.environ, FEXU_CSRF_SECRET=ensure_csrf_key(project))
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    ready = f"Fexu listening at http://127.0.0.1:{port}".encode()
    try:
        config.write_bytes(original.replace(default, default.replace(b"3000", str(port).encode())))
        with tempfile.TemporaryFile() as log:
            server = subprocess.Popen([binary], env=env, stdout=log, stderr=subprocess.STDOUT)
            try:
                # Only probe after this process confirms that it bound the port.
                for _ in range(300):
                    if server.poll() is not None:
                        raise RuntimeError(f"API exited before readiness (status {server.returncode})")
                    if ready in os.pread(log.fileno(), 65536, 0).splitlines():
                        check_ping(port)
                        print("PASS: GET /api/v1/ping returned HTTP 200 and JSON ok=true")
                        cookie = check_product(port, password, previous)
                        if args.phase == "published":
                            fd = os.open(args.session_file, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
                            with os.fdopen(fd, "w", encoding="ascii") as output:
                                output.write(cookie)
                        print("PASS: anonymous GET denied, fresh login read the original product")
                        return
                    time.sleep(0.1)
                raise RuntimeError("API did not announce the expected loopback listener")
            finally:
                if server.poll() is None:
                    server.terminate()
                    try:
                        server.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        server.kill()
                        server.wait()
    finally:
        config.write_bytes(original)


if __name__ == "__main__":
    main()
