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
import secrets
import shutil
import socket
import ssl
import struct
import sys
import tempfile
import time

CONFIG = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config")) / "makepad-dso" / "ai.json"
PORT = 5560
SERVICE = "_makepad-scope._tcp.local"
MDNS = ("224.0.0.251", 5353)
HEX = set("0123456789abcdef")

# The same domains as libs/device_pair.
PROOF_CONTEXT = b"makepad-device-pair-v1\0"
SAS_CONTEXT = b"makepad-device-pair-sas-v2\0"
COMMIT_CONTEXT = b"makepad-device-pair-sas-commit-v2\0"
# The same as os/core's ota_phrase and the scope's device_key.
PHRASE_SALT = b"MKP-OTA-PHRASE-V1"
PHRASE_ROUNDS = 200_000
PHRASE_PROOF = b"makepad-dso-phrase-proof-v1"
PHRASE_TOKEN = b"makepad-dso-phrase-token-v1"


def is_hex(text, low, high):
    return isinstance(text, str) and low <= len(text) <= high and set(text.lower()) <= HEX


def lower_hex(text, low, high):
    if not is_hex(text, low, high):
        raise ValueError("Malformed hexadecimal value in the pairing exchange")
    return text.lower().encode()


def commitment(client_nonce):
    return hashlib.sha256(COMMIT_CONTEXT + lower_hex(client_nonce, 32, 64)).hexdigest()


def sas_code(client_nonce, server_nonce, cert):
    message = b"\0".join((lower_hex(client_nonce, 32, 64), lower_hex(server_nonce, 32, 64), lower_hex(cert, 64, 64)))
    digest = hashlib.sha256(SAS_CONTEXT + message).digest()
    return "%06d" % (int.from_bytes(digest[:8], "big") % 1_000_000)


def pair_proof(pin, client_nonce, cert):
    message = b"\0".join((lower_hex(client_nonce, 32, 64), lower_hex(cert, 64, 64)))
    return hmac.new(pin.encode(), PROOF_CONTEXT + message, hashlib.sha256).hexdigest()


def phrase_key(text):
    """The device key named by six words, or by its 64 hexadecimal digits."""
    text = text.strip().lower()
    if is_hex(text, 64, 64):
        return bytes.fromhex(text)
    words = text.replace("-", " ").replace("_", " ").split()
    if len(words) != 6 or not all(3 <= len(w) <= 8 and w.isascii() and w.isalpha() for w in words):
        raise ValueError("Expected the six words shown on the scope under System > Remote")
    return hashlib.pbkdf2_hmac("sha256", "-".join(words).encode(), PHRASE_SALT, PHRASE_ROUNDS)


def phrase_proof(key, client_nonce, cert):
    message = b"\0".join((lower_hex(client_nonce, 32, 64), lower_hex(cert, 64, 64)))
    own = hmac.new(key, PHRASE_PROOF, hashlib.sha256).digest()
    return hmac.new(own, message, hashlib.sha256).hexdigest()


def phrase_token(key):
    return hmac.new(key, PHRASE_TOKEN, hashlib.sha256).hexdigest()


def parse_pair_uri(text):
    """makepad-scope://pair?h=HOST&p=PORT&c=PIN&fp=HEX, as strict as the scope's writer."""
    bad = ValueError("Not a Makepad scope pairing link")
    prefix = "makepad-scope://pair?"
    if len(text) > 256 or not text.isascii() or not text.startswith(prefix):
        raise bad
    fields = {}
    for part in text[len(prefix):].split("&"):
        key, sep, value = part.partition("=")
        if not sep or key not in ("h", "p", "c", "fp") or key in fields:
            raise bad
        fields[key] = value
    if len(fields) != 4:
        raise bad
    host, port, pin, fp = (fields[k] for k in ("h", "p", "c", "fp"))
    if not 1 <= len(host) <= 253 or not all(c.isalnum() or c in "-._" for c in host):
        raise bad
    if not port.isdigit() or not 1 <= int(port) <= 65535:
        raise bad
    if len(pin) != 6 or not pin.isdigit() or not is_hex(fp, 16, 64):
        raise bad
    return {"host": host, "port": int(port), "pin": pin, "fp": fp.lower()}


