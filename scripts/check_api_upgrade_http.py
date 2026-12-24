"""Exercise the disposable 0.2.0 API binary on Linux before and after upgrade."""

import http.client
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


def main() -> None:
    project = Path.cwd()
    package = tomllib.loads(Path("Cargo.toml").read_text())["package"]
    binary = Path(os.environ["CARGO_TARGET_DIR"]) / "debug" / package["default-run"]
    config = project / "fexu.toml"
    original = config.read_bytes()
    default = b'host = "127.0.0.1"\nport = 3000\n'
    if original.count(default) != 1:
        raise RuntimeError("expected the generated loopback server configuration")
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
