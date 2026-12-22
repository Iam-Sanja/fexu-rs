"""Submit the Myshop order form only to the loopback Compose test proxy."""

import argparse
import http.client
import re
import urllib.parse
from pathlib import Path

from v012_fullstack_upgrade_lib import HttpClient

BASE = "https://localhost:8443"
FORM = "/admin/models/orders/new"


def submit(session: str, phase: str) -> None:
    client = HttpClient(BASE)
    headers = {"Cookie": f"fexu_session={session}"}
    status, _, page = client.request("GET", FORM, headers=headers)
    csrf = re.search(rb'name="csrf_token" value="([^"]+)"', page)
    if status != 200 or not csrf or b'name="inline_lines_0_product"' not in page:
        raise SystemExit(f"order form unavailable (HTTP {status})")

    body = urllib.parse.urlencode({
        "csrf_token": csrf.group(1).decode(),
        "customer": "Restart fixture",
        "ordered_on": "2026-12-22",
        "status": "pending",
        "inline_lines_0_product": "Apple",
        "inline_lines_0_quantity": "2",
        "inline_lines_0_unit_price": "199",
        "inline_lines_1_product": "Pear",
        "inline_lines_1_quantity": "1",
        "inline_lines_1_unit_price": "249",
        "save": "detail",
    }).encode()
    headers.update({
        "Origin": BASE,
        "Referer": BASE + FORM,
        "Content-Type": "application/x-www-form-urlencoded",
    })
    try:
        status, _, _ = client.request("POST", FORM, headers=headers, body=body)
    except (http.client.RemoteDisconnected, ConnectionResetError):
        if phase == "interrupt":
            return
        raise
    expected = (502, 503, 504) if phase == "interrupt" else (303,)
    if status not in expected:
        raise SystemExit(f"unexpected order response during {phase} (HTTP {status})")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("session_file", type=Path)
    parser.add_argument("phase", choices=("interrupt", "retry"))
    args = parser.parse_args()
    submit(args.session_file.read_text(encoding="utf-8").strip(), args.phase)
