#!/usr/bin/env python3
"""Testes HTTP do exemplo. Uso: python3 tests/http.py CAMINHO_DO_BINARIO"""

from contextlib import ExitStack
import json
import os
import re
import queue
import socket
import subprocess
import sys
import threading
import time


def startup_port(stream):
    lines = queue.Queue()
    threading.Thread(target=lambda: lines.put(stream.readline(1025)), daemon=True).start()
    try:
        data = lines.get(timeout=8)
    except queue.Empty as exc:
        raise TimeoutError("O servidor não anunciou a porta em 8 segundos") from exc
    if not data.endswith(b"\n") or len(data) > 1024:
        raise RuntimeError(f"Endereço ausente ou inválido: {data!r}")
    line = data.splitlines()[0]
    match = re.fullmatch(rb"http://127\.0\.0\.1:(\d{1,5})", line)
    if not match or not 0 < int(match[1]) <= 65535:
        raise RuntimeError(f"Endereço inesperado: {line!r}")
    return int(match[1])


def exercise(port):
    cases = 0

    def check(route, expected, headers="", body=b"", fragmented=False):
        nonlocal cases
        head = f"{route} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n{headers}\r\n"
        with socket.create_connection(("127.0.0.1", port), timeout=5) as conn:
            frame = head.encode("ascii")
            if fragmented:
                for part in (frame[:-2], frame[-2:-1], frame[-1:] + body[:1], body[1:]):
                    conn.sendall(part)
                    time.sleep(0.015)
            else:
                conn.sendall(frame + body)
            conn.shutdown(socket.SHUT_WR)
            with conn.makefile("rb") as wire:
                raw = wire.read()

        block, sep, payload = raw.partition(b"\r\n\r\n")
        lines = block.decode("latin-1").split("\r\n")
        status = re.match(r"HTTP/1\.[01] (\d{3})\b", lines[0])
        if not sep or not status or int(status[1]) not in expected:
            raise AssertionError(f"{route} esperava {expected}, recebeu {raw[:160]!r}")
        fields = {}
        for line in lines[1:]:
            key, value = line.split(":", 1)
            fields[key.lower()] = value.strip()
        assert fields["x-content-type-options"] == "nosniff"
        assert fields["x-frame-options"] == "DENY"
        assert fields["referrer-policy"] == "no-referrer"
        assert "frame-ancestors 'none'" in fields["content-security-policy"]
        if route.startswith("HEAD ") or status[1] in ("204", "304"):
            assert not payload, f"{route} retornou corpo indevido"
        elif "content-length" in fields:
            assert int(fields["content-length"]) == len(payload), route
        if status[1] == "304":
            assert "content-length" not in fields, route
        # Erros de leitura HTTP antecedem os filtros. O conflito de métodos já
        # ocorre dentro da aplicação e deve receber os mesmos cabeçalhos.
        if status[1] not in ("400", "413", "417", "431", "501") or route == "POST /itens/42":
            assert fields.get("x-content-type-options") == "nosniff", route
            assert fields.get("referrer-policy") == "no-referrer", route
            assert fields.get("x-frame-options") == "DENY", route
            assert re.fullmatch(r"\d+\.\d{6}", fields["x-runtime"]), route
        if "/itens/" not in route:
            assert "x-item-filter" not in fields, route
        cases += 1
        return fields, payload

    _, home = check("GET /", [200])
    assert home == b"Rattlesnake"
    fields, payload = check("GET /busca?q=aspas%22+e+%26&q=2", [200])
    assert json.loads(payload) == {"q": 'aspas" e &'}
    assert fields["x-framework"] == "Rattlesnake"
    _, payload = check("GET /docs/manual/um%20item", [200])
    assert payload == b"manual/um item"
    _, payload = check("HEAD /sem-rota", [404])
    check("HEAD /ola/%00", [400])
    check("GET /ola/%2f", [400])
    headers, greeting = check("GET /ola/Jo%C3%A3o?x=1", [200])
    assert greeting.decode() == "Olá, João!"
    head, _ = check("HEAD /ola/Jo%C3%A3o?x=1", [200])
    assert head["content-length"] == headers["content-length"] == str(len(greeting))
    health, payload = check("GET /health", [200])
    assert health["content-type"].split(";")[0] == "application/json"
    assert json.loads(payload) == {"ok": True}

    about, page = check("GET /sobre", [200])
    metadata, _ = check("HEAD /sobre", [200])
    assert page and metadata["content-length"] == about["content-length"] == str(len(page))
    match = 'If-None-Match: "sobre-v1"\r\n'
    fresh, _ = check("GET /sobre", [304], match)
    fresh_head, _ = check("HEAD /sobre", [304], match)
    stale, updated = check("GET /sobre", [200], 'If-None-Match: "antiga"\r\n')
    assert updated == page
    for fields in (about, metadata, fresh, fresh_head, stale):
        assert fields["etag"] == '"sobre-v1"'
        assert fields["cache-control"] == "public, max-age=60"

    found, item = check("GET /itens/42", [200])
    assert item == b"Item 42"
    invalid, _ = check("GET /itens/0", [422])
    check("POST /itens/42", [405], "Content-Length: 0\r\n")
    override = "X-HTTP-Method-Override: DELETE\r\n"
    via_header, deleted = check("POST /itens/42", [200], override + "Content-Length: 0\r\n")
    form = b"_method=DELETE"
    form_headers = "Content-Type: application/x-www-form-urlencoded\r\n"
    form_headers += f"Content-Length: {len(form)}\r\n"
    via_form, removed = check("POST /itens/42", [200], form_headers, form)
    assert deleted == removed == b"DELETE 42"
    for fields in (found, invalid, via_header, via_form):
        assert fields.get("x-item-filter") == "yes"
    check("POST /itens/42", [400], "X-HTTP-Method-Override: PUT\r\n" + form_headers, form)

    data = "ação\r\n🐍".encode()
    _, echoed = check("POST /echo", [200], f"Content-Length: {len(data)}\r\n", data)
    assert echoed == data
    _, echoed = check("POST /echo", [200], f"Content-Length: {len(data)}\r\n", data, True)
    assert echoed == data
    large = b"x" * 1048576
    _, echoed = check("POST /echo", [200], f"Content-Length: {len(large)}\r\n", large)
    assert echoed == large
    check("POST /echo", [415], "Content-Length: 1\r\n", b"\xff")
    check("POST /echo", [400], "Content-Length: 10\r\n", b"short")
    check("POST /echo", [417], "Expect: 100-continue\r\n")
    check("POST /echo", [400], "Content-Length: 0\r\nTransfer-Encoding: chunked\r\n")
    check("GET /", [431], "X-Long: " + "a" * 16384 + "\r\n")
    check("GET /", [431], "X-Test: a\r\n" * 100)
    wrong, _ = check("GET /echo", [405])
    assert {m.strip() for m in wrong["allow"].split(",")} in ({"POST"}, {"POST", "OPTIONS"})
    options, _ = check("OPTIONS /ola/Ana", [204])
    assert {m.strip() for m in options["allow"].split(",")} == {"GET", "HEAD", "OPTIONS"}
    check("GET /inexistente", [404])
    check("GET /ola/%GG", [400])
    check("POST /echo", [400], "Content-Length: 0\r\nContent-Length: 0\r\n")
    check("POST /echo", [413], "Content-Length: 1048577\r\n")
    check("POST /echo", [400, 501], "Transfer-Encoding: chunked\r\n", b"0\r\n\r\n")
    check("GET /health", [200])
    address = ("127.0.0.1", port)
    with ExitStack() as stack:
        slow = []
        for _ in range(3):
            conn = stack.enter_context(socket.create_connection(address, timeout=2))
            conn.sendall(b"GET /health HTTP/1.1\r\n")
            slow.append(conn)
        check("GET /health", [200])
        fourth = stack.enter_context(socket.create_connection(address, timeout=2))
        fourth.sendall(b"GET /health HTTP/1.1\r\n")
        pending = stack.enter_context(socket.create_connection(address, timeout=2))
        pending.sendall(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n")
        pending.settimeout(0.2)
        try:
            pending.recv(1)
            raise AssertionError("Quinta conexão atendida antes de liberar um worker")
        except socket.timeout:
            pass
        slow[0].sendall(b"Host: localhost\r\n\r\n")
        pending.settimeout(2)
        assert pending.makefile("rb").readline().startswith(b"HTTP/1.1 200")
        for conn in slow[1:] + [fourth]:
            conn.sendall(b"Host: localhost\r\n\r\n")
        for conn in slow + [fourth]:
            assert conn.makefile("rb").readline().startswith(b"HTTP/1.1 200")
    cases += 5
    while cases < 120:
        check("GET /health", [200])
    with socket.create_connection(address, timeout=2) as conn:
        raw = conn.makefile("rb").read()
        assert raw.startswith(b"HTTP/1.1 429"), raw
        assert b"X-Content-Type-Options: nosniff" in raw
        retry = re.search(rb"Retry-After: (\d+)", raw)
        assert retry and 1 <= int(retry[1]) <= 60
    cases += 1
    print(f"OK • {cases} conexões HTTP passaram")


if __name__ == "__main__":
    if len(sys.argv) != 2 or not __debug__:
        sys.exit("Use python3 tests/http.py CAMINHO_DO_BINARIO sem a opção -O")
    with subprocess.Popen([os.path.abspath(sys.argv[1]), "0"], stdout=subprocess.PIPE) as proc:
        try:
            exercise(startup_port(proc.stdout))
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=2)
            except subprocess.TimeoutExpired:
                proc.kill()
