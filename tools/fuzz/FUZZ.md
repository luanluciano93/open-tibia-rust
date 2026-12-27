# open_tibia_rust_fuzz — Protocol Fuzzer

Ferramenta de fuzzing para o parser C2S do servidor Open Tibia Rust. Envia
pacotes TCP malformados e observa o servidor procurando por **panics**,
**hangs**, e **respostas inconsistentes**.

> **Aviso:** nunca aponte este fuzzer contra a instância de produção.
> Use uma instância dedicada (VM, container, ou cópia local) em
> `127.0.0.1:7173`.

---

## Motivação

A sessão 10 (live client testing) expôs sete bugs de protocolo que só
apareceram com bytes reais na rede:

- `0xEE` byte shift
- `0x6D` com um byte extra
- `0x77` tier condicional
- `0x8F` ordem de leitura variant/payload
- `0xD5` campo `protection_charm` fantasma
- `0xE5` clamping de índices
- `0xF6` tier condicional

O padrão comum: **parsers que leem bytes de mais ou de menos quando o
cliente envia uma combinação inesperada de flags**. Esse é exatamente o
tipo de bug que fuzzing encontra — enviando milhares de combinações de
bytes por segundo e observando onde o servidor reage mal.

---

## Estratégia

Três modos complementares (`--mode dumb|opcode|mutation|mix`):

| Modo | O que envia | Acha |
|------|------------|------|
| `dumb` | bytes totalmente aleatórios, 1–8192 bytes | bugs no framing externo e dispatcher de opcodes |
| `opcode` | opcode válido + corpo aleatório | bugs dentro dos handlers individuais (off-by-one, leitura além do buffer) |
| `mutation` | pacote do corpus com 1–4 mutações (flip, remove, swap, insert, interesting value) | regressões em pacotes quase-válidos (o tipo que causou o 0xEE shift) |
| `mix` | alterna os três | recomendado para runs longos |

Cada input é enviado em uma conexão nova (sem login HTTP/XTEA — o alvo é
o parser pré-login). Ouve até `--timeout-ms` pela resposta, depois
reclassifica:

| Situação | Oráculo |
|----------|---------|
| Servidor responde (mesmo com erro) | OK |
| Servidor fecha a conexão sem responder | OK (framing inválido) |
| Timeout esperando resposta | Salva em `corpus/timeouts/` + probe de liveness |
| Probe falha após timeout | **CRASH** — servidor morreu, salva em `corpus/crashes/` e aborta |
| Connect TCP falha | **CRASH** — servidor já estava morto |

---

## Uso

### Build

```bash
cd tools/fuzz
cargo build --release
```

### Smoke test (sem servidor)

```bash
cargo run --release -p open_tibia_rust_fuzz -- --dry-run --iterations 20
```

Imprime 20 payloads gerados em hex (sem conectar).

### Run básico

```bash
# 1. Suba uma instância dedicada de Open Tibia Rust em outro terminal.
cd ../..
cargo run --release -- --config config.lua

# 2. Em outro terminal, dispare o fuzzer.
cd tools/fuzz
cargo run --release -- \
  --host 127.0.0.1 \
  --port 7173 \
  --iterations 10000 \
  --mode mix \
  --seed 0xDEADBEEF \
  --corpus-dir corpus/
```

### Run determinístico (reproduzir um crash)

Cada crash salvo em `corpus/crashes/*.json` contém o `rng_seed` e o
`iteration` que o produziu. Para reproduzir:

```bash
cargo run --release -- \
  --seed <rng_seed_do_json> \
  --iterations <iteration+1> \
  --concurrency 1
```

### Run longo (overnight)

```bash
cargo run --release -- \
  --iterations 0 \
  --mode mix \
  --concurrency 4 \
  --corpus-dir corpus/
# Ctrl+C para parar; relatório final no stdout.
```

---

## Layout do corpus

```
tools/fuzz/corpus/
├── seeds/       # inputs válidos para alimentar o modo mutation
│   └── *.bin   # (opcional) payloads capturados do TibiaTrace
├── crashes/    # inputs que mataram o servidor
│   ├── <ts>_<opcode>_<hash>.bin
│   └── <ts>_<opcode>_<hash>.json   # metadata
└── timeouts/   # inputs que travaram o servidor >= --timeout-ms
    ├── *.bin
    └── *.json
```

