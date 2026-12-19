#!/usr/bin/env python3
"""Teste de ponta a ponta do exemplo OIDC com um emissor local e chaves efêmeras."""
import base64
import hashlib
import http.client
import json
import os
import re
import secrets
import select
import socket
import subprocess
import sys
import threading
import time
from http.cookies import SimpleCookie
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlencode, urlsplit

from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import padding, rsa


def b64(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode("ascii")


def number(value):
    return b64(value.to_bytes((value.bit_length() + 7) // 8, "big"))


def compact(data):
    return b64(json.dumps(data, separators=(",", ":")).encode())


def jwt(key, claims, typ="JWT", kid="lab"):
    header = {"alg": "RS256", "typ": typ, "kid": kid}
    message = f"{compact(header)}.{compact(claims)}"
    signature = key.sign(message.encode(), padding.PKCS1v15(), hashes.SHA256())
    return f"{message}.{b64(signature)}"


def single(fields, name):
    values = fields.get(name, [])
    assert len(values) == 1 and values[0], f"Campo ausente ou repetido em {name}"
    return values[0]


class Provider(BaseHTTPRequestHandler):
    """Fluxo Authorization Code de um cliente público. O usuário fictício é alice."""

    def log_message(self, *args):
        pass  # Não imprimir códigos, state ou credenciais.

    def send_json(self, payload, status=200):
        body = json.dumps(payload).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        server = self.server
        issuer = server.issuer
        url = urlsplit(self.path)
        if url.path == "/realms/lab/.well-known/openid-configuration":
            self.send_json({
                "issuer": issuer,
                "authorization_endpoint": issuer + "/authorize",
                "token_endpoint": issuer + "/token",
                "jwks_uri": issuer + "/keys",
                "scopes_supported": ["openid", "profile", "email", "reports:read"],
                "response_types_supported": ["code"],
                "subject_types_supported": ["public"],
                "id_token_signing_alg_values_supported": ["RS256"],
                "grant_types_supported": ["authorization_code"],
                "token_endpoint_auth_methods_supported": ["none"],
                "code_challenge_methods_supported": ["S256"],
            })
        elif url.path == "/realms/lab/keys":
            public = server.key.public_key().public_numbers()
            encryption = server.enc_key.public_key().public_numbers()
            self.send_json({"keys": [{
                "kty": "RSA", "alg": "RSA-OAEP", "use": "enc", "kid": "lab-enc",
                "n": number(encryption.n), "e": number(encryption.e),
            }, {
                "kty": "RSA", "alg": "RS256", "use": "sig", "kid": "lab",
                "n": number(public.n), "e": number(public.e),
            }]})
        elif url.path == "/realms/lab/authorize":
            fields = parse_qs(url.query, keep_blank_values=True)
            assert single(fields, "response_type") == "code"
            assert single(fields, "client_id") == "web"
            assert single(fields, "redirect_uri") == server.redirect
            assert "openid" in single(fields, "scope").split()
            assert single(fields, "code_challenge_method") == "S256"
            challenge = single(fields, "code_challenge")
            assert re.fullmatch(r"[A-Za-z0-9_-]{43}", challenge)
            nonce, state = single(fields, "nonce"), single(fields, "state")
            code = secrets.token_urlsafe(24)
            server.codes[code] = (challenge, nonce)
            self.send_response(302)
            self.send_header("Location", server.redirect + "?" + urlencode({"code": code, "state": state}))
            self.end_headers()
        else:
            self.send_error(404)

    def do_POST(self):
        if self.path != "/realms/lab/token":
            return self.send_error(404)
        server = self.server
        server.exchanges += 1
        form = parse_qs(self.rfile.read(int(self.headers["Content-Length"])).decode())
        assert single(form, "client_id") == "web"
        assert single(form, "grant_type") == "authorization_code"
        assert single(form, "redirect_uri") == server.redirect
        code = single(form, "code")
        if code not in server.codes:
            return self.send_json({"error": "invalid_grant"}, 400)
        challenge, nonce = server.codes.pop(code)
        verifier = single(form, "code_verifier")
        assert re.fullmatch(r"[A-Za-z0-9._~-]{43,128}", verifier)
        assert b64(hashlib.sha256(verifier.encode()).digest()) == challenge
        now = int(time.time())
        claims = {"iss": server.issuer, "sub": "alice", "aud": "web",
                  "nonce": nonce, "iat": now, "exp": now + 300}
        if server.mode == "nonce":
            claims["nonce"] = secrets.token_urlsafe(24)
        if server.mode == "expired":
            claims.update(iat=now - 600, exp=now - 300)
        if server.mode == "future":
            claims["iat"] = now + 120
        if server.mode == "aud":
            claims["aud"] = "other-client"
        if server.mode == "azp":
            claims["azp"] = "other-client"
        if server.mode == "iss":
            claims["iss"] = "https://other.invalid/realms/lab"
        access = secrets.token_urlsafe(32)
        if server.mode in ("with-hash", "wrong-hash"):
            # RS256 usa a metade esquerda de SHA-256 para o vínculo com o access token.
            bound = access if server.mode == "with-hash" else secrets.token_urlsafe(32)
            claims["at_hash"] = b64(hashlib.sha256(bound.encode("ascii")).digest()[:16])
        server.id_token = jwt(server.key, claims)
        self.send_json({"id_token": server.id_token, "access_token": access,
                        "token_type": "Bearer", "expires_in": 300})


def request(port, path, expected, headers=(), method="GET"):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=8)
    try:
        conn.putrequest(method, path)
        for name, value in headers:
            conn.putheader(name, value)
        if method == "POST":
            conn.putheader("Content-Length", "0")
        conn.endheaders()
        result = conn.getresponse()
        body = result.read()
        label = f"{method} {urlsplit(path).path}"
        assert result.status in expected, f"{label} esperava {expected}, recebeu {result.status}"
        if urlsplit(path).path.startswith(("/auth/", "/me", "/api/")):
            policies = result.headers.get_all("Cache-Control", [])
            directives = {d.strip().lower() for p in policies for d in p.split(",")}
            assert "no-store" in directives, f"{label} {result.status} sem Cache-Control: no-store"
        return result.headers, body
    finally:
        conn.close()


def cookie(headers):
    for field in headers.get_all("Set-Cookie", []):
        for name, value in SimpleCookie(field).items():
            if value.value and value["max-age"] != "0":
                assert value["httponly"] and value["samesite"].lower() == "lax"
                assert value.value.count(".") != 2, "O cookie não deve transportar JWT"
                return ("Cookie", f"{name}={value.value}")
    raise AssertionError("Faltou cookie de fluxo ou sessão")


def browser(server, port, origin):
    def start():
        login, _ = request(port, "/auth/login", (302, 303))
        url = urlsplit(login["Location"])
        assert login["Location"].startswith(server.issuer + "/authorize?")
        result, _ = request(server.server_port, url.path + "?" + url.query, (302,))
        assert result["Location"].startswith(server.redirect + "?")
        return cookie(login), result["Location"][len(origin):]

    def complete():
        flow, target = start()
        result, _ = request(port, target, (302, 303), [flow])
        assert result["Location"] in ("/me", origin + "/me")
        session = cookie(result)
        assert session[1].split("=", 1)[1] != flow[1].split("=", 1)[1]
        exchanged = server.exchanges
        request(port, target, (400, 401), [flow])
        assert server.exchanges == exchanged, "O callback foi reutilizado"
        _, body = request(port, "/me", (200,), [session])
        assert json.loads(body)["sub"] == "alice"
        assert server.id_token.encode() not in body
        return session

    request(port, "/me", (401,))
    _, target = start()
    request(port, target, (400, 401))
    assert server.exchanges == 0, "Código trocado sem vínculo com o navegador"
    for case in ("state", "iss", "duplicate-code", "duplicate-state"):
        flow, target = start()
        bad = parse_qs(urlsplit(target).query)
        if case == "state":
            bad["state"] = [secrets.token_urlsafe(32)]
        elif case == "iss":
            bad["iss"] = ["https://other.invalid/realms/lab"]
        else:
            # Mesmo dois valores iguais tornam a seleção ambígua.
            field = case.removeprefix("duplicate-")
            bad[field].append(single(bad, field))
        request(port, "/auth/callback?" + urlencode(bad, doseq=True), (400, 401), [flow])
        assert server.exchanges == 0, f"Código trocado antes de validar {case}"
    for server.mode in ("nonce", "expired", "future", "aud", "azp", "iss", "wrong-hash"):
        flow, target = start()
        count = server.exchanges
        request(port, target, (400, 401), [flow])
        assert server.exchanges == count + 1
        request(port, "/me", (401,), [flow])

    server.mode = "with-hash"
    session = complete()
    request(port, "/api/profile", (401,), [session])
    request(port, "/me", (401,), [session, ("Authorization", "Bearer invalido")])
    request(port, "/auth/logout", (400, 403), [session], "POST")
    request(port, "/auth/logout", (400, 403), [session, ("Origin", "https://other.invalid")], "POST")
    request(port, "/me", (200,), [session])
    request(port, "/auth/logout", (204,), [session, ("Origin", origin)], "POST")
    request(port, "/me", (401,), [session])
    server.mode = "valid"
    session = complete()
    time.sleep(2.2)
    request(port, "/me", (401,), [session])
    print("OK • login, PKCE, cookie, callback, ID token, expiração, uso único, logout, no-store e isolamento")


def api(server, port):
    now = int(time.time())
    claims = {"iss": server.issuer, "aud": "api", "iat": now, "exp": now + 300, "sub": "alice",
              "scope": "profile reports:read", "resource_access": {"api": {"roles": ["admin"]}}}

    def bearer(token):
        return ("Authorization", "Bearer " + token)

    def check(token, status, path="/api/admin"):
        _, body = request(port, path, (status,), [bearer(token)])
        assert token.encode() not in body

    def sign(**updates):
        return jwt(server.key, {**claims, **updates}, typ="at+jwt")

    request(port, "/api/profile", (401,))
    check(sign(), 200, "/api/profile")
    check(sign(), 200)
    check(jwt(server.key, {**claims, "typ": "Bearer"}), 200)
    check(sign(aud=["api", "other"]), 200)
    for changes in [
        {"iss": "https://other.invalid"},
        {"aud": "web"},
        {"exp": now - 300, "iat": now - 600},
        {"iat": now + 120},
        {"nbf": now + 120},
        {"cnf": {"jkt": "bound"}},
        {"typ": "ID"},
        {"typ": "Refresh"},
        {"sub": ""},
    ]:
        check(sign(**changes), 401)
    for field in ("iss", "aud", "exp", "sub"):
        missing = {k: v for k, v in claims.items() if k != field}
        check(jwt(server.key, missing, typ="at+jwt"), 401)
    check(jwt(server.key, claims, typ="at+jwt", kid="unknown"), 401)
    check(jwt(server.enc_key, claims, typ="at+jwt", kid="lab-enc"), 401)
    other = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    check(jwt(other, claims, typ="at+jwt"), 401)
    check(server.id_token, 401)
    check(jwt(server.key, {**claims, "typ": "ID"}), 401)
    check("invalido", 401)
    token = bearer(sign())
    request(port, "/api/profile", (400, 401), [token, token])
    check(sign(scope="profile"), 403)
    check(sign(resource_access={"other": {"roles": ["admin"]}},
               realm_access={"roles": ["admin"]}), 403)
    print("OK • Bearer JWT, JWKS, assinatura, claims, audience, escopo e papel do cliente")


def run(binary):
    with socket.socket() as reserve:
        reserve.bind(("127.0.0.1", 0))
        port = reserve.getsockname()[1]
    origin = f"http://127.0.0.1:{port}"
    with ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server:
        server.issuer = f"http://127.0.0.1:{server.server_port}/realms/lab"
        server.redirect = origin + "/auth/callback"
        server.key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        server.enc_key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        server.codes = {}
        server.exchanges = 0
        env = {k: v for k, v in os.environ.items() if not k.startswith("OIDC_")}
        env.update(OIDC_ISSUER=server.issuer, OIDC_REDIRECT_URI=server.redirect,
                   OIDC_CLIENT_ID="web", OIDC_API_AUDIENCE="api", OIDC_ALLOW_HTTP_LOOPBACK="1",
                   OIDC_SESSION_TTL="2", NO_PROXY="localhost,127.0.0.1", no_proxy="localhost,127.0.0.1")
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            with subprocess.Popen([os.path.abspath(binary), str(port)], env=env, stdout=subprocess.PIPE) as app:
                try:
                    assert select.select([app.stdout], [], [], 15)[0], "Aplicação não iniciou"
                    assert app.stdout.readline().decode().strip() == origin, "URL inicial inesperada"
                    browser(server, port, origin)
                    api(server, port)
                finally:
                    app.terminate()
                    try:
                        app.wait(timeout=3)
                    except subprocess.TimeoutExpired:
                        app.kill()
        finally:
            server.shutdown()


if __name__ == "__main__":
    if len(sys.argv) != 2 or not __debug__:
        sys.exit("Uso: python3 tests/oidc.py CAMINHO_DO_BINARIO (sem -O)")
    run(sys.argv[1])
