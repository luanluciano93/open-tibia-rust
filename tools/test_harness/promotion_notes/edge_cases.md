# edge_cases — coincident-MATCH promotion notes

Escopo desta nota: 3 casos do bucket `edge_cases/` que apareciam como MATCH
na run v3 do scoreboard mas eram **coincidentes** — ambos os servidores
ignoravam o input adversarial de forma idêntica, então um golden vazio
batia com uma replay vazia. Isso viola a regra primordial registrada em
`tools/test_harness/SCOREBOARD.md` ("MATCH ≠ behavioral correctness").

## Casos reescritos

Todos os 3 YAMLs abaixo foram reestruturados para atacar um alvo real
PRIMEIRO, produzir tráfego não-vazio em ambas as paths, e só então
exercitar a condição adversarial. O resultado esperado é que a nova
versão gere um golden NÃO-vazio de ambos os lados — transformando um
MATCH coincidente em uma verificação de comportamento real.

### 1. `cases/edge_cases/10_attack_creature_id_zero.yaml`

**Antes:** único `Attack cid=0` sem alvo instalado → ambos ignoram.

**Depois:**
1. `Attack cid=900001` (placeholder — live creature cid)
2. `wait 150ms` para o swing começar
3. `Attack cid=0` — o teste real: cancela o ataque instalado
4. `wait 400ms` para capturar o `0xA3 CancelTarget`

O caso agora valida que os dois servidores emitem `0xA3 CancelTarget(0)`
no cancel path, em vez de só provar "ambos ignoraram um pacote inválido".

### 2. `cases/edge_cases/11_follow_self.yaml`

**Antes:** único `Follow cid=0` sem follow target instalado → ambos
ignoram (golden vazio dos dois lados).

**Depois:**
1. `Follow cid=900001` (placeholder — live creature cid)
2. `wait 150ms` para o autowalk iniciar
3. `Follow cid=0` — o teste real: cancela o follow ativo
4. `wait 400ms` para capturar a resposta

Agora valida o "stop following" branch simétrico nos dois servidores.

### 3. `cases/edge_cases/15_close_container_invalid_cid.yaml`

**Antes:** único `CloseContainer cid=255` com a tabela de containers do
player vazia → ambos ignoram.

**Depois:**
1. `UseItem [65535, 3, 0] sprite_id=1988` — abre a backpack equipada
   (mesmo padrão do `cases/31_container_open_first_backpack.yaml`),
   servidor aloca `cid=0` e emite `0x6E OpenContainer`.
2. `wait 200ms` para o open ack.
3. `CloseContainer cid=0` — fecha o container real, ambos emitem
   `0x6F CloseContainer(0)` ack.
4. `wait 100ms` para o close ack.
5. `CloseContainer cid=255` — o teste real: idempotência de um cid
   inválido emitido **depois** do close legítimo, quando o player já
   não tem containers abertos.
6. `wait 400ms` final.

Agora a YAML força ambos os servidores a passar por um close path
legítimo antes da verificação adversarial, então se o Rust emitir um
`0x6F` espúrio em resposta ao `cid=255` (como a auditoria v3 sugere), a
divergência aparece de verdade no diff em vez de ficar escondida atrás
de dois goldens vazios.

## Zero novas talkactions

Vantagem destas 3 promoções: **nenhum código Lua novo foi criado**.
As 3 reescritas são puramente sobre ordem de ações no próprio YAML:

- Caso 10 e 11 reusam o placeholder `creature_id: 900001` já
  estabelecido em `cases/combat/04_cancel_attack.yaml` e
  `cases/edge_cases/31_attack_then_cancel_mid_swing.yaml`.
- Caso 15 reusa o padrão `use_item pos=[65535, 3, 0] sprite_id=1988`
  já estabelecido em `cases/31_container_open_first_backpack.yaml` e
  `cases/32_container_close.yaml` para abrir a backpack equipada.

Nenhuma talkaction nova em `data/scripts/talkactions/gm/`, nenhum
seed SQL novo, nenhum normalizer novo em `diff.rs`.

## Instrução de re-gravação

Após o refactor do `Arc<RwLock<Map>>`, regravar **somente** estes 3
YAMLs no `scripts/record_all.sh` (ou equivalente):

```bash
./scripts/run.sh record cases/edge_cases/10_attack_creature_id_zero.yaml
./scripts/run.sh record cases/edge_cases/11_follow_self.yaml
./scripts/run.sh record cases/edge_cases/15_close_container_invalid_cid.yaml
```

Isso atualiza os 3 goldens em `goldens/edge_cases/` sem tocar em
mais nada do pipeline. Depois rodar `replay-all` e checar o diff
destes 3 casos especificamente.

## Caveat — creature_id determinístico (casos 10/11)

Os casos 10 e 11 dependem de um `creature_id` específico na hora da
gravação. O placeholder `900001` segue a mesma convenção dos casos
combat/04 e edge_cases/31 já existentes, e exige que o operador da
gravação substitua pelo `cid` real de uma criatura spawnada perto do
`th_combat` antes de rodar `record`.

Se isso se mostrar frágil no próximo ciclo de gravação, o fix correto
é **uma futura sessão** introduzir uma talkaction de spawn
determinístico (e.g. `/test_spawn_rat_near` que spawna uma criatura
com cid conhecido e pinned) e atualizar estes YAMLs para usá-la.
Enquanto isso não existe, os casos 10 e 11 ficam como **BLOCKED
parcial** — a reestruturação do YAML resolve o "coincident MATCH"
sintaticamente, mas a gravação continua dependendo de substituição
manual de cid (igual aos outros casos de combat).

O caso 15 **não** tem esse caveat — a backpack equipada em slot 3 é
um estado determinístico garantido por qualquer GM char recém-criado
pelo seed SQL, sem necessidade de spawn externo.

## Rastreamento no scoreboard

Os 3 casos continuam listados em
`tools/test_harness/SCOREBOARD.md` seção "Casos atuais com MATCH
coincidente (não-confiáveis)" até que a próxima run registre os
novos goldens. Após o re-record, mover as 3 entradas para uma nova
seção "Promovidos — run v4" com o delta de MATCH/DIVERGE observado,
e editar o rodapé da v3 para apontar aqui.

## Resumo dos arquivos tocados nesta promoção

- `tools/test_harness/cases/edge_cases/10_attack_creature_id_zero.yaml`
  (reescrito)
- `tools/test_harness/cases/edge_cases/11_follow_self.yaml`
  (reescrito)
- `tools/test_harness/cases/edge_cases/15_close_container_invalid_cid.yaml`
  (reescrito)
- `tools/test_harness/promotion_notes/edge_cases.md` (novo — este arquivo)

Nada mais.
