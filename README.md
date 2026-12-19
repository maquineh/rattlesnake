# Rattlesnake

Microframework HTTP experimental em [Rattle](https://github.com/anthropics/rattle), inspirado no [Sinatra](https://github.com/sinatra/sinatra). Cada rota combina um verbo, um caminho e uma função. O servidor local usa TCP da biblioteca padrão.

```rust
#![dialect(Rust)]

use rattlesnake::{App, text};

fn main() {
    let mut app = App::new();
    app.get("/ola/:nome", |req| {
        let nome = req.param("nome").unwrap_or("mundo");
        text(format!("Olá, {}!", nome))
    });
    app.run(4567).expect("Falha ao iniciar o servidor");
}
```

## Rode a demonstração

A forma mais rápida de testar o projeto usa o Cargo com Rust 1.85 ou superior. Não há dependências externas de execução. Os caminhos abaixo partem da raiz deste repositório.

```sh
cargo run --locked --offline
```

Em outro terminal, envie as requisições abaixo. O primeiro comando devolve `Olá, Raphael!`.

```sh
curl -i http://127.0.0.1:4567/ola/Raphael
curl -i 'http://127.0.0.1:4567/busca?q=Rattle+HTTP'
curl -i --data-binary 'Mensagem de teste' http://127.0.0.1:4567/echo
curl -i -X OPTIONS http://127.0.0.1:4567/health
```

Para escolher outra porta, use `cargo run -- 8080`. O valor `0` solicita uma porta livre ao sistema. A primeira linha impressa mostra o endereço. Encerre com Ctrl+C.

O código da aplicação fica em [demo/src/main.rt](demo/src/main.rt). Altere as rotas ali e reinicie o processo. O Cargo usa [um adaptador de desenvolvimento](compat/build.rs) que copia os fontes para a pasta de compilação e retira as anotações específicas do Rattle. Os corpos das funções são compartilhados. Essa execução usa a biblioteca padrão de Rust e não verifica contratos.

## Defina uma rota

```rust
app.get("/pedidos/:id", |req| {
    let id = req.param("id").unwrap_or("");
    let modo = req.query("modo").unwrap_or("resumo");
    text(format!("Pedido {} em modo {}", id, modo))
});
```

| Recurso | Comportamento |
| --- | --- |
| Registro | `get`, `post`, `put`, `patch`, `delete`, `head`, `options` e `route` para outros verbos. Use funções ou closures sem captura. |
| Ordem | A primeira rota compatível vence. Registre `/usuarios/me` antes de `/usuarios/:id` se quiser priorizá-la. A barra final conta. |
| Caminho | `:id` captura um segmento não vazio. `*resto` captura a parte final, inclusive barras internas. O cadastro rejeita nomes vazios ou repetidos e curingas fora do fim. |
| Parâmetros | `req.param("id")` e `req.query("id")` são independentes. A primeira ocorrência da query vence. A decodificação é única e `+` vira espaço apenas na query. |
| Dados | `method()`, `path()`, `header("X-Id")`, `bytes()` e `body()`. O caminho mantém a codificação original, sem a query. O corpo textual retorna `None` para UTF-8 inválido. |
| Resposta | `text`, `html` e `json` aceitam texto. Use `.with_status(201)`. `json` recebe JSON já serializado. `json_string` codifica uma string com aspas e escapes. `html` não escapa valores. |
| Protocolo | `HEAD` usa a rota explícita ou reaproveita `GET`. `OPTIONS` automático responde com `204` e `Allow`. Uma rota ausente gera `404`, um verbo incompatível gera `405` com `Allow`. |
| Teste local | `app.handle("GET", "/ola/Ana")` despacha sem abrir socket. Para um corpo, use `Request::new(...)`, `with_body(...)` e `app.dispatch(req)`. A supressão de conteúdo em `HEAD` ocorre no transporte. |

Os filtros recebem os parâmetros já resolvidos. Um filtro `before` pode encerrar o processamento com `Some(resposta)`. Os filtros `after` rodam na ordem de registro, inclusive em interrupções, 404 e 405. Erros de leitura e de formato que impedem a criação da requisição são tratados antes dos filtros.

```rust
app.before(|req| {
    if req.path() == "/manutencao" {
        return Some(text("Em manutenção").with_status(503));
    }
    None
});
app.after(|_, res| {
    res.set_header("X-Framework", "Rattlesnake");
});
app.not_found(|_| text("Rota inexistente"));
```

## Testes

```sh
make test
make lint
```

O primeiro alvo usa Cargo e Python 3 em ambiente POSIX. Ele executa os testes unitários e inicia a demonstração em porta efêmera para os testes de rede. O segundo usa Clippy e rustfmt. Consulte [VALIDACAO.md](VALIDACAO.md) para reproduzir os testes com AnTT e o build nativo com Bazel.

## Alcance da versão 0.1.0

Use em laboratório com clientes de confiança. O projeto original classifica o Rattle como prévia de pesquisa sem auditoria de segurança e desaconselha uso em produção. A compilação nativa completa deste projeto ainda está pendente.

O servidor escuta em `127.0.0.1`, processa uma conexão por vez e faz uma resposta por conexão. Um cliente lento pode atrasar os demais. O protocolo implementado é um subconjunto de HTTP/1.0 e HTTP/1.1 com alvo iniciado em `/`, corpo delimitado por `Content-Length`, até 1 MiB de corpo, até 16 KiB de cabeçalhos incluindo a linha inicial, 100 campos e alvo de até 8 KiB. O prazo de leitura é de 5 segundos. Não há TLS, keep-alive, streaming, transferência chunked ou suporte a multipart. O exemplo de eco aceita texto UTF-8.

Este projeto é independente da Anthropic e do Sinatra.
