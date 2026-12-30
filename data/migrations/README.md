# Migracoes do banco

O servidor atualiza o banco ao iniciar: roda em ordem cada `N.lua` acima do `db_version` gravado em
`server_config`. Um banco novo, criado com o `schema.sql`, ja nasce na ultima versao.

## Antes de atualizar um servidor

1. **Faca backup.** O MySQL nao desfaz `ALTER TABLE`, entao nao ha volta sem ele.
   ```bash
   mysqldump --single-transaction crystalserver > backup.sql
   ```
2. Teste em uma copia do banco primeiro.
3. Inicie o servidor. Ele so abre as portas depois da ultima migracao.

Se uma migracao falhar, o servidor nao sobe, mostra o comando com erro e mantem a versao. Corrija a
causa e inicie de novo: ela recomeca do comeco do arquivo que falhou.

## Bancos do Canary

Canary e Crystal numeram igual ate a 47 e diferente depois: a 48 do Canary e o leilao de casas, a do
Crystal cria `player_statements`. O servidor reconhece a origem por essa tabela. Um banco do Canary entre
48 e 57 volta para a 47, passa por `canary.lua` e segue pelas migracoes do Crystal, que pulam o que ja
existe. A versao original fica em `server_config`, na linha `canary_db_version`.

Um banco do Canary acima da 57 e recusado sem nenhuma alteracao.

## O que e apagado ou alterado

- Linhas orfas (de conta, personagem ou casa que nao existe mais) em tabelas que ganham chave estrangeira.
- Lances de casa negativos viram 0.
- Tudo que existe passa a ser do mundo 1.
- A 50 descarta os lances do leilao de casas antigo (`bid`, `bid_end`, `last_bid`, `highest_bidder`).
- A 70 apaga as storages 48057 a 48062 que guardam datas, uma correcao de quest do Crystal.

## Escrever uma migracao

- Nome: o proximo numero. Atualize o `schema.sql` e o `db_version` dele na mesma mudanca.
- Defina `onUpdateDatabase()`. Um erro de SQL ja interrompe; devolver `false` tambem.
- **Tem de poder rodar duas vezes.** Use os helpers de `lib.lua` (`addColumn`, `addIndex`,
  `cascadeForeignKey`...), que conferem antes de alterar.
- Existem so `db.query`, `db.storeQuery`, `Result` e `logger`. O jogo ainda nao foi carregado.

```lua
function onUpdateDatabase()
	logger.info("Updating database to version 71 (example)")
	addColumn("players", "example", "tinyint(1) NOT NULL DEFAULT 0")
end
```

Os testes de `src/rust/database/schema_tests.rs` comparam o banco migrado com o `schema.sql`.