def connect(host, pin, port=PORT):
    """Open TLS and require the certificate to start with `pin`; None only captures it."""
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    context.minimum_version = ssl.TLSVersion.TLSv1_2
    # The identity is authenticated by the pin, or by comparing codes while pairing.
    context.check_hostname = False
    context.verify_mode = ssl.CERT_NONE
    client = http.client.HTTPSConnection(host, port, timeout=15, context=context)
    client.connect()
    fingerprint = hashlib.sha256(client.sock.getpeercert(binary_form=True)).hexdigest()
    if pin is not None:
        pin = pin.lower()
        if not is_hex(pin, 16, 64) or not hmac.compare_digest(fingerprint[:len(pin)], pin):
            client.close()
            raise ValueError("Scope certificate does not match the pairing record")
    return client, fingerprint


def post(client, path, value):
    try:
        client.request("POST", path, json.dumps(value).encode(), {"Content-Type": "application/json"})
        with client.getresponse() as response:
            body = response.read(16 * 1024)
            try:
                return response.status, json.loads(body)
            except ValueError:
                raise ValueError(f"HTTP {response.status} from the scope") from None
    finally:
        client.close()


def refused(status, reply):
    return ValueError(f"The scope refused pairing: {reply.get('error') or reply.get('status') or status}")


def token_of(reply):
    token = reply.get("token")
    if not is_hex(token, 64, 64):
        raise ValueError("The scope sent a malformed token")
    return token


def label():
    return socket.gethostname().split(".")[0][:64] or "laptop"


def pair_by_code(host, port=PORT, show=print, sleep=time.sleep):
    """Commit, reveal, then wait for Allow. Returns (certificate, token)."""
    nonce = secrets.token_hex(16)
    client, cert = connect(host, None, port)
    status, reply = post(client, "/v1/pair/start", {"label": label(), "commitment": commitment(nonce)})
    if status != 200 or reply.get("protocol") != 2:
        raise refused(status, reply)
    request = reply["request_id"]
    code = sas_code(nonce, reply["server_nonce"], cert)
    show(f"\n    Verification code:   {code[:3]} {code[3:]}\n\n"
         "Check that the scope shows the same code, then tap Allow on its screen.\n"
         "If the codes differ, tap Deny.")
    deadline = time.monotonic() + 125
    while time.monotonic() < deadline:
        # The nonce and request id can collect the token: every connection
        # must present the certificate the code was computed from.
        client, _ = connect(host, cert, port)
        status, reply = post(client, "/v1/pair/poll", {"request_id": request, "client_nonce": nonce})
        if status == 410:
            raise ValueError("Pairing was denied or expired on the scope")
        if status != 200:
            raise refused(status, reply)
        if reply.get("status") == "paired":
            return cert, token_of(reply)
        sleep(1)
    raise ValueError("Pairing expired: nobody tapped Allow on the scope")


def pair_by_qr(uri):
    link = parse_pair_uri(uri)
    # connect() compares the certificate with fp before any proof exists to send.
    client, cert = connect(link["host"], link["fp"], link["port"])
    nonce = secrets.token_hex(16)
    status, reply = post(client, "/v1/pair/qr", {
        "label": label(), "client_nonce": nonce, "proof": pair_proof(link["pin"], nonce, cert)})
    if status != 200:
        raise refused(status, reply)
    return link["host"], link["port"], cert, token_of(reply)


def pair_by_phrase(host, phrase, port=PORT):
    """Returns (certificate, token). The phrase stays here: the scope proves that it knows it."""
    key = phrase_key(phrase)
    nonce = secrets.token_hex(16)
    client, cert = connect(host, None, port)
    status, reply = post(client, "/v1/pair/phrase", {"client_nonce": nonce})
    if status != 200:
        raise refused(status, reply)
    if not hmac.compare_digest(str(reply.get("proof")).encode(), phrase_proof(key, nonce, cert).encode()):
        raise ValueError("That is not this scope's phrase, or something else answers at its address")
    return cert, phrase_token(key)


