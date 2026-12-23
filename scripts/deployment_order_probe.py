"""Submit Myshop admin writes only to the loopback Compose test proxy."""

import argparse
import http.client
import json
import re
import urllib.parse
import uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from v012_fullstack_upgrade_lib import HttpClient

BASE = "https://localhost:8443"
FORM = "/admin/models/orders/new"


def prepare(client: HttpClient, headers: dict[str, str]) -> bytes:
    status, _, page = client.request("GET", FORM, headers=headers)
    csrf = re.search(rb'name="csrf_token" value="([^"]+)"', page)
    if status != 200 or not csrf or b'name="inline_lines_0_product"' not in page:
        raise SystemExit(f"order form unavailable (HTTP {status})")

    fields = {
        "csrf_token": csrf.group(1).decode(),
        "customer": "Restart fixture",
        "ordered_on": "2026-12-22",
        "status": "pending",
        "inline_lines_0_product": "Apple",
        "inline_lines_0_quantity": "2",
        "inline_lines_0_unit_price": "199",
        "save": "rows",
    }
    status, response, _ = client.request(
        "POST", FORM, headers=headers, body=urllib.parse.urlencode(fields).encode()
    )
    if status != 303:
        raise SystemExit(f"draft creation returned HTTP {status}")
    query = urllib.parse.urlsplit(response["location"]).query
    draft = str(uuid.UUID(urllib.parse.parse_qs(query)["draft"][0]))
    fields.update({
        "_draft": draft,
        "inline_lines_1_product": "Pear",
        "inline_lines_1_quantity": "1",
        "inline_lines_1_unit_price": "249",
        "save": "detail",
    })
    return urllib.parse.urlencode(fields).encode()


def check_api(session_file: Path, phase: str, headers: dict[str, str]) -> None:
    key_file = session_file.with_name("category-key")
    if phase == "race":
        with key_file.open("x", encoding="ascii") as output:
            output.write(str(uuid.uuid4()))
    status, _, reply = HttpClient(BASE).request("GET", "/auth/csrf", headers=headers)
    if status != 200:
        raise SystemExit(f"CSRF request returned HTTP {status}")
    headers.update({
        "Content-Type": "application/json",
        "x-csrf-token": json.loads(reply)["csrf_token"],
        "Idempotency-Key": key_file.read_text(encoding="ascii"),
    })

    def create(name: str) -> int:
        status, _, _ = HttpClient(BASE).request(
            "POST", "/admin/api/models/categories/records", headers=headers,
            body=json.dumps({"name": name}).encode(),
        )
        return status

    if phase == "race":
        with ThreadPoolExecutor(max_workers=2) as pool:
            codes = sorted(pool.map(create, ["Probe A", "Probe B"]))
        if codes != [201, 409]:
            raise SystemExit(f"concurrent creates returned {codes}")
    if create("Probe C") != 409:
        raise SystemExit("admin API accepted a reused create key")


def submit(session_file: Path, phase: str) -> None:
    client = HttpClient(BASE)
    session = session_file.read_text(encoding="utf-8").strip()
    headers = {
        "Cookie": f"fexu_session={session}",
        "Origin": BASE,
        "Referer": BASE + FORM,
        "Content-Type": "application/x-www-form-urlencoded",
    }
    if phase in ("race", "restored"):
        check_api(session_file, phase, headers)
        return
    # Reuse the exact original submission across the crash, retry and restore.
    saved = session_file.with_name("order-form")
    if phase == "interrupt":
        body = prepare(client, headers)
        with saved.open("xb") as out:
            out.write(body)
    else:
        body = saved.read_bytes()
    if phase == "lose-response":
        # Discard the response as it starts, without reading the status or redirect.
        # The parent script verifies the committed rows independently.
        connection = http.client.HTTPSConnection("localhost", 8443, timeout=30)
        try:
            connection.request("POST", FORM, body=body, headers=headers)
            if not connection.sock.recv(1):
                raise SystemExit("no order response started")
        finally:
            connection.close()
        return
    try:
        status, _, _ = client.request("POST", FORM, headers=headers, body=body)
    except (http.client.RemoteDisconnected, ConnectionResetError):
        if phase == "interrupt":
            return
        raise
    expected = (502, 503, 504) if phase == "interrupt" else (409,)
    if status not in expected:
        raise SystemExit(f"unexpected order response during {phase} (HTTP {status})")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("session_file", type=Path)
    parser.add_argument("phase", choices=("interrupt", "lose-response", "replay", "race", "restored"))
    args = parser.parse_args()
    submit(args.session_file, args.phase)
