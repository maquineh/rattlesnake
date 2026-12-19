#!/usr/bin/env python3
"""Teste opcional com uma cópia temporária de uma distribuição oficial do Keycloak."""
import json
import os
import secrets
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager
from html.parser import HTMLParser
from http.cookiejar import CookieJar, DefaultCookiePolicy
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.parse import urlencode, urlsplit
from urllib.request import HTTPCookieProcessor, ProxyHandler, Request, build_opener


def address():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return f"http://127.0.0.1:{sock.getsockname()[1]}"


def port(url):
    return str(urlsplit(url).port)


def fixture(app, password, web_secret, service_secret):
    return {
        "realm": "lab", "enabled": True,
        "roles": {"client": {"api": [{"name": "admin"}]}},
        "clients": [
            {"clientId": "web", "publicClient": False, "secret": web_secret,
             "redirectUris": [app + "/auth/callback"], "standardFlowEnabled": True,
             "attributes": {"pkce.code.challenge.method": "S256"}},
            {"clientId": "api", "bearerOnly": True},
            {"clientId": "worker", "publicClient": False, "secret": service_secret,
             "standardFlowEnabled": False, "serviceAccountsEnabled": True,
             "optionalClientScopes": ["reports:read"],
             "protocolMappers": [
                 {"name": "subject", "protocol": "openid-connect",
                  "protocolMapper": "oidc-sub-mapper",
                  "config": {"access.token.claim": "true"}},
                 {"name": "aud-api", "protocol": "openid-connect",
                  "protocolMapper": "oidc-audience-mapper",
                  "config": {"included.client.audience": "api", "access.token.claim": "true"}},
                 {"name": "roles-api", "protocol": "openid-connect",
                  "protocolMapper": "oidc-usermodel-client-role-mapper",
                  "config": {"usermodel.clientRoleMapping.clientId": "api",
                             "claim.name": "resource_access.api.roles", "multivalued": "true",
                             "jsonType.label": "String", "access.token.claim": "true"}},
             ]},
        ],
        "clientScopes": [
            {"name": "reports:read", "protocol": "openid-connect",
             "attributes": {"include.in.token.scope": "true"}},
        ],
        "users": [
            {"username": "alice", "enabled": True, "firstName": "Alice", "lastName": "Teste",
             "email": "alice@example.invalid", "emailVerified": True,
             "credentials": [{"type": "password", "value": password, "temporary": False}]},
            {"username": "service-account-worker", "enabled": True,
             "serviceAccountClientId": "worker", "clientRoles": {"api": ["admin"]}},
        ],
    }


@contextmanager
def process(args, env):
    with subprocess.Popen(args, env=env, stdout=subprocess.DEVNULL) as child:
        try:
            yield child
        finally:
            child.terminate()
            try:
                child.wait(timeout=10)
            except subprocess.TimeoutExpired:
                child.kill()


def ready(client, child, url):
    for _ in range(150):
        if child.poll() is not None:
            raise RuntimeError("Processo encerrou durante a inicialização")
        try:
            with client.open(url, timeout=2):
                return
        except (URLError, TimeoutError):
            time.sleep(0.5)
    raise RuntimeError("Serviço local não iniciou")


class LoginForm(HTMLParser):
    action = None

    def handle_starttag(self, tag, attrs):
        fields = dict(attrs)
        if tag == "form" and fields.get("id") == "kc-form-login":
            self.action = fields.get("action")


def check(client, app, issuer, password, service_secret):
    form = LoginForm()
    with client.open(app + "/auth/login", timeout=10) as page:
        form.feed(page.read().decode())
    assert form.action and form.action.startswith(issuer + "/login-actions/")
    data = urlencode({"username": "alice", "password": password}).encode()
    login = Request(form.action, data=data, headers={"Origin": issuer.split("/realms/")[0]})
    with client.open(login, timeout=10) as result:
        assert result.geturl() == app + "/me", "O login não chegou a /me"
        assert json.load(result)["sub"]
    logout = Request(app + "/auth/logout", data=b"", headers={"Origin": app})
    with client.open(logout, timeout=10) as result:
        assert result.status == 204
    print("OK • Keycloak, cliente confidencial, formulário, PKCE, sessão e logout local")

    for scope, expected in [("", 403), ("reports:read", 200)]:
        fields = {"grant_type": "client_credentials", "client_id": "worker",
                  "client_secret": service_secret}
        if scope:
            fields["scope"] = scope
        data = urlencode(fields).encode()
        with client.open(issuer + "/protocol/openid-connect/token", data, timeout=10) as result:
            token = json.load(result)["access_token"]
        req = Request(app + "/api/admin", headers={"Authorization": "Bearer " + token})
        try:
            with client.open(req, timeout=10) as result:
                status = result.status
        except HTTPError as exc:
            status = exc.code
            exc.close()
        assert status == expected, f"Esperava {expected}, recebeu {status} em /api/admin"
    print("OK • Keycloak, JWT de serviço, audience, escopo e papel de cliente")


def run(binary, distribution):
    app, kc = address(), address()
    while app == kc:
        kc = address()
    issuer = kc + "/realms/lab"
    password, web_secret, service_secret = [secrets.token_urlsafe(32) for _ in range(3)]
    # O Keycloak pode marcar cookies como Secure em loopback. O teste limita
    # todos os destinos aos dois servidores efêmeros deste processo.
    class LocalOnly(ProxyHandler):
        handler_order = 100

        def http_request(self, req):
            if not req.full_url.startswith((app + "/", kc + "/")):
                raise ValueError("Destino fora do laboratório")
            return req

        https_request = http_request

    jar = CookieJar(DefaultCookiePolicy(secure_protocols=("https", "http")))
    client = build_opener(LocalOnly({}), HTTPCookieProcessor(jar))
    env = {k: v for k, v in os.environ.items() if not k.startswith(("OIDC_", "KC_", "KCRAW_"))}
    env.update(NO_PROXY="127.0.0.1", no_proxy="127.0.0.1")
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / "keycloak"
        shutil.copytree(distribution, root, ignore=shutil.ignore_patterns("data", "logs"))
        folder = root / "data/import"
        folder.mkdir(parents=True)
        realm = fixture(app, password, web_secret, service_secret)
        (folder / "lab-realm.json").write_text(json.dumps(realm), encoding="utf-8")
        args = [root / "bin/kc.sh", "start-dev", "--http-host=127.0.0.1",
                "--http-port=" + port(kc), "--db=dev-file", "--import-realm"]
        with process(args, env) as server:
            ready(client, server, issuer + "/.well-known/openid-configuration")
            with process([os.path.abspath(binary), port(app)], dict(
                env, OIDC_ISSUER=issuer, OIDC_REDIRECT_URI=app + "/auth/callback",
                OIDC_CLIENT_ID="web", OIDC_CLIENT_SECRET=web_secret, OIDC_API_AUDIENCE="api",
                OIDC_ALLOW_HTTP_LOOPBACK="1",
            )) as demo:
                ready(client, demo, app + "/")
                check(client, app, issuer, password, service_secret)


if __name__ == "__main__":
    if len(sys.argv) != 3 or not __debug__:
        sys.exit("Uso: python3 tests/keycloak.py BINARIO DIRETORIO_KEYCLOAK_LIMPO (sem -O)")
    run(sys.argv[1], sys.argv[2])