Cada `.json` tem:

```json
{
  "mode": "mutation",
  "rng_seed": 3735928559,
  "iteration": 4217,
  "opcode": 238,
  "len": 42,
  "reason": "timeout | server_dead_after_timeout | connect_failed: …",
  "server_stderr_tail": null
}
```

---

## Integração com as outras ferramentas

| Ferramenta | Relação |
|------------|--------|
| `tools/test_harness/` | Quando um crash é minimizado, converta em um YAML case em `tools/test_harness/cases/fuzz/*.yaml` para virar regressão gate. |
| `tools/stress_test/` | `stress_test` emula players válidos; `fuzz` emula **clientes hostis**. São complementares — rode os dois em CI noturno para cobrir load + robustez. |
| TibiaTrace | Exporte packets capturados em `.oxr` para `seeds/` e use `--mode mutation`. |

---

## Alimentando o corpus a partir de TibiaTrace

```bash
# Pseudo — adaptar ao formato OXR real
python tools/trace_to_seeds.py captura.oxr tools/fuzz/corpus/seeds/
```

O formato `.oxr` está documentado em `TibiaTrace/src/SessionRecorder/`. Cada
frame C2S já decriptado pode ser escrito como um `.bin` em `seeds/`
diretamente — sem header extra. O gerador em modo `mutation` pega
aleatoriamente e muta.

---

## Expected findings / roadmap

Quando rodar pela primeira vez contra o servidor atual, esperamos descobrir:

1. **Opcodes válidos sem `min_length` check** — o parser lê N bytes mas
   o buffer tem N-1. Se qualquer `.expect("read u8")` estiver em
   `server/parse.rs` em vez de um `bail!`, temos um panic.
2. **Reads condicionais encadeados** — padrão similar ao `0xEE`/`0x77`,
   onde uma flag condiciona o próximo byte. Muito provável em
   `MarketCreateOffer` e `ApplyImbuement`.
3. **Allocação baseada em tamanho do cliente** — `Vec::with_capacity(n)`
   onde `n` vem do pacote sem clamp. Um cliente hostil pode pedir
   `u32::MAX` e OOMar o servidor.
4. **Strings sem bound** — `read_string()` confiando no u16 de tamanho.
   Se o u16 > bytes restantes, `.unwrap()` entra em pânico.

Cada finding deve virar:

- Fix em `src/rust/server/parse.rs` usando `bail!` em vez de `unwrap/expect`.
- Test case em `tools/test_harness/cases/negative/fuzz_<n>.yaml`.
- Entry em `plan.md` com link pro commit.

---

## Limitações conhecidas

- **Sem crypto**: fuzzer não faz handshake XTEA/RSA. Para fuzzar o path
  pós-login (a maioria dos opcodes), seria preciso um "mock client" que
  completa o handshake e *depois* envia lixo. Fase 2.
- **Sem memory oracle**: não medimos RSS do servidor. Trivial adicionar
  via `sysinfo` crate, mas por enquanto detectamos só panics + hangs.
- **Sem minimização**: quando um crash é encontrado, o input bruto é
  salvo. Uma ferramenta de delta-debugging (`cargo-afl` style) seria útil
  para reduzir o input ao mínimo reproduzível.
- **Alvo Windows friendly**: o probe de liveness usa só TCP connect; não
  tentamos ler o stderr do processo do servidor porque o servidor em
  produção é um binário separado.

---

## Integração CI futura

```yaml
# .github/workflows/fuzz-nightly.yml (sketch)
fuzz:
  runs-on: ubuntu-latest
  steps:
    - run: cargo build --release -p open-tibia-rust -p open_tibia_rust_fuzz
    - run: ./target/release/open-tibia-rust --config config.lua &
    - run: sleep 5
    - run: ./target/release/open_tibia_rust_fuzz --iterations 100000 --corpus-dir tools/fuzz/corpus
    - uses: actions/upload-artifact@v4
      with:
        name: fuzz-crashes
        path: tools/fuzz/corpus/crashes/
```

Gate: falha se `corpus/crashes/` tiver qualquer arquivo novo no final.
