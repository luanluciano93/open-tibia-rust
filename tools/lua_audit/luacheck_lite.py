#!/usr/bin/env python3
"""
luacheck_lite.py — scanner sintatico Lua em regex puro (sem deps externas).

Detecta:
  1. Unused local variables          (unused_local)
  2. Variable shadowing              (shadowing)
  3. Global write (sem `local`)      (global_write)
  4. Long functions (>100 linhas)    (long_function)
  5. Many params (>5)                (many_params)
  6. Magic numbers em condicionais   (magic_number)
  7. Duplicated code blocks (>=10 linhas identicas) (duplicate_block)

Uso:
  python3 luacheck_lite.py --dir data/scripts
  python3 luacheck_lite.py --dir data-otservbr-global/scripts --top 20
  python3 luacheck_lite.py --dir data --kind unused_local,shadowing
  python3 luacheck_lite.py --dir data --ignore-files false_positives.txt

Saida:
  tools/lua_audit/luacheck_findings.json
  stdout: resumo por categoria + top arquivos
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
from collections import defaultdict
from pathlib import Path
from typing import Dict, Iterable, List, Set, Tuple


# ---------------------------------------------------------------------------
# Constantes
# ---------------------------------------------------------------------------

LUA_KEYWORDS: Set[str] = {
    "and", "break", "do", "else", "elseif", "end", "false", "for",
    "function", "goto", "if", "in", "local", "nil", "not", "or",
    "repeat", "return", "then", "true", "until", "while",
}

# Globals "legítimos" exportados/conhecidos (Canary + Lua stdlib).
# Write nestes nomes NAO conta como global_write.
KNOWN_GLOBALS: Set[str] = {
    # Lua stdlib
    "print", "pairs", "ipairs", "tostring", "tonumber", "type", "pcall",
    "xpcall", "error", "assert", "require", "dofile", "loadfile", "load",
    "loadstring", "next", "select", "rawequal", "rawget", "rawset", "rawlen",
    "setmetatable", "getmetatable", "unpack", "collectgarbage", "_G", "_ENV",
    "_VERSION", "math", "string", "table", "io", "os", "debug", "coroutine",
    "bit32", "bit",
    # Canary exports mais comuns
    "Game", "Player", "Creature", "Monster", "Npc", "Item", "Container",
    "Tile", "Position", "Combat", "Condition", "CombatArea", "Spell",
    "Action", "TalkAction", "MoveEvent", "CreatureEvent", "GlobalEvent",
    "EventCallback", "Weapon", "ItemType", "MonsterType", "House", "Town",
    "Party", "Guild", "Vocation", "Group", "NetworkMessage", "ModalWindow",
    "configManager", "configKeys", "CONST_ME", "CONST_ANI", "CONST_SLOT",
    "ITEM_", "MESSAGE_", "TEXTCOLOR_", "PlayerStorageKeys", "Storage",
    "RETURNVALUE_", "SKILL_", "STAT_", "CONDITION_", "COMBAT_",
    "SPEECH_", "VOCATION_", "CREATURETYPE_", "SLOTP_", "SLOT_",
    "TALKTYPE_", "FIGHTMODE_", "CHANNELEVENT_", "BESTY_", "PREY_",
    "WHEEL_", "FORGE_", "CHARM_", "IMBUEMENT_",
    "addEvent", "stopEvent", "broadcastMessage", "getWorldTime",
    "getReturnMessage", "isInArray", "LMM", "Bank", "Result",
    "Lib", "Modules", "AAC", "Znote", "VIP", "Houses",
    # Alguns tests/harness commonly used
    "tprint", "test", "Log",
}

# Magic numbers que NAO sao "magic" (sao claramente literals ok).
ALLOWED_LITERALS: Set[str] = {"0", "1", "-1", "2", "10", "100", "1000"}

# Extensoes
LUA_EXT = ".lua"

# Limites
LONG_FUNC_THRESHOLD = 100
MANY_PARAMS_THRESHOLD = 5
DUP_BLOCK_MIN_LINES = 10


# ---------------------------------------------------------------------------
# Utilidades
# ---------------------------------------------------------------------------

def lineno(text: str, pos: int) -> int:
    """Numero da linha (1-based) para uma posicao em `text`."""
    return text.count("\n", 0, pos) + 1


def strip_strings_and_comments(src: str) -> str:
    """
    Substitui strings e comentarios por espacos (preservando newlines) para
    que regex que buscam identificadores/padroes nao facam match dentro deles.
    Cobertura: -- line comments, --[[ ]] long comments, "..." '...' strings,
    [[ ]] long strings. Nao cobre 100% edge cases (ex: [==[ ]==]), mas
    suficiente para analise estatica leve.
    """
    out: List[str] = []
    i, n = 0, len(src)
    while i < n:
        c = src[i]
        # long comment --[[ ... ]]
        if c == "-" and i + 3 < n and src[i:i + 4] == "--[[":
            end = src.find("]]", i + 4)
            if end < 0:
                # consume rest
                out.append(re.sub(r"[^\n]", " ", src[i:]))
                break
            out.append(re.sub(r"[^\n]", " ", src[i:end + 2]))
            i = end + 2
            continue
        # line comment --
        if c == "-" and i + 1 < n and src[i + 1] == "-":
            end = src.find("\n", i)
            if end < 0:
                out.append(" " * (n - i))
                break
            out.append(" " * (end - i))
            i = end
            continue
        # long string [[ ... ]]
        if c == "[" and i + 1 < n and src[i + 1] == "[":
            end = src.find("]]", i + 2)
            if end < 0:
                out.append(re.sub(r"[^\n]", " ", src[i:]))
                break
            out.append(re.sub(r"[^\n]", " ", src[i:end + 2]))
            i = end + 2
            continue
        # short string "..." or '...'
        if c == '"' or c == "'":
            quote = c
            j = i + 1
            while j < n and src[j] != quote:
                if src[j] == "\\" and j + 1 < n:
                    j += 2
                    continue
                if src[j] == "\n":
                    break
                j += 1
            out.append(re.sub(r"[^\n]", " ", src[i:j + 1]))
            i = j + 1
            continue
        out.append(c)
        i += 1
    return "".join(out)


# ---------------------------------------------------------------------------
# Checks
# ---------------------------------------------------------------------------

LOCAL_DECL_RE = re.compile(
    r"(?m)(?P<indent>^[ \t]*)local\s+(?P<names>[A-Za-z_][\w,\s]*?)\s*"
    r"(?:=|(?=\n)|(?=;)|(?=--))"
)

FUNCTION_DECL_RE = re.compile(
    r"(?m)^\s*(?:local\s+)?function\s+(?:[\w\.\:]+)?\s*\(([^)]*)\)"
)

ANON_FUNCTION_RE = re.compile(r"function\s*\(([^)]*)\)")

ASSIGN_RE = re.compile(
    r"(?m)^[ \t]*(?P<lhs>[A-Za-z_]\w*(?:\s*,\s*[A-Za-z_]\w*)*)\s*="
)

# Condicionais com magic numbers: if x > 42 then / while x < 99 do
MAGIC_COND_RE = re.compile(
    r"(?m)\b(?:if|elseif|while|until)\b[^\n]*?"
    r"(?P<op>[<>]=?|==|~=)\s*(?P<num>-?\d+(?:\.\d+)?)"
)

# Declaracao de local simples com name capture (sem comma)
SINGLE_LOCAL_RE = re.compile(
    r"(?m)^[ \t]*local\s+([A-Za-z_]\w*)\b"
)


def check_unused_locals(src_clean: str) -> List[dict]:
    """
    Parse locals `local X = ...` ou `local X, Y = ...` e procurar uso
    subsequente de cada nome. False-positives: variaveis com prefixo `_`
    (convencao Lua para intencionalmente nao usado) sao ignoradas.
    """
    findings: List[dict] = []
    for m in LOCAL_DECL_RE.finditer(src_clean):
        names_raw = m.group("names")
        # Limpar: dividir por virgula, tirar espacos
        names = [n.strip() for n in names_raw.split(",")]
        decl_end = m.end()
        rest = src_clean[decl_end:]
        for name in names:
            if not name or not re.match(r"^[A-Za-z_]\w*$", name):
                continue
            if name.startswith("_"):
                continue
            if name in LUA_KEYWORDS:
                continue
            # Usage search APOS a declaracao
            if not re.search(r"\b" + re.escape(name) + r"\b", rest):
                findings.append({
                    "type": "unused_local",
                    "name": name,
                    "line": lineno(src_clean, m.start()),
                })
    return findings


def check_shadowing(src_clean: str) -> List[dict]:
    """
    Detecta shadowing simples: `local X` declarado em escopo interno
    (dentro de `function/do/for/while/repeat/if`) quando o mesmo nome ja
    existe em escopo externo.

    Implementacao: scan linear com stack de escopos. Cada scope e um set
    de nomes. Push em keywords de abertura, pop em `end/until`.
    """
    findings: List[dict] = []
    scope_stack: List[Set[str]] = [set()]

    # Tokenizer rudimentar por linha
    open_kw_re = re.compile(r"\b(function|do|then|repeat)\b")
    close_kw_re = re.compile(r"\b(end|until)\b")
    else_kw_re = re.compile(r"\b(else|elseif)\b")

    lines = src_clean.split("\n")
    for lineno_1, line in enumerate(lines, 1):
        # Contar tokens de abertura e fechamento nesta linha.
        # `then` fecha `if/elseif` (implicito). Tratamos `if` como abertura
        # via `then`. Simples: para cada `function|do|then|repeat` → push.
        # Para cada `end|until` → pop. Isso ignora `if`/`elseif` puros (sem
        # `then` na mesma linha), mas cobre a maioria dos casos Lua-style.

        # Primeiro processar declaracoes de locais desta linha — antes de
        # atualizar a stack, para capturar corretamente locais em blocos
        # one-line.
        for sm in re.finditer(
            r"\blocal\s+([A-Za-z_]\w*(?:\s*,\s*[A-Za-z_]\w*)*)\b",
            line,
        ):
            names = [n.strip() for n in sm.group(1).split(",")]
            for name in names:
                if not name or name in LUA_KEYWORDS:
                    continue
                if name.startswith("_"):
                    continue  # `_` e `_unused` sao convencao
                # Checar se existe em escopo pai (nao o atual)
                for parent in scope_stack[:-1]:
                    if name in parent:
                        findings.append({
                            "type": "shadowing",
                            "name": name,
                            "line": lineno_1,
                        })
                        break
                # Adicionar ao scope atual
                scope_stack[-1].add(name)

        # Tambem adicionar loop variables: for X=..., for X,Y in pairs(...)
        for fm in re.finditer(
            r"\bfor\s+([A-Za-z_]\w*(?:\s*,\s*[A-Za-z_]\w*)*)\s*(?:=|in\b)",
            line,
        ):
            names = [n.strip() for n in fm.group(1).split(",")]
            for name in names:
                if not name or name in LUA_KEYWORDS:
                    continue
                if name.startswith("_"):
                    continue
                for parent in scope_stack[:-1]:
                    if name in parent:
                        findings.append({
                            "type": "shadowing",
                            "name": name,
                            "line": lineno_1,
                        })
                        break
                # for cria seu proprio escopo; vamos adicionar no atual
                # (funciona para o propósito de shadowing)
                scope_stack[-1].add(name)

        # Tambem params de `function(a, b, c)` contam como locais do escopo
        # que vai ser aberto.
        for pm in re.finditer(r"\bfunction\s*(?:[\w\.\:]+)?\s*\(([^)]*)\)", line):
            params = [p.strip().split("=")[0].strip() for p in pm.group(1).split(",")]
            for p in params:
                p = re.sub(r"[^\w].*$", "", p)  # remover varargs `...` ou defaults
                if not p or p in LUA_KEYWORDS:
                    continue
                if p.startswith("_"):
                    continue
                for parent in scope_stack[:-1]:
                    if p in parent:
                        findings.append({
                            "type": "shadowing",
                            "name": p,
                            "line": lineno_1,
                        })
                        break

        # Atualizar stack: cada open → push novo scope; cada close → pop.
        opens = len(open_kw_re.findall(line))
        closes = len(close_kw_re.findall(line))
        for _ in range(opens):
            scope_stack.append(set())
        for _ in range(closes):
            if len(scope_stack) > 1:
                scope_stack.pop()

    return findings


def check_global_writes(src_clean: str) -> List[dict]:
    """
    Detecta assignments no nivel de funcao/escopo sem `local` preceder.
    Estrategia: para cada assignment `X = ...` onde X e identificador
    simples (nao `obj.field`), verificar se existe um `local X` antes na
    mesma funcao ou se X esta em KNOWN_GLOBALS.
    """
    findings: List[dict] = []

    # Collect todos os `local` names declarados no arquivo todo
    # (aproximacao — ignora escopo mas evita FP em grande escala).
    declared_locals: Set[str] = set()
    for m in re.finditer(
        r"\blocal\s+([A-Za-z_]\w*(?:\s*,\s*[A-Za-z_]\w*)*)", src_clean,
    ):
        for n in m.group(1).split(","):
            declared_locals.add(n.strip())
    # Tambem capturar params de funcoes
    for fm in re.finditer(
        r"\bfunction\s*(?:[\w\.\:]+)?\s*\(([^)]*)\)", src_clean,
    ):
        for p in fm.group(1).split(","):
            p = p.strip().split("=")[0].strip().rstrip(".")
            if p and re.match(r"^[A-Za-z_]\w*$", p):
                declared_locals.add(p)
    # for loop vars
    for fm in re.finditer(
        r"\bfor\s+([A-Za-z_]\w*(?:\s*,\s*[A-Za-z_]\w*)*)\s*(?:=|in\b)",
        src_clean,
    ):
        for n in fm.group(1).split(","):
            declared_locals.add(n.strip())

    # Apenas dentro de funcoes: procurar assignments. Tambem ignorar
    # assignments dentro de table constructors `{ key = val, ... }` —
    # nestes casos `key` nao e global, e campo.
    lines = src_clean.split("\n")
    func_depth = 0
    brace_depth = 0
    for lineno_1, line in enumerate(lines, 1):
        # Abre funcao?
        if re.search(r"\bfunction\b", line):
            func_depth += len(re.findall(r"\bfunction\b", line))
        # Fecha?
        if re.search(r"\bend\b", line) and func_depth > 0:
            func_depth -= len(re.findall(r"\bend\b", line))
            if func_depth < 0:
                func_depth = 0

        # Atualizar brace_depth com o estado NO INICIO da linha primeiro,
        # depois contabilizar no final da linha.
        at_line_start_brace = brace_depth
        brace_depth += line.count("{") - line.count("}")
        if brace_depth < 0:
            brace_depth = 0

        if func_depth == 0:
            continue
        if at_line_start_brace > 0:
            continue  # dentro de table constructor, nao e global write

        # Skip linhas que comecem com `local`
        if re.match(r"^\s*local\b", line):
            continue
        # Match apenas assignments no inicio da linha (evita FP em
        # expressoes como `if x = y then` — Lua nem permite, mas
        # protege contra casos de string scrubbing).
        m = re.match(
            r"^[ \t]*([A-Za-z_]\w*)\s*(?:,\s*[A-Za-z_]\w*\s*)*=(?!=)",
            line,
        )
        if not m:
            continue
        name = m.group(1)
        if name in LUA_KEYWORDS:
            continue
        if name in declared_locals:
            continue
        if name in KNOWN_GLOBALS:
            continue
        # Filtrar prefixos conhecidos (constantes de modulos)
        if name.isupper():
            continue  # CONSTANT = ... no topo geralmente é modulo export
        findings.append({
            "type": "global_write",
            "name": name,
            "line": lineno_1,
        })

    return findings


def check_long_functions(src_clean: str) -> List[dict]:
    """
    Conta linhas entre `function...(` e o `end` correspondente (balanceando
    opens/closes). Warn se > LONG_FUNC_THRESHOLD.
    """
    findings: List[dict] = []
    lines = src_clean.split("\n")
    # Encontrar todas as aberturas de funcao
    func_re = re.compile(r"\bfunction\b")
    open_re = re.compile(r"\b(function|do|then|repeat)\b")
    close_re = re.compile(r"\b(end|until)\b")
    # Lookahead simples
    starts: List[int] = []
    for i, line in enumerate(lines):
        if func_re.search(line):
            # pode ter mais de uma funcao por linha; contar
            for _ in range(len(func_re.findall(line))):
                starts.append(i)

    for start_line in starts:
        depth = 0
        end_line = None
        for j in range(start_line, len(lines)):
            opens = len(open_re.findall(lines[j]))
            closes = len(close_re.findall(lines[j]))
            # A primeira ocorrencia na start_line inclui o proprio
            # `function`, entao ja comeca com depth += opens.
            depth += opens
            depth -= closes
            if depth <= 0 and j > start_line:
                end_line = j
                break
        if end_line is None:
            continue
        length = end_line - start_line + 1
        if length > LONG_FUNC_THRESHOLD:
            findings.append({
                "type": "long_function",
                "line": start_line + 1,
                "length": length,
            })
    return findings


def check_many_params(src_clean: str) -> List[dict]:
    """Funcoes com > MANY_PARAMS_THRESHOLD parametros."""
    findings: List[dict] = []
    for m in re.finditer(
        r"(?m)^\s*(?:local\s+)?function\s+(?:[\w\.\:]+)?\s*\(([^)]*)\)",
        src_clean,
    ):
        raw = m.group(1).strip()
        if not raw:
            continue
        params = [p.strip() for p in raw.split(",") if p.strip()]
        if len(params) > MANY_PARAMS_THRESHOLD:
            findings.append({
                "type": "many_params",
                "line": lineno(src_clean, m.start()),
                "count": len(params),
            })
    return findings


def check_magic_numbers(src_clean: str) -> List[dict]:
    """
    Magic numbers em condicionais: `if x > 42 then`. Ignora literais
    triviais (0, 1, -1, 2, 10, 100, 1000).
    """
    findings: List[dict] = []
    for m in MAGIC_COND_RE.finditer(src_clean):
        num = m.group("num")
        if num in ALLOWED_LITERALS:
            continue
        findings.append({
            "type": "magic_number",
            "line": lineno(src_clean, m.start()),
            "value": num,
        })
    return findings


def check_duplicate_blocks(src_clean: str) -> List[dict]:
    """
    Blocos de >= DUP_BLOCK_MIN_LINES linhas identicas consecutivas
    aparecendo mais de uma vez no MESMO arquivo. Comparacao apos strip().
    Otimizado com rolling hash simples.
    """
    findings: List[dict] = []
    lines = [ln.strip() for ln in src_clean.split("\n")]
    n = len(lines)
    if n < DUP_BLOCK_MIN_LINES * 2:
        return findings

    seen: Dict[str, List[int]] = defaultdict(list)
    for i in range(n - DUP_BLOCK_MIN_LINES + 1):
        block = lines[i:i + DUP_BLOCK_MIN_LINES]
        # Ignora blocos predominantemente vazios / comentarios vazios
        non_empty = sum(1 for ln in block if ln and not ln.startswith("--"))
        if non_empty < DUP_BLOCK_MIN_LINES // 2:
            continue
        key = "\n".join(block)
        seen[key].append(i + 1)

    reported: Set[str] = set()
    for key, positions in seen.items():
        if len(positions) < 2:
            continue
        if key in reported:
            continue
        reported.add(key)
        findings.append({
            "type": "duplicate_block",
            "line": positions[0],
            "also_at": positions[1:],
            "size": DUP_BLOCK_MIN_LINES,
        })
    return findings


# ---------------------------------------------------------------------------
# Orquestracao
# ---------------------------------------------------------------------------

ALL_CHECKS = {
    "unused_local": check_unused_locals,
    "shadowing": check_shadowing,
    "global_write": check_global_writes,
    "long_function": check_long_functions,
    "many_params": check_many_params,
    "magic_number": check_magic_numbers,
    "duplicate_block": check_duplicate_blocks,
}


def scan_file(path: Path, kinds: Set[str]) -> List[dict]:
    """Roda todos os checks habilitados em um arquivo."""
    try:
        raw = path.read_text(encoding="utf-8", errors="replace")
    except Exception as e:
        return [{"type": "read_error", "line": 0, "msg": str(e)}]
    clean = strip_strings_and_comments(raw)
    out: List[dict] = []
    for kind, fn in ALL_CHECKS.items():
        if kind not in kinds:
            continue
        try:
            for item in fn(clean):
                out.append(item)
        except Exception as e:
            out.append({
                "type": "check_error",
                "check": kind,
                "line": 0,
                "msg": str(e),
            })
    return out


def iter_lua_files(roots: Iterable[Path]) -> Iterable[Path]:
    for root in roots:
        if root.is_file() and root.suffix == LUA_EXT:
            yield root
            continue
        if not root.is_dir():
            continue
        for dirpath, _dirnames, filenames in os.walk(root):
            for fn in filenames:
                if fn.endswith(LUA_EXT):
                    yield Path(dirpath) / fn


def load_ignore_list(path: Path) -> Set[str]:
    if not path.exists():
        return set()
    out: Set[str] = set()
    for ln in path.read_text(encoding="utf-8").splitlines():
        ln = ln.strip()
        if not ln or ln.startswith("#"):
            continue
        out.add(ln)
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description="luacheck_lite — scanner Lua em regex")
    ap.add_argument("--dir", action="append", default=[],
                    help="Diretorio ou arquivo .lua a escanear (pode repetir)")
    ap.add_argument("--top", type=int, default=20,
                    help="Top N arquivos sujos no stdout (default 20)")
    ap.add_argument("--kind", default=",".join(ALL_CHECKS.keys()),
                    help="Checks separados por virgula (default: todos)")
    ap.add_argument("--ignore-files", default="",
                    help="Arquivo texto com globs/paths a ignorar (um por linha)")
    ap.add_argument("--out-json", default=str(
        Path(__file__).parent / "luacheck_findings.json"
    ), help="Arquivo JSON de saida")
    args = ap.parse_args()

    if not args.dir:
        ap.error("--dir e obrigatorio")

    kinds = {k.strip() for k in args.kind.split(",") if k.strip()}
    unknown = kinds - set(ALL_CHECKS.keys())
    if unknown:
        ap.error(f"checks desconhecidos: {unknown}")

    ignore = load_ignore_list(Path(args.ignore_files)) if args.ignore_files else set()

    roots = [Path(d) for d in args.dir]
    all_findings: Dict[str, List[dict]] = {}
    per_kind_count: Dict[str, int] = defaultdict(int)
    total_files = 0
    files_with_findings = 0

    for path in iter_lua_files(roots):
        rel = str(path).replace("\\", "/")
        if any(ig in rel for ig in ignore):
            continue
        total_files += 1
        findings = scan_file(path, kinds)
        if not findings:
            continue
        files_with_findings += 1
        all_findings[rel] = findings
        for f in findings:
            per_kind_count[f["type"]] += 1

    # Persistir JSON
    out_path = Path(args.out_json)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps({
        "summary": {
            "files_scanned": total_files,
            "files_with_findings": files_with_findings,
            "per_kind": dict(per_kind_count),
            "total": sum(per_kind_count.values()),
        },
        "findings": all_findings,
    }, indent=2, ensure_ascii=False), encoding="utf-8")

    # Resumo stdout
    total = sum(per_kind_count.values())
    print(f"\n=== luacheck_lite — resumo ===")
    print(f"Files scanned       : {total_files}")
    print(f"Files w/ findings   : {files_with_findings}")
    print(f"Total findings      : {total}")
    print(f"\nPor categoria:")
    for kind, count in sorted(per_kind_count.items(), key=lambda x: -x[1]):
        print(f"  {kind:<20} {count}")

    # Top arquivos sujos
    print(f"\nTop {args.top} arquivos sujos:")
    ranked = sorted(
        all_findings.items(),
        key=lambda kv: -len(kv[1]),
    )[:args.top]
    for rel, items in ranked:
        counts: Dict[str, int] = defaultdict(int)
        for it in items:
            counts[it["type"]] += 1
        breakdown = ", ".join(
            f"{k}={v}" for k, v in sorted(counts.items(), key=lambda x: -x[1])
        )
        print(f"  {len(items):>4}  {rel}")
        print(f"        {breakdown}")

    print(f"\nJSON: {out_path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
