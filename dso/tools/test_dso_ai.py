"""Offline tests of dso-ai.py: no network, no scope."""
import importlib.util
import os
from pathlib import Path
import struct
import sys
import unittest
from unittest import mock

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("dso_ai", Path(__file__).with_name("dso-ai.py"))
dso = importlib.util.module_from_spec(spec)
spec.loader.exec_module(dso)

CLIENT = "000102030405060708090a0b0c0d0e0f"
SERVER = "f0e0d0c0b0a090807060504030201000"
CERT = "a1b2c3d4e5f607180000000000000000000000000000000000000000000000ff"
OTHER = "0" * 64
# The Rust test `dso_ai_py_vectors` asserts these against makepad_device_pair.
COMMITMENT = "bf0b083cd60281ef42f5234ff66599ae4ffb03057014fb0f8ea2f7175d7decf4"
CODE = "340170"
PROOF = "ea24f63beabda66115dc0fadc296eef2a37a34cc2e740e226272fe9c5706fdd7"
# The Rust tests of the scope's device_key assert these.
PHRASE = "abacus-ability-above-absorb-zoology-zucchini"
PHRASE_TOKEN = "b648472e3e865002076b1947506cb4fd05efcf1130f9561b1703c4548b97f7d4"
PHRASE_PROOF = "fc553cf982a8c7bf27dfdeac4c95ca8318b807ed98a840ba81f692ba8105f245"
URI = "makepad-scope://pair?h=192.0.2.7&p=5560&c=482917&fp=a1b2c3d4e5f60718"


class Scope:
    """Stands in for dso.HTTPSConnection: each connection presents the next certificate."""

    def __init__(self, certs, replies):
        self.certs, self.replies, self.sent = list(certs), list(replies), []

    def __call__(self, host, port, **_):
        scope = self
        cert = self.certs.pop(0)

        class Connection:
            sock = mock.Mock(getpeercert=mock.Mock(return_value=cert))

            def connect(self):
                pass

            def request(self, method, path, body, headers):
                scope.sent.append(path)

            def getresponse(self):
                status, body = scope.replies.pop(0)
                reply = mock.MagicMock(status=status, read=mock.Mock(return_value=body))
                reply.__enter__.return_value = reply
                return reply

            def close(self):
                pass

        return Connection()


def certificate(name):
    der = name.encode()
    return der, dso.hashlib.sha256(der).hexdigest()