def save(config, host, cert, key, port=PORT):
    record = {"host": host, "pin": cert, "key": key}
    if port != PORT:
        record["port"] = port
    config.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    # NamedTemporaryFile creates the file readable by its owner only (0600).
    with tempfile.NamedTemporaryFile("w", dir=config.parent, delete=False) as f:
        json.dump(record, f)
    os.replace(f.name, config)
    print(f"Paired {host}. Credentials saved in {config}")


def dns_name(packet, at):
    labels, end, jumps = [], None, 0
    while True:
        length = packet[at]
        if length == 0:
            return ".".join(labels), at + 1 if end is None else end
        if length & 0xC0 == 0xC0:
            jumps += 1
            if jumps > 16:
                raise ValueError("DNS name loop")
            end = at + 2 if end is None else end
            at = struct.unpack_from("!H", packet, at)[0] & 0x3FFF
            continue
        if length & 0xC0 or len(labels) >= 64:
            raise ValueError("Bad DNS label")
        part = packet[at + 1:at + 1 + length].decode()
        # Names end up in a terminal.
        if len(part.encode()) != length or not part.isprintable():
            raise ValueError("Unprintable DNS label")
        labels.append(part)
        at += 1 + length


def dns_records(packet):
    """(owner, type, value) for the PTR, SRV, TXT and A records of a response."""
    try:
        _, flags, questions, *counts = struct.unpack_from("!6H", packet)
        if not flags & 0x8000:
            return []
        at, found = 12, []
        for _ in range(questions):
            at = dns_name(packet, at)[1] + 4
        for _ in range(sum(counts)):
            owner, at = dns_name(packet, at)
            kind, _, ttl, length = struct.unpack_from("!HHIH", packet, at)
            start, at = at + 10, at + 10 + length
            if at > len(packet):
                return []
            if not ttl:
                continue
            if kind == 12:
                found.append((owner.lower(), kind, dns_name(packet, start)[0]))
            elif kind == 33 and length > 6:
                port = struct.unpack_from("!H", packet, start + 4)[0]
                found.append((owner.lower(), kind, (port, dns_name(packet, start + 6)[0])))
            elif kind == 16:
                entries, pos = {}, start
                while pos < at:
                    size = packet[pos]
                    key, _, value = packet[pos + 1:pos + 1 + size].decode("utf-8", "replace").partition("=")
                    entries.setdefault(key, value if value.isprintable() else "")
                    pos += 1 + size
                found.append((owner.lower(), kind, entries))
            elif kind == 1 and length == 4:
                found.append((owner.lower(), kind, socket.inet_ntoa(packet[start:at])))
        return found
    except (IndexError, ValueError, struct.error):
        return []


def scopes(records):
    def first(owner, kind):
        return next((value for name, k, value in records if k == kind and name == owner.lower()), None)

    found = {}
    for owner, kind, full in records:
        if kind != 12 or owner != SERVICE or not full.lower().endswith("." + SERVICE):
            continue
        service = first(full, 33)
        if service is None:
            continue
        port, host = service
        found[full.lower()] = {"name": full[:-len(SERVICE) - 1], "host": host, "ip": first(host, 1),
                               "port": port, "model": (first(full, 16) or {}).get("model", "")}
    return [found[k] for k in sorted(found)]


def discover(timeout=1.5):
    """One mDNS PTR query asking for a unicast reply. MAKEPAD_LAN=0 keeps off the network."""
    if os.environ.get("MAKEPAD_LAN") == "0":
        return []
    query = struct.pack("!6H", 0, 0, 1, 0, 0, 0)
    for part in SERVICE.split("."):
        query += bytes([len(part)]) + part.encode()
    query += b"\0" + struct.pack("!2H", 12, 0x8001)
    records = []
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
        sock.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_TTL, 255)
        sock.sendto(query, MDNS)
        deadline = time.monotonic() + timeout
        while (left := deadline - time.monotonic()) > 0:
            sock.settimeout(left)
            try:
                packet, sender = sock.recvfrom(9000)
            except OSError:
                break
            if sender[1] == MDNS[1]:
                records += dns_records(packet)
    return scopes(records)


