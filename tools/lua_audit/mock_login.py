#!/usr/bin/env python3
"""Mock Znote AAC logintoken.php for binding tests."""
import json
from http.server import BaseHTTPRequestHandler, HTTPServer


class MockLogin(BaseHTTPRequestHandler):
    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(length) if length else b"{}"
        try:
            payload = json.loads(body)
        except Exception:
            payload = {}
        email = payload.get("email", "th_testbot@test.local")
        # Derive character name from email local-part.
        # e.g. `stress_bot_042@test.local` -> `stress_bot_042`.
        # Fallback: `th_walker` (legacy default for lua_audit tests).
        local_part = email.split("@", 1)[0].strip()
        if not local_part or local_part == "th_testbot":
            char_name = "th_walker"
        else:
            char_name = local_part
        response = {
            "session": {"sessionkey": f"{email}\ntest"},
            "playdata": {
                "characters": [{"name": char_name, "worldid": 0}],
                "worlds": [
                    {
                        "id": 0,
                        "name": "OTServBR-Global",
                        "externaladdress": "127.0.0.1",
                        "externalport": 7173,
                        "previewstate": 0,
                    }
                ],
            },
        }
        body_out = json.dumps(response).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body_out)))
        self.end_headers()
        self.wfile.write(body_out)

    def log_message(self, fmt, *args):
        pass


if __name__ == "__main__":
    srv = HTTPServer(("127.0.0.1", 8765), MockLogin)
    print("Mock login on http://127.0.0.1:8765/", flush=True)
    srv.serve_forever()
