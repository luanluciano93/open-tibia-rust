# Setup: rodando Canary C++ localmente para cross-validation

Este guia descreve como o ambiente foi configurado na sessão de cross-validation
(16/abr/2026) para gravar goldens do harness contra o servidor oracle em C++.

## Ambiente encontrado (sem setup necessário)

Já existia um Canary C++ pré-compilado e funcional em:

```
../canary-cpp/
```

Contém:
- `canary.exe` (23 MB, protocolo 15.24, versão 3.2.0)
- DLLs de dependências (abseil, argon2, fmt, crypto, curl, mariadb, protobuf,
  lua51, metrics, etc.)
- `data/` + `data-otservbr-global/` (datapacks completos)
- `config.lua` configurado para MySQL `summer2025` em `127.0.0.1:3306`
  (mesmo schema que o Rust usa)
- `start.sh` — loop de restart com logs em `logs/`

**Nenhum build foi necessário.** Se por acaso o binário desaparecer, o README
do Canary descreve o build via vcpkg + CMake + Visual Studio build tools.

## Pré-requisitos locais (já instalados)

| Serviço | Porta | Processo |
|---------|-------|----------|
| MySQL 8.x (ou MariaDB) | 3306 | `mysqld_usbwv8.exe` |
| Apache (XAMPP/Laragon) | 80 (`0.0.0.0:80`) | `httpd_usbwv8.exe` |
| nginx/WSL-relay | 80 (`127.0.0.1:80`) | `wslrelay.exe` (pode conflitar — ver abaixo) |
| Znote AAC | `/logintoken.php` | hospedado no Apache |

### Descoberta importante do ambiente

**Porta 80 tem DOIS servidores**:
- `httpd_usbwv8.exe` em `0.0.0.0:80` (Apache do XAMPP) — serve o AAC Znote
- `wslrelay.exe` em `127.0.0.1:80` (relay do WSL2) — serve nginx default

Usar `http://127.0.0.1/logintoken.php` pega o relay WSL e retorna **404**.
Usar `http://192.168.56.1/logintoken.php` (IP do adaptador VirtualBox/WSL)
pega o Apache corretamente e retorna o JSON de login.

**Solução adotada**: `LOGIN_URL=http://192.168.56.1/logintoken.php`.

### Conta de teste

Conta `th_testbot@test.local` / senha `test` já existe no DB `summer2025` com
5 characters prontos:

| Character | Vocation | Level | Uso |
|-----------|----------|-------|-----|
| th_walker | (none)   | 100 | walk/movement cases |
| th_door_user | Knight | 100 | item interaction |
| th_item_tester | Knight | 100 | inventory/container |
| th_chatter | Knight | 100 | chat cases |
| th_combat | Knight | 100 | combat cases |

## Rodando o Canary

```bash
cd ../canary-cpp
./canary.exe 2>&1 | tee logs/canary_$(date +%Y%m%d_%H%M%S).log &
```

Aguarde ~20 s para o servidor subir completamente e abrir `0.0.0.0:7171` e
`0.0.0.0:7173`. Validar com:

```bash
netstat -ano | grep -E ":7173|:7171"
```

Espera-se ver dois `LISTENING` no PID do `canary.exe`.

### Conflito com porta 7171

Ambos Canary e o `wslrelay.exe` escutam em 7171 (Canary em `0.0.0.0:7171` e
wslrelay em `127.0.0.1:7171`). Windows permite essa coexistência porque as
interfaces são distintas, mas conexões para `127.0.0.1:7171` vão para o
wslrelay. Isso não afeta o harness porque:

- Login é via HTTP (porta 80)
- Conexão de jogo é em 7173, onde só o Canary escuta

## Rodando os goldens contra Canary

```bash
cd tools/test_harness
./scripts/record_against_canary.sh
```

O script:
1. Itera os 32 casos combinatoriais (commit `128d06d`)
2. Para cada um roda `test_harness record --login-url http://192.168.56.1/logintoken.php --game-port 7173 --account th_testbot@test.local --password test`
3. Salva em `goldens-canary/<path>.golden.json`
4. Sleep 2 s entre casos para evitar rate-limit

## Limitação descoberta

Os 32 YAMLs usam talkactions **específicas do Rust** que não existem no Canary:

| Talkaction | Onde |
|-----------|------|
| `/test_teleport x,y,z` | bootstrap (`start_at`) + cases 60/61/62/54 |
| `/test_cleanup_monsters <radius>` | bootstrap de combat/* e outros |
| `/test_spawn_rat_near [dist]` | combat/20-25 |
| `/test_set_storage <k> <v>` | quest_boss/* |
| `/test_bosstiary_unlock <race_id>` | quest_boss/01-04 |
| `/test_populate_rewards <item> <n> <slots>` | quest_boss/05-07 |
| `/test_give_wrapable_item ...` | ui_modals/21 |

Quando o Canary recebe esses comandos ele trata como **mensagem de chat normal**
(pois começa com `/` e o player é GM/tutor). Isso significa:

- Walks/chat/inventory genéricos vão gerar packets semelhantes em ambos os
  servidores (comparáveis)
- Cases que dependem de `start_at` bootstrap (teleport para posição deterministíca
  + cleanup de monstros) vão gravar contra Canary com o player **na posição de
  spawn do character**, não na posição desejada. Isso causará divergência massiva
  nos packets subsequentes

Estratégia: gravar ambos lados com o mesmo YAML (que já é feito); classificar
no diff como **"ambiente diverge"** quando o player estava em posição diferente.

## Passos para completar validação

1. [x] Iniciar Canary, gravar 32 goldens → `goldens-canary/`
2. [ ] Parar Canary (`kill <PID>` ou fechar terminal)
3. [ ] Iniciar servidor Rust: `cd <raiz-do-repo> && cargo run --release -- --config config.lua`
4. [ ] Gravar os mesmos 32 goldens → `goldens-rust/` (mesmo script, trocando `OUTPUT_DIR=goldens-rust`)
5. [ ] Rodar `python3 tools/test_harness/scripts/compare_rust_vs_canary.py`
6. [ ] Ler `tools/test_harness/CROSS_VALIDATION.md`

## Blockers conhecidos (se algo quebrar)

- **Canary não sobe**: checar `logs/` por erro de DB. Canary exige
  `summer2025` populado com schema + dados. `config.lua` define credenciais.
- **Login 404**: conferir que `http://192.168.56.1/logintoken.php` responde 200
  com body JSON. Se IP mudou (reboot, docker restart), usar
  `ipconfig | grep IPv4` e atualizar `LOGIN_URL`.
- **Rate limit / timeouts**: aumentar `TIMEOUT_SEC=120`, aumentar sleep entre
  casos.
- **Divergência absurda em cases com bootstrap**: esperado — ver "Limitação
  descoberta" acima. Não é bug de protocolo.