def describe(scope):
    return (f"{scope['name']}  {scope['host']}  {scope['ip'] or '?'}:{scope['port']}"
            f"  {scope['model']}").rstrip()


def choose_scope():
    found = discover()
    if not found:
        raise ValueError("No scope found on this network. Pass the address shown under "
                         "System > Remote: dso-ai.py pair SCOPE_IP")
    if len(found) == 1:
        print("Found " + describe(found[0]))
        return found[0]
    for number, scope in enumerate(found, 1):
        print(f"{number}. {describe(scope)}")
    answer = input("Which scope? ").strip()
    if not answer.isdigit() or not 1 <= int(answer) <= len(found):
        raise ValueError("No scope chosen")
    return found[int(answer) - 1]


def pair(args):
    if args.qr is not None:
        if args.host or args.manual or args.phrase:
            raise ValueError("--qr takes the whole address from the link")
        host, port, cert, token = pair_by_qr(args.qr)
        return save(args.config, host, cert, token, port)
    if args.manual and args.phrase:
        raise ValueError("Choose --manual or --phrase")
    if args.manual:
        if not args.host:
            raise ValueError("Usage: dso-ai.py pair --manual HOST")
        pin = input("TLS pin: ").strip().lower()
        key = getpass.getpass("Access key: ").strip().lower()
        if not is_hex(key, 32, 32):
            raise ValueError("Expected the 32 hexadecimal digits shown as Access key")
        if not is_hex(pin, 32, 64):
            raise ValueError("Expected the TLS pin shown on the scope")
        client, cert = connect(args.host, pin)
        try:
            client.request("GET", "/v1/status", headers={"Authorization": "Bearer " + key})
            with client.getresponse() as response:
                if response.status != 200:
                    raise ValueError(f"HTTP {response.status}: {response.read(16*1024).decode(errors='replace')}")
                json.loads(response.read())
        finally:
            client.close()
        return save(args.config, args.host, cert, key)
    if args.host:
        host, port = args.host, PORT
    else:
        scope = choose_scope()
        host, port = scope["ip"] or scope["host"], scope["port"]
    if args.phrase:
        phrase = os.environ.get("MAKEPAD_OTA_KEY") or getpass.getpass("Security phrase: ")
        cert, token = pair_by_phrase(host, phrase, port)
    else:
        cert, token = pair_by_code(host, port)
    save(args.config, host, cert, token, port)


def arguments():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", type=Path, default=CONFIG, help="pairing record for this scope")
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("discover", help="list the scopes on this network")
    p = sub.add_parser("pair", help="pair with a scope; you allow it on its touchscreen")
    p.add_argument("host", nargs="?", help="address; omit to discover")
    p.add_argument("--qr", metavar="LINK", help="the makepad-scope:// link from the scope's QR code")
    p.add_argument("--manual", action="store_true", help="type the TLS pin and access key shown on the scope")
    p.add_argument("--phrase", action="store_true",
                   help="use the scope's six-word security phrase (MAKEPAD_OTA_KEY, or typed)")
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
    return parser.parse_args()


def main():
    args = arguments()
    if args.command == "discover":
        for scope in discover():
            print(describe(scope))
        return
    if args.command == "pair":
        return pair(args)
    record = json.loads(args.config.read_text())
    host, pin, key = (record[k] for k in ("host", "pin", "key"))
    path = "/v1/" + args.command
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
    client, _ = connect(host, pin, record.get("port", PORT))
    try:
        client.request(method, path, body, headers)
        with client.getresponse() as response:
            if response.status != 200:
                raise ValueError(f"HTTP {response.status}: {response.read(16*1024).decode(errors='replace')}")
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
    except KeyboardInterrupt:
        sys.exit(130)
    except (ValueError, OSError, KeyError, http.client.HTTPException) as error:
        sys.exit(str(error))