class Pairing(unittest.TestCase):
    def test_vectors_match_the_rust_implementation(self):
        self.assertEqual(dso.commitment(CLIENT), COMMITMENT)
        self.assertEqual(dso.sas_code(CLIENT, SERVER, CERT), CODE)
        self.assertEqual(dso.sas_code(CLIENT.upper(), SERVER, CERT.upper()), CODE)
        self.assertEqual(dso.pair_proof("482917", CLIENT, CERT), PROOF)
        self.assertNotEqual(dso.sas_code(CLIENT, SERVER, OTHER), CODE)
        with self.assertRaises(ValueError):
            dso.sas_code("abcd", SERVER, CERT)

    def test_pair_link_is_parsed_strictly(self):
        self.assertEqual(dso.parse_pair_uri(URI),
                         {"host": "192.0.2.7", "port": 5560, "pin": "482917", "fp": "a1b2c3d4e5f60718"})
        for old, new in [("p=5560", "p=0"), ("p=5560", "p=65536"), ("c=482917", "c=48291"),
                         ("fp=a1b2c3d4e5f60718", "fp=a1b2"), ("h=192.0.2.7", "h=a/b"),
                         ("&p=5560", ""), ("&p=5560", "&p=5560&x=1"), ("makepad-scope:", "other:")]:
            with self.assertRaises(ValueError, msg=new):
                dso.parse_pair_uri(URI.replace(old, new))

    def test_qr_pairing_sends_nothing_to_another_certificate(self):
        scope = Scope([b"not the scope"], [])
        with mock.patch.object(dso.http.client, "HTTPSConnection", scope):
            with self.assertRaisesRegex(ValueError, "certificate"):
                dso.pair_by_qr(URI)
        self.assertEqual(scope.sent, [])

    def test_qr_pairing_proves_to_the_named_certificate(self):
        der, cert = certificate("scope")
        scope = Scope([der], [(200, b'{"status":"paired","token":"' + b"ab" * 32 + b'"}')])
        with mock.patch.object(dso.http.client, "HTTPSConnection", scope):
            host, port, seen, token = dso.pair_by_qr(URI.replace("a1b2c3d4e5f60718", cert[:32]))
        self.assertEqual((host, port, seen, token), ("192.0.2.7", 5560, cert, "ab" * 32))
        self.assertEqual(scope.sent, ["/v1/pair/qr"])

    def test_phrase_vectors_and_spellings(self):
        key = dso.phrase_key(PHRASE)
        self.assertEqual(key, dso.phrase_key("  Abacus ability_ABOVE - absorb  zoology zucchini\n"))
        self.assertEqual((dso.phrase_token(key), dso.phrase_proof(key, CLIENT, CERT)), (PHRASE_TOKEN, PHRASE_PROOF))
        self.assertEqual(dso.phrase_key("AB" * 32), b"\xab" * 32)
        for bad in ("", "abacus ability above absorb zoology", "ab" * 31, PHRASE + "-zone", "1 2 3 4 5 6"):
            with self.assertRaises(ValueError, msg=bad):
                dso.phrase_key(bad)

    def test_phrase_pairing_trusts_only_a_scope_that_proves_it(self):
        der, cert = certificate("scope")
        good = dso.phrase_proof(dso.phrase_key(PHRASE), CLIENT, cert)
        relayed = dso.phrase_proof(dso.phrase_key(PHRASE), CLIENT, OTHER)
        for proof in (good, relayed, None):
            scope = Scope([der], [(200, dso.json.dumps({"proof": proof}).encode())])
            with mock.patch.object(dso.http.client, "HTTPSConnection", scope), \
                    mock.patch.object(dso.secrets, "token_hex", return_value=CLIENT):
                if proof == good:
                    self.assertEqual(dso.pair_by_phrase("192.0.2.7", PHRASE), (cert, PHRASE_TOKEN))
                else:
                    with self.assertRaisesRegex(ValueError, "not this scope's phrase"):
                        dso.pair_by_phrase("192.0.2.7", PHRASE)
            self.assertEqual(scope.sent, ["/v1/pair/phrase"])

    def test_poll_refuses_a_changed_certificate_before_revealing(self):
        der, _ = certificate("scope")
        other, _ = certificate("in the middle")
        start = b'{"protocol":2,"request_id":"' + b"1" * 32 + b'","server_nonce":"' + SERVER.encode() + b'"}'
        for certs, replies, sent in [
            ([der, other], [(200, start)], ["/v1/pair/start"]),
            ([der, der, other], [(200, start), (200, b'{"status":"waiting"}')],
             ["/v1/pair/start", "/v1/pair/poll"]),
        ]:
            scope = Scope(certs, replies)
            with mock.patch.object(dso.http.client, "HTTPSConnection", scope):
                with self.assertRaisesRegex(ValueError, "certificate"):
                    dso.pair_by_code("192.0.2.7", show=lambda _: None, sleep=lambda _: None)
            self.assertEqual(scope.sent, sent)

    def test_code_pairing_shows_the_code_and_collects_the_token(self):
        der, cert = certificate("scope")
        start = b'{"protocol":2,"request_id":"' + b"1" * 32 + b'","server_nonce":"' + SERVER.encode() + b'"}'
        scope = Scope([der] * 3, [(200, start), (200, b'{"status":"waiting"}'),
                                  (200, b'{"status":"paired","token":"' + b"cd" * 32 + b'"}')])
        shown = []
        with mock.patch.object(dso.http.client, "HTTPSConnection", scope), \
                mock.patch.object(dso.secrets, "token_hex", return_value=CLIENT):
            paired = dso.pair_by_code("192.0.2.7", show=shown.append, sleep=lambda _: None)
        self.assertEqual(paired, (cert, "cd" * 32))
        code = dso.sas_code(CLIENT, SERVER, cert)
        self.assertIn(f"{code[:3]} {code[3:]}", shown[0])


def name(text):
    return b"".join(bytes([len(p)]) + p.encode() for p in text.split(".")) + b"\0"


def record(owner, kind, data):
    return name(owner) + struct.pack("!HHIH", kind, 1, 120, len(data)) + data


class Discovery(unittest.TestCase):
    def packet(self, instance):
        full = f"{instance}.{dso.SERVICE}"
        host = "makepad-scope-a1b2.local"
        return struct.pack("!6H", 0, 0x8400, 0, 4, 0, 0) + b"".join([
            record(dso.SERVICE, 12, name(full)),
            record(full, 33, struct.pack("!3H", 0, 0, 5560) + name(host)),
            record(full, 16, b"\x0dmodel=DHO924S"),
            record(host, 1, bytes([192, 0, 2, 7])),
        ])

    def test_reads_an_announcement(self):
        packet = self.packet("Makepad Scope A1B2")
        self.assertEqual(dso.scopes(dso.dns_records(packet)), [{
            "name": "Makepad Scope A1B2", "host": "makepad-scope-a1b2.local",
            "ip": "192.0.2.7", "port": 5560, "model": "DHO924S"}])
        for cut in range(len(packet)):
            dso.scopes(dso.dns_records(packet[:cut]))
        self.assertEqual(dso.dns_records(self.packet("bad\x1bname")), [])

    def test_lan_off_touches_no_socket(self):
        with mock.patch.dict(os.environ, {"MAKEPAD_LAN": "0"}), \
                mock.patch.object(dso.socket, "socket", side_effect=AssertionError("network used")):
            self.assertEqual(dso.discover(), [])


if __name__ == "__main__":
    unittest.main()
