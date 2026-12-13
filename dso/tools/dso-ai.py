#!/usr/bin/env python3
"""Control Makepad DSO over its pinned HTTPS API. Uses the Python standard library."""
import argparse
import getpass
import hashlib
import hmac
import http.client
import json
import os
from pathlib import Path
import shutil
import ssl
import sys
import tempfile

CONFIG = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config")) / "makepad-dso" / "ai.json"


def connect(host, pin):
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    context.minimum_version = ssl.TLSVersion.TLSv1_2
    # The identity is authenticated against the pin obtained on the physical scope.
    context.check_hostname = False
    context.verify_mode = ssl.CERT_NONE
    client = http.client.HTTPSConnection(host, 5560, timeout=15, context=context)
    client.connect()
    fingerprint = hashlib.sha256(client.sock.getpeercert(binary_form=True)).hexdigest()
    if len(pin) not in (32, 64) or not hmac.compare_digest(fingerprint[:len(pin)], pin):
        client.close()
        raise ValueError("Scope certificate does not match the pairing record")
    return client, fingerprint


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", type=Path, default=CONFIG, help="pairing record for this scope")
    sub = parser.add_subparsers(dest="command", required=True)
    pair = sub.add_parser("pair", help="enter the TLS pin and access key displayed on the scope")
    pair.add_argument("host")
    for name in ("api", "status", "stream", "screenshot"):
        sub.add_parser(name)
    call = sub.add_parser("call", help="invoke a mod.dso method with positional JSON arguments")
    call.add_argument("method")
    call.add_argument("args", nargs="?", default="[]", help='JSON array, e.g. \'[1,"trace"]\'')
    ev = sub.add_parser("eval", help="evaluate Splash source; omit the argument to read stdin")
    ev.add_argument("source", nargs="?")
    wave = sub.add_parser("waveform")
    wave.add_argument("channel", type=int, choices=range(1,5))
    wave.add_argument("--raw", action="store_true")
    args = parser.parse_args()
    if args.command == "pair":
        host = args.host
        pin = input("TLS pin: ").strip().lower()
        key = getpass.getpass("Access key: ").strip().lower()
        if len(key)!=32 or any(c not in "0123456789abcdef" for c in key):
            raise ValueError("Expected the 32 hexadecimal digits shown as Access key")
    else:
        record = json.loads(args.config.read_text())
        host, pin, key = (record[k] for k in ("host", "pin", "key"))
    client, fingerprint = connect(host, pin)
    path = "/v1/" + ("status" if args.command == "pair" else args.command)
    method, body = "GET", None
    headers = {"Authorization": "Bearer " + key}
    if args.command == "call":
        if not args.method.replace("_","").isalnum() or not args.method.isascii():
            raise ValueError("Expected a method name from the API list")
        if not isinstance(json.loads(args.args), list):
            raise ValueError("Arguments must be a JSON array")
        path += "/" + args.method
        method, body, headers["Content-Type"] = "POST", args.args.encode(), "application/json"
    elif args.command == "eval":
        source = args.source if args.source is not None else sys.stdin.read()
        method, body, headers["Content-Type"] = "POST", source.encode(), "text/plain; charset=utf-8"
    elif args.command == "waveform":
        path += "/" + str(args.channel) + ("?source=raw" if args.raw else "")
    try:
        client.request(method, path, body, headers)
        with client.getresponse() as response:
            if response.status != 200:
                raise ValueError(f"HTTP {response.status}: {response.read(16*1024).decode(errors='replace')}")
            if args.command == "pair":
                json.loads(response.read())
                args.config.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
                with tempfile.NamedTemporaryFile("w", dir=args.config.parent, delete=False) as f:
                    json.dump({"host":host, "pin":fingerprint, "key":key},f)
                os.replace(f.name,args.config)
                print(f"Paired {host}. Credentials saved in {args.config}")
            else:
                shutil.copyfileobj(response,sys.stdout.buffer)
                if args.command not in ("stream", "screenshot"):
                    sys.stdout.buffer.write(b"\n")
    finally:
        client.close()


if __name__ == "__main__":
    try:
        main()
    except BrokenPipeError:
        pass
    except (ValueError, OSError, KeyError, http.client.HTTPException) as error:
        sys.exit(str(error))
