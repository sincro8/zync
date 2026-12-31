# 02 — Arquitetura técnica (Rust)

Este documento descreve o desenho das fases M1..M7. Ele é a referência para implementar; o roadmap (`05-roadmap.md`) diz a ordem.

## Visão geral

```
┌──────────────┐  D-Bus (org.zync.Daemon1)  ┌───────────────────────────────┐
│  zync-tray   │◄──────────────────────────►│           zyncd               │
│ ksni + Slint │                            │  por conta:                   │
└──────────────┘                            │   AuthProvider (tokens)       │
┌──────────────┐                            │   DriveClient (reqwest)       │
│  zync (CLI)  │◄──────────────────────────►│   Store (SQLite)              │
└──────────────┘                            │   ContentStore (cache chunks) │
                                            │   ChangesPoller / Lister      │
   Dolphin, Kate, Okular, ls, cp …          │   UploadWorker                │
          │  syscalls                       │   DriveFs (fuser) ── mount    │
          ▼                                 └───────────────┬───────────────┘
   /dev/fuse ◄──────────────────────────────────────────────┘
```

Um processo `zyncd` por sessão de usuário, gerenciado pelo systemd `--user`. Ele monta uma pasta por conta e expõe uma interface D-Bus na sessão. Tray e CLI são clientes finos.

O `zyncd` sobe de duas formas:
- com a sessão gráfica: a unit `zync.service` é `WantedBy=graphical-session.target`;
- por ativação D-Bus: `packaging/org.zync.Daemon1.service` aponta para a unit (`SystemdService=zync.service`), e a primeira chamada da bandeja ou da CLI a inicia. É o que faz o daemon rodar logo depois de instalar o RPM, cujo preset só vale a partir do próximo login.

Com `systemctl --user mask zync`, nem a ativação o inicia.

## Workspace e crates

| Crate | Tipo | Responsabilidade |
|---|---|---|
| `zync-core` | lib | tudo que não depende de FUSE nem de UI: `auth/`, `drive/`, `store/`, `cache/`, `sync/`, `config.rs`, `ipc.rs` (tipos e traits D-Bus), `paths.rs` (XDG) |
| `zync-fuse` | lib | `DriveFs: fuser::Filesystem`; traduz syscalls em operações do core |
| `zync-daemon` | bin `zyncd` | carrega config, instancia contas, monta, roda pollers, serve D-Bus, trata sinais |
| `zync-cli` | bin `zync` | subcomandos; fala com o daemon via D-Bus; `login` funciona standalone |
| `zync-tray` | bin `zync-tray` | `ksni` StatusNotifierItem + janela Slint (telas do protótipo) |

Dependências principais (versões verificadas em 2026-11-07): `fuser 0.18` (sem feature `libfuse`), `tokio 1.54`, `reqwest 0.13` (TLS padrão já é rustls; features `json`, `query`, `form`, e `stream` a partir da M2), `oauth2 5.0` (sem features padrão: o transporte HTTP é o nosso `reqwest` 0.13, porque o `oauth2` traria o 0.12), `keyring 4.2` (default = Secret Service via zbus), `rusqlite 0.41` (`bundled`), `zbus 6.2`, `ksni 0.3`, `slint 1.18`, `clap 4`, `serde`/`serde_json`/`toml`, `tracing`/`tracing-subscriber`, `thiserror`, `anyhow`, `open`, `bytes`, `md-5`, `directories`, `wiremock` (dev).

## Diretórios em disco

```
~/.config/zync/config.toml                 # config global + contas
~/.config/zync/tokens/<email>.json         # só se o Secret Service não existir (0600)
~/.local/share/zync/<email>/meta.db        # SQLite: metadata, fila, índice de cache
~/.local/share/zync/<email>/staging/<inode> # arquivos novos ou editados ainda não enviados (M4)
~/.cache/zync/<email>/content/<drive_id>   # arquivos esparsos (chunks baixados)
~/.cache/zync/<email>/export/<drive_id>.*  # exports de Google Docs
~/Google Drive/<email>/                    # ponto de montagem (configurável)
$XDG_RUNTIME_DIR/zync/                     # lock e socket auxiliar, se necessário
```

### `config.toml`

```toml
[oauth]
client_id = "....apps.googleusercontent.com"
client_secret = "..."            # pode vir de ZYNC_CLIENT_SECRET

[defaults]
cache_limit_gib = 10
poll_interval_secs = 30
docs_mode = "shortcut"           # "shortcut" | "export"
delete_mode = "trash"            # "trash" | "permanent"
autostart = true
notifications = true             # notificações de conflito e erro (bandeja)
theme = "system"                 # "system" | "dark" | "light"
language = "system"              # "system" | "pt-BR" | "en" | "es"

[[accounts]]
email = "thiago@example.com"
mount_point = "/home/user/Google Drive/thiago@example.com"
docs_mode = "shortcut"           # sobrescreve o default
paused = false
```

## Autenticação (`zync-core::auth`)

- `oauth2` com PKCE (`S256`), client tipo Desktop, redirect `http://127.0.0.1:{porta}/callback` com porta efêmera (`TcpListener::bind("127.0.0.1:0")`).
- Scope: `https://www.googleapis.com/auth/drive` (necessário para escrita e shared drives). `openid email` para obter o e-mail sem chamada extra (ou usar `about.get`).
- Fluxo `AuthFlow::start()` devolve `{url, rx}`; o chamador abre o navegador (`open::that`) e aguarda `rx` (timeout 5 min). O listener HTTP responde uma página mínima "Pode fechar esta aba" com a identidade do Zync.
- `TokenStore` trait: `KeyringTokenStore` (service `zync`, user = e-mail) e `FileTokenStore` (fallback), combinados em `SystemTokenStore` (cai no arquivo só quando o Secret Service não responde; ao gravar no cofre, apaga a cópia em arquivo). Guarda refresh token + access token + expiry. As chamadas são bloqueantes: em código async, `spawn_blocking`.
- `AuthProvider` (`Arc`): `token().await -> String` com refresh automático se faltar < 60 s; `Mutex` para refresh único sob concorrência; em `invalid_grant` marca a conta como `needs_reauth` e emite evento.

## Cliente Drive (`zync-core::drive`)

- `DriveClient { http: reqwest::Client, auth: Arc<dyn AuthProvider>, limiter }`.
- Endpoints: ver `07-drive-api.md`. Métodos tipados: `about()`, `list_children(parent_id, page_token)`, `get_file(id)`, `download_range(id, start, end) -> impl Stream<Bytes>`, `export(id, mime)`, `create_folder`, `create_file_resumable`, `update_file_resumable`, `update_metadata` (rename/move/trash), `delete`, `changes_start_token`, `changes_list(token)`, `drives_list()`.
- `fields` sempre explícito para reduzir payload.
- Retry: até 6 tentativas com backoff exponencial + jitter (0,5 s → 32 s) para `429`, `403` com reason `userRateLimitExceeded`/`rateLimitExceeded`, `500/502/503/504` e erros de rede. `401` → força refresh uma vez. Outros `4xx` → erro imediato.
- Sem rede (ADR 0009): "conexão recusada" e DNS param em 3 tentativas; depois de desistir por rede, o cliente fica 30 s no modo de uma tentativa só, para falhar rápido em vez de empilhar esperas.
- Limitador: `tokio::sync::Semaphore` para downloads (8) e uploads (2) + token bucket global (~10 req/s) para metadata.
- Todas as chamadas levam `supportsAllDrives=true` e, nas listagens, `includeItemsFromAllDrives=true`.

## Store (`zync-core::store`, SQLite)

Uma DB por conta, `WAL`, `synchronous=NORMAL`, `foreign_keys=ON`. Acesso por um `Mutex<Connection>` (operações são curtas) ou pool pequeno.

```sql
CREATE TABLE nodes (
  inode        INTEGER PRIMARY KEY,           -- estável; root = 1
  drive_id     TEXT UNIQUE,                   -- NULL para nós sintéticos e pending_create
  parent_inode INTEGER REFERENCES nodes(inode),
  name         TEXT NOT NULL,                 -- nome como aparece no FS (já desambiguado)
  remote_name  TEXT,                          -- nome original no Drive
  kind         TEXT NOT NULL,                 -- 'root'|'mydrive'|'shared_drives'|'shared_drive'|'shared_with_me'|'folder'|'file'|'gdoc'|'shortcut'
  mime         TEXT,
  size         INTEGER NOT NULL DEFAULT 0,
  mtime        INTEGER NOT NULL,              -- unix ms (modifiedTime)
  ctime        INTEGER NOT NULL,              -- createdTime
  md5          TEXT,
  version      INTEGER,                       -- Drive "version" para conflito
  trashed      INTEGER NOT NULL DEFAULT 0,
  listed_at    INTEGER,                       -- pasta: última listagem completa (unix ms)
  local_state  TEXT NOT NULL DEFAULT 'clean', -- 'clean'|'dirty'|'pending_create'|'pending_delete'
  UNIQUE(parent_inode, name)
);
CREATE INDEX nodes_parent ON nodes(parent_inode);
CREATE TABLE sync_state (key TEXT PRIMARY KEY, value TEXT);      -- changes_page_token, last_poll_at
CREATE TABLE cache_entries (
  drive_id   TEXT PRIMARY KEY,
  size       INTEGER NOT NULL,
  chunk_bits BLOB NOT NULL,       -- bitmap: 1 bit por chunk de 4 MiB
  complete   INTEGER NOT NULL DEFAULT 0,
  last_used  INTEGER NOT NULL,    -- LRU
  pinned     INTEGER NOT NULL DEFAULT 0,
  md5        TEXT                 -- md5 do conteúdo cacheado; divergência do remoto → invalida
);
CREATE TABLE pins (inode INTEGER PRIMARY KEY REFERENCES nodes(inode));   -- pastas marcadas offline
CREATE TABLE upload_queue (
  id         INTEGER PRIMARY KEY,
  inode      INTEGER NOT NULL,
  op         TEXT NOT NULL,       -- 'upload'|'create'|'mkdir'|'rename'|'move'|'trash'|'delete'
  payload    TEXT,                -- JSON com detalhes (novo nome, novo pai, base_md5, session_uri)
  attempts   INTEGER NOT NULL DEFAULT 0,
  next_at    INTEGER NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE TABLE schema (version INTEGER NOT NULL);
```

Schema versão 3 (M4, ADR 0010): `nodes.writable` (das `capabilities`: `canEdit` em arquivos, `canAddChildren` em pastas) e `upload_queue.last_error`. Valores de `local_state`:
- `clean`: espelha o Drive.
- `dirty`: tem operação na fila.
- `pending_create`: criado aqui, sem id no Drive.
- `pending_delete`: apagado e escondido até o Drive confirmar.
- `local`: só existe aqui (`.Trash-$UID`).
- `trashed`: item do Drive na lixeira do desktop.

Nós `dirty`, `pending_create` e `pending_delete` são do trabalho local: listagens e mudanças não mexem neles, e os nomes deles ficam reservados. As operações da fila são `upload`, `mkdir`, `patch`, `trash` e `delete`; o `payload` JSON guarda `session_uri`, o estado do staging de quando a sessão abriu, `from_parent` e o `drive_id` de `trash`/`delete`.

Schema versão 2 (M3, ADR 0009): `drive_id` deixa de ser `UNIQUE` e passa a valer `UNIQUE(parent_inode, drive_id)` (um item pode aparecer em várias pastas); `nodes` ganha `target_id` (alvo do atalho), `shared_drive` e `link` (`webViewLink`); `cache_entries` ganha `bytes`; nós sintéticos 3 (`Shared drives`) e 4 (`Shared with me`). Na versão 1 (M2): `inode INTEGER PRIMARY KEY AUTOINCREMENT`, para que um inode apagado nunca seja reaproveitado por outro arquivo enquanto o kernel ainda o conhece, e `ON DELETE CASCADE` em `parent_inode` e `pins.inode`, para que remover uma pasta remova a subárvore. As migrações ficam em `zync-core::store::schema`. A reconciliação de uma listagem roda numa transação: remove o que sumiu, renomeia temporariamente os filhos que ficam (nome com `/`, impossível num nome real, para trocas de nome não violarem `UNIQUE(parent_inode, name)`), atualiza por `drive_id` (o inode se mantém, inclusive ao mudar de pasta) e insere os novos.

Regras de nome:
- Drive permite nomes duplicados na mesma pasta; o segundo vira `nome (2).ext`, o terceiro `nome (3).ext`, decidido na listagem por ordem de `createdTime`.
- `/` vira `∕` (U+2215). Nome vazio vira `(sem nome)`.
- Google Docs ganham extensão: `.gdoc`, `.gsheet`, `.gslides`, `.gdraw`, `.gform` (modo atalho) ou `.docx/.xlsx/.pptx/.pdf` (modo export).
- Atalhos do Drive (`application/vnd.google-apps.shortcut`) resolvem para o alvo na listagem; se o alvo não for acessível, viram arquivo vazio com `kind='shortcut'`. Na M2 todos aparecem como arquivo vazio; a resolução entra na M3 (ver "Pontos em aberto").
- Nomes com mais de 255 bytes (`NAME_MAX`) são cortados no radical, preservando a extensão e o sufixo ` (n)`; `.` e `..` viram `․` e `․․` (U+2024).
- Rascunhos de editores criados no mount ficam só locais (`local_state = 'local'`, nunca sobem): `*.kate-swp`, `.~lock.*#`, `~$*`, `.*.swp/.swo/.swn/.swx` e `.goutputstream-*` (ADR 0010). Renomeado para um nome comum, o arquivo passa a subir.

## Cache de conteúdo (`zync-core::cache`)

- `ContentStore::read(drive_id, size, offset, len) -> Bytes`:
  1. Calcula chunks necessários `[offset/4MiB, (offset+len-1)/4MiB]`.
  2. Para cada chunk ausente no bitmap, agenda `download_range` (coalescendo chunks contíguos em uma única requisição `Range`), grava no arquivo esparso (`pwrite`), marca o bit, atualiza `last_used`.
  3. Readahead adaptativo (ADR 0014): se a leitura é sequencial (offset == último fim), pré-busca a janela seguinte em background, em pedidos paralelos de 16 MiB; a janela começa em 8 MiB e dobra a cada leitura sequencial até 128 MiB, e volta ao início numa leitura fora de ordem.
  4. Retorna os bytes com `pread`.
- Concorrência por arquivo: `DashMap<drive_id, Arc<Mutex<InFlight>>>` para que duas leituras do mesmo chunk gerem um único download.
- `ensure_complete(drive_id)` baixa tudo (usado antes de escrita e para pins).
- `Evictor` (`CacheBudget`, ADR 0009): um limite para todas as contas. Antes de cada download e a cada 5 min, enquanto `usado + necessário > limite`, remove entradas não pinadas, não abertas e fora de download em ordem `last_used`. Nunca remove arquivos `dirty` (M4). Arquivos pinados não contam no `usado`; `cache_entries.bytes` guarda os bytes em disco de cada entrada.
- `PinManager` (`sync::reconcile_pins`): a tabela `pins` é o pedido. A cada ciclo do poller, percorre as subárvores pinadas (listando o que faltar), faz `ensure_complete` de cada arquivo (e o export de Docs no modo export) e deixa `pinned=1` exatamente nos arquivos sob pins. Novos arquivos que surgirem em pasta pinada (via changes) entram no ciclo seguinte.
- Invalidação: se um change traz `md5` diferente do cacheado e o arquivo não está aberto nem `dirty`, remove a entrada. Se está aberto para leitura, mantém até fechar (leitura consistente); se está `dirty`, vira conflito no upload.

## Filesystem (`zync-fuse::DriveFs`)

Implementa `fuser::Filesystem` com estas operações:

| Op | Comportamento |
|---|---|
| `init` | guarda `Notifier` (`session.notifier()`), configura `max_readahead`, `max_write` 1 MiB |
| `lookup(parent, name)` | consulta DB; se a pasta nunca foi listada, lista primeiro; TTL 1 s |
| `getattr(ino)` | do DB; tamanho de `gdoc` em modo atalho = tamanho do JSON gerado; em modo export = último export conhecido ou 0 (na M2, Google Docs e atalhos aparecem com tamanho 0 e conteúdo vazio) |
| `readdir(ino)` | lista do DB (`.`/`..` + filhos); dispara listagem remota se `listed_at` NULL ou > 10 min |
| `open(ino, flags)` | leitura: o staging, se o arquivo tem conteúdo local; senão o cache. Escrita: marca `dirty`, enfileira `upload` e prepara o staging. Com `O_TRUNC`, que chega ao `open` por `FUSE_ATOMIC_O_TRUNC`, o staging começa vazio; sem ele, o arquivo é baixado inteiro e copiado do cache. `gdoc` e atalhos são somente leitura (`EACCES`) |
| `read(ino, fh, off, size)` | pelo handle: staging ou `ContentStore::read` (o conteúdo de quando abriu); para `gdoc` atalho serve o JSON; para export, o arquivo exportado (export no primeiro `open`) |
| `write(ino, fh, off, data)` | `pwrite` no staging; `EDQUOT` com a cota cheia |
| `flush/fsync` | `flush` não faz nada; `fsync` grava o staging no disco local. O Drive recebe pela fila |
| `release` | último escritor fechou: grava tamanho e `mtime` do staging no nó e libera o upload depois de 2 s |
| `create` | nó `pending_create` sem `drive_id`, staging vazio e `upload` na fila (que espera o `release`) |
| `mkdir` | nó `pending_create` (pasta, já "listada": nunca vai ao Drive buscar filhos) e `mkdir` na fila; os filhos esperam o id da pasta |
| `unlink/rmdir` | item no Drive: `pending_delete` (some na hora) e `trash` ou `delete` conforme `delete_mode`. Item que nunca subiu: só some. `rmdir` lista a pasta antes, se nunca foi listada, e exige que esteja vazia |
| `rename` | nome e pai na hora, `patch` na fila (um só, com a pasta de origem no Drive). Arquivo novo por cima de arquivo do Drive (salvamento atômico) assume o id dele: vira versão nova. Outro destino existente vai para a lixeira. Entre drives: `EXDEV`. Para dentro e para fora de `.Trash-$UID`: lixeira e restauração no Drive (ADR 0010) |
| `setattr` | `size` trunca o staging (baixando antes, se precisar); `mtime` vai para o staging, ou para `modifiedTime` por `patch` se o arquivo não tem conteúdo local; modo e dono são ignorados |
| `statfs` | total = cota do `about.get`, livre = cota − uso |
| `access` | `default_permissions` do kernel sobre os modos: pastas 0755/0555 e arquivos 0644/0444 conforme `writable`; `Shared with me` e a raiz de `Shared drives` somente leitura; `.Trash-$UID` 0700/0600; raiz 0755, mas só aceita criar `.Trash-$UID` |

Opções de mount: `FSName("zync")`, `Subtype("zync")`, `DefaultPermissions`, `NoAtime` (até a M3, também `RO`). Sem `AllowOther` e sem `AutoUnmount` (ADR 0008: no `fuser` 0.18 um exige o outro); o daemon desmonta ao sair e limpa mounts órfãos ao subir.

Mapeamento de erros: rede indisponível → `EIO` com log `warn` (ou `ENETDOWN` quando detectado); `404` remoto → `ENOENT` e remoção do nó; cota excedida → `EDQUOT`; não autorizado → `EACCES`.

Threads (ADR 0008): `fuser::spawn_mount` com 4 threads lendo `/dev/fuse`. O `DriveFs` responde direto o que sai da store e do cache em disco; o que precisa de rede vira tarefa no `tokio::runtime::Handle` guardado e responde quando termina, sem `block_on` e sem prender as threads do FUSE.

## Sincronização (`zync-core::sync`)

### Lister
`list_folder(inode)`: pagina `files.list` com `q='<id>' in parents and trashed=false`, `pageSize=1000`, `orderBy=createdTime` (dentro de um shared drive, com `corpora=drive&driveId=<id>`). Reconcilia com o DB (insere, atualiza, remove o que sumiu e não está `pending_*`), aplica regras de nome, marca `listed_at`. Para `Shared drives`, usa `drives.list`; para `Shared with me`, `q=sharedWithMe=true`. Atalhos viram o tipo do alvo (`target_id`; para arquivos, um `files.get` do alvo).

Só uma pasta nunca listada espera a rede; uma listagem com mais de 10 min é servida na hora e refeita em segundo plano (ADR 0009).

### ChangesPoller
- No primeiro uso guarda `changes.getStartPageToken`.
- A cada `poll_interval` (30 s): `changes.list(pageToken, includeRemoved=true, includeItemsFromAllDrives=true, pageSize=1000)`. As mudanças feitas pelo próprio Zync não precisam esperar o poller: o worker grava a resposta do Drive no nó.
- Para cada change: item com trabalho local na fila → ignorado até a fila assentar. `removed` → remove todas as aparições, inclusive da lixeira do desktop; `trashed` → remove, menos da lixeira do desktop; nos dois casos `inval_entry(parent, name)` e `inval_inode`. Arquivo conhecido → atualiza metadata, invalida cache se `md5` mudou, `inval_inode`. Pai conhecido e nó novo → insere e `inval_entry(parent)`. Pai desconhecido → ignora (a pasta será listada sob demanda).
- Guarda `newStartPageToken` ao final.
- Erros de rede: backoff até 5 min, estado da conta vira `offline`.

### UploadWorker
Implementado em `zync-core::sync::upload` (ADR 0010).
- Consome `upload_queue` em ordem, uma operação por vez, respeitando `next_at`.
  - As operações de um nó saem na ordem em que entraram.
  - `upload`, `mkdir` e `patch` esperam a pasta ter id no Drive.
  - `upload` espera o último escritor fechar o arquivo.
  - É acordado pelo `release` e por toda mudança local (`Account::uploads`).
- `upload`: sessão resumable (`uploadType=resumable`) em pedaços de 8 MiB (semáforo de 2 uploads por conta).
  - A `session_uri` fica no payload. Depois de um restart, o worker consulta `bytes */total` e continua dali, se o staging não mudou.
  - Ao concluir, grava `drive_id`, `md5`, `version` e limpa `dirty`, e o staging vira o cache.
  - Se o arquivo foi escrito, renomeado ou apagado enquanto subia, o worker percebe quando a resposta volta: sobe de novo, enfileira `patch` ou manda para a lixeira o que acabou de criar.
- Conflito: antes de subir uma versão, `files.get`. Se o md5 for diferente do md5 de onde a edição partiu, o arquivo sobe como novo, `nome (conflicted copy AAAA-MM-DD).ext`, no mesmo pai. O nó volta à versão do Drive (o cache antigo é invalidado) e sai `SyncEvent::Conflict` (o sinal D-Bus `ConflictDetected` vem na M5).
  - Arquivo apagado ou na lixeira do Drive enquanto era editado aqui: sobe como arquivo novo.
- `mkdir` → `files.create` com `mimeType=application/vnd.google-apps.folder`, numa tentativa só. Antes de repetir, o worker procura uma pasta com o mesmo nome criada pela tentativa anterior.
- `patch` → `files.update` com `name`, `modifiedTime`, `addParents`/`removeParents` e, ao restaurar da lixeira do desktop, `trashed:false`.
- `trash` → `files.update {trashed:true}`; `delete` → `files.delete`. Item já sumido conta como feito.
- Falha: `attempts` e `last_error` na operação, nova tentativa em 30 s dobrando até 2 min. Erros que retentar não resolve (permissão, cota) esperam 10 min, e a cota cheia faz `create`/`write` darem `EDQUOT` até um upload passar. A UI mostra o erro a partir da M5.

## Daemon (`zyncd`) e D-Bus

Nome do serviço: `org.zync.Daemon1`; objeto `/org/zync/Daemon1`; interface `org.zync.Daemon1`. Implementado na M5 (ADR 0011):
- o contrato (nomes, códigos, proxy do cliente) fica em `zync-core::dbus`;
- o servidor fica em `zync-daemon::service`, e o estado das contas em `zync-daemon::daemon`;
- `ZYNC_DBUS_ADDRESS` troca o barramento de sessão por outro (testes e desenvolvimento).

Erros dos métodos são nomes D-Bus estáveis, `org.zync.Daemon1.Error.<Nome>`:
- `NoSuchAccount`, `NotFound`, `NotPinned`;
- `LoginInProgress`, `NoLogin`;
- `UnsyncedChanges`, `InvalidConfig`, `MissingOAuthClient`;
- `NoLink`, `Failed`.

A descrição de cada erro é técnica, em inglês; quem exibe traduz pelo nome.

| Método | Assinatura | Descrição |
|---|---|---|
| `ListAccounts` | `() -> a(sssbs)` | (email, mount_point, state, paused, error_code) |
| `AddAccount` | `() -> s` | inicia o fluxo OAuth e devolve a URL; conclusão chega pelo sinal `AccountAdded` |
| `CancelAddAccount` | `() -> ()` | |
| `RemoveAccount` | `(s email) -> ()` | desmonta e apaga cache, DB, staging, tokens e a entrada no `config.toml`; recusado (`UnsyncedChanges`) se há alterações na fila |
| `SetPaused` | `(s email, b paused) -> ()` | pausa a sincronização em segundo plano (poller, pastas offline, fila de upload); o mount continua e lê sob demanda; grava `paused` na config |
| `Pin` / `Unpin` | `(s email, s path) -> b` / `-> ()` | caminho relativo à pasta da conta (`My Drive/Projetos`); `Pin` devolve `false` se já estava offline e acorda o poller na hora |
| `ListPins` | `(s email) -> a(sstt)` | (path, state, size, downloaded); `state`: `ready` ou `downloading` |
| `Transfers` | `() -> a(ssstti)` | (email, path, direction, done, total, speed); uploads e downloads de pastas offline (`up`/`down`), velocidade média em bytes/s |
| `RecentActivity` | `(i limit) -> a(sssss)` | (time RFC 3339, email, path, action, state), mais recente primeiro, em memória (500). `action`: `uploaded`, `downloaded`, `moved`, `restored`, `trashed`, `deleted`, `folder_created`, `conflict`; `state`: `ok`, `warning`, `error` |
| `GetConfig` / `SetConfig` | `() -> s` / `(s json) -> ()` | o `[defaults]` em JSON; `SetConfig` aceita só as chaves que mudam, valida e grava. Valem na hora: limite do cache, intervalo do poller e `delete_mode`; o resto, na próxima vez que for lido ou na próxima subida |
| `ClearCache` | `(s email) -> (tt)` | (liberado, mantido offline) em bytes; respeita pins e arquivos abertos |
| `OpenInBrowser` | `(s email, s path) -> ()` | abre `.gdoc` ou qualquer item no site |
| `Quit` | `() -> ()` | |
| `AccountDetails` | `(s email) -> (sttsxx)` | (nome, cota usada, limite — 0 é ilimitado —, modo Docs, bytes no cache, última sincronização em segundos Unix — 0 é nunca); para a janela (M6) |
| `DriveUsage` | `(s email) -> t` | bytes da conta no próprio Drive, sem Gmail e Fotos (0: ainda não se sabe); para o gráfico do Início |
| `CacheUsage` | `() -> (ttt)` | (usado, limite, mantido offline) do cache, somando as contas |
| `QueueLength` | `(s email) -> u` | alterações esperando para subir |
| `RetryQueue` | `(s email) -> u` | "Tentar novamente": as alterações que falharam saem já, sem esperar a próxima tentativa; devolve quantas |
| `ListFolders` | `(s email, s path) -> a(sbt)` | (nome, offline, tamanho conhecido abaixo) das pastas dentro de `path` (vazio: o topo da conta), listando no Drive se preciso; para escolher pastas offline |
| `SetAccountOptions` | `(s email, s mount_point, s docs_mode) -> ()` | pasta de montagem e modo Docs (`shortcut`, `export` ou vazio para o global) da conta; grava e monta de novo |

| Sinal | Payload |
|---|---|
| `StatusChanged` | (email, state) — `idle`, `syncing`, `paused`, `offline`, `error`, `needs_reauth` |
| `TransferProgress` | (email, path, direction, done, total) |
| `AccountAdded` | (email) |
| `ConflictDetected` | (email, path, copy_path) |
| `ErrorRaised` | (email, code, args `a{ss}`) — códigos estáveis: `quota_exceeded`, `auth_expired`, `permission_denied`, `upload_failed`, `mount_failed` e, com e-mail vazio, os do login (`login_timeout`, `login_denied`, `login_scope`, `login_network`, `login_rejected`, `login_failed`). `args` traz `path` e `detail` (técnico); quem exibe traduz |

Estados: o estado de cada conta é calculado nesta ordem de prioridade:
1. `paused`: a sincronização está pausada;
2. `needs_reauth`: sem credenciais, ou o refresh token foi recusado;
3. `error`: o mount falhou ou uma alteração não pôde ser enviada por um motivo que retentar não resolve;
4. `offline`: o Drive está inacessível;
5. `syncing`: há fila ou transferências;
6. `idle`: nada pendente.

`StatusChanged` sai quando o estado muda (checagem a cada 1 s), e `TransferProgress` sai a cada segundo para cada transferência em andamento.

Ciclo de vida: `zyncd` sobe pelo `zync.service`.
- **Unit:** `Type=dbus`, `PartOf`/`WantedBy=graphical-session.target`. O cofre (KWallet) e o navegador do login vivem na sessão gráfica.
- **Instância única:** trava (`flock`) em `$XDG_RUNTIME_DIR/zync/daemon.lock`, e o nome no barramento é pedido sem fila.
- **Partida:** publica o nome e, para cada conta: carrega tokens, cria `DriveClient`, abre DB, monta e inicia poller e worker.
  - Conta sem credenciais monta assim mesmo: os arquivos em cache continuam legíveis, e o estado é `needs_reauth`.
  - Com zero contas o daemon fica no ar, para o primeiro `zync login` passar por ele.
- **Parada (`SIGTERM`/`Quit`):** para os pollers, espera o upload em andamento por até 20 s (abaixo do timeout de 25 s das chamadas D-Bus; o que for cortado retoma na próxima subida) e desmonta (`fusermount3 -u -z`).
- **Logs:** vão para o stderr. No journal, sem horário nem cores (o `JOURNAL_STREAM` é conferido contra o stderr).

## CLI (`zync`)

```
zync login                 # via D-Bus (AddAccount) com o daemon rodando: a conta monta na hora; sem ele, standalone
zync logout <email>        # RemoveAccount (precisa do daemon)
zync accounts              # sem daemon: lista a config, com "zyncd parado"
zync status [--json]       # estados e transferências (precisa do daemon)
zync pin <email> <path>    # path relativo à pasta da conta ("My Drive/Projetos") ou absoluto dentro do mount
zync unpin <email> <path>  # pin/unpin: pelo daemon (baixa na hora); sem ele, grava direto na DB
zync pause <email> | resume <email>
zync open <caminho>        # .gdoc/.gsheet/…: lê o JSON e abre a url (sem daemon); outro item: OpenInBrowser
zync config get [chave] | set <chave> <valor>   # pelo daemon (aplica na hora) ou direto no config.toml
zync ls <email> [path]     # debug: lista direto na API; path relativo a My Drive
zync cache clear <email>   # pelo daemon (sabe o que está aberto); sem ele, direto no cache
```

Sem o daemon, os comandos que dependem dele dizem como iniciá-lo (`systemctl --user start zync`). Textos nos três idiomas, dos catálogos de `i18n/` (ADR 0012).

## Tray e janela (`zync-tray`)

Um processo por sessão (nome `org.zync.Tray1`; um segundo `zync-tray` pede `Show(rota)` ao primeiro e sai). Cliente do daemon: nunca toca em DB nem cache. Ver ADR 0012.

- `ksni::Tray` (tokio): ícones simbólicos `zync-idle`, `zync-syncing`, `zync-error`, `zync-paused` (`packaging/icons/hicolor/scalable/status/`, estáticos; o `IconThemePath` aponta sempre para a pasta `icons` onde estão instalados, para o painel não depender do cache de ícones do `plasmashell`); `ToolTip` com o resumo ("Sincronizado · há 2 min", "Sincronizando · 3 transferências", "1 erro · fulano@…", "Pausado"); menu: cabeçalho com o resumo, Abrir pasta ▸ (uma entrada por conta, `xdg-open`), Pausar sincronização/Retomar, Abrir o Zync, Atividade, Preferências, Sair do Zync (`Quit` no daemon, depois a bandeja). Clique no ícone mostra ou esconde a janela.
- Janela Slint (`crates/zync-tray/ui/`): uma tela por rota do protótipo (`login`, `onboarding`, `accounts`, `activity`, `offline`, `settings`), com `theme.slint` gerado dos tokens e os ícones extraídos do protótipo (`scripts/gen-theme.py`, `scripts/extract-icons.py`). Fechar só esconde.
- Dados: `client.rs` consulta o daemon a cada 1 s com a janela aberta e 4 s fechada, e na hora de um `StatusChanged`; segue `AccountAdded`, `ConflictDetected` e `ErrorRaised`. Sem o daemon, mostra as contas do `config.toml` como "zyncd parado".
- Preferências gravam com `SetConfig` (sem o daemon, direto no `config.toml`); tema `system` segue o `color-scheme` do xdg-desktop-portal.
- Autostart: `~/.config/autostart/zync-tray.desktop` com `--hidden` (criado/removido pelo switch "Iniciar com a sessão"); o daemon é systemd e, se não estiver rodando, sobe pela ativação D-Bus na primeira consulta da bandeja.
- Notificações (`org.freedesktop.Notifications`) para conflito e erro, se `notifications = true`.
- `.gdoc` e afins: `packaging/zync-mime.xml` (`application/vnd.google-apps.*`) e `packaging/zync-open.desktop` (`zync open %f`). Menu de aplicativos: `packaging/zync-tray.desktop`.
- Verificação visual: `zync-tray --demo` (dados do protótipo), `--snapshot <pasta>` (capturas com os nomes do protótipo) e `--capture <pasta>` (dados reais; não versionar).

## Idiomas (i18n)

Ver ADR 0007. Interface em pt-BR (fonte), en e es.

- Catálogos gettext em `i18n/` na raiz do workspace: `en.po` e `es.po`, com o texto pt-BR como `msgid` (o idioma-fonte não precisa de catálogo), sem `msgctxt`. `i18n/zync.pot` é extraído dos `.slint` e do Rust por `scripts/i18n.py update`; `scripts/i18n.py check` (no `check.sh`) falha com tradução faltando ou placeholders diferentes.
- Janela Slint: strings com `@tr("…")` (plurais com `@tr("…" | "…" % n)`), traduções embutidas no binário pelo `build.rs` (sem depender de `.mo` instalados no sistema), `DefaultTranslationContext::None`.
- Rust (`zync-tray` para o menu da bandeja, toasts e notificações; `zync-cli`): os mesmos catálogos, embutidos em `zync_core::catalog` (`tr(lang, "…")`, `tr_plural(lang, "…", "…", n)`, placeholders `{0}`, `{n}` ou nomeados).
- Seleção: `zync-core::i18n` resolve `config.language` (ou, em `"system"`, `LANGUAGE` › `LC_ALL` › `LC_MESSAGES` › `LANG`) para `pt-BR | en | es`; fallback `en`. A janela e a bandeja vivem no mesmo processo (`zync-tray`), então trocar o idioma em Preferências aplica na hora.
- Formatação: `zync-core::fmt` formata tamanhos, velocidades e horários por idioma (separador decimal, 12/24 h), sem ICU.
- O daemon não produz texto de UI: erros D-Bus e sinais levam códigos estáveis e parâmetros (ver `ErrorRaised`); CLI, janela e bandeja traduzem.
- Não traduzidos: nomes de pastas do mount (`My Drive`, `Shared drives`, `Shared with me`), logs, nomes D-Bus, dados do usuário.

## Segurança

- Tokens só no Secret Service ou arquivo 0600; nunca em logs.
- O listener OAuth escuta apenas em `127.0.0.1`, valida `state`, aceita uma única resposta e fecha.
- Nenhum `AllowOther` no mount; `default_permissions`.
- D-Bus na sessão do usuário (sem acesso de outros usuários).
- `files.delete` permanente só quando configurado explicitamente; padrão é lixeira.

## Pontos em aberto (resolver durante a implementação, registrar em ADR se mudar o desenho)

- Tamanho de `gdoc` em modo export antes do primeiro export (0 vs. estimado).
- `Shared with me` com escrita (v1 somente leitura).
- Cache de kernel `writeback` (desligado na v1; avaliar ganho em M7).
- Lixeira do KDE: resolvida na M4 com a opção (a), `.Trash-$UID` virtual e local na raiz (ADR 0010). Pastas `.Trash-*` que já existem dentro de `My Drive` (criadas por outros clientes) são dados do usuário e continuam visíveis.
- O worker de upload é sequencial por conta; paralelizar respeitando as dependências (M7).
- Atalhos de pasta que apontam para um ancestral: resolvido na M7, aparecem como arquivo vazio (ADR 0014).
- O ciclo de pins percorre toda a árvore pinada; para árvores com dezenas de milhares de arquivos, guardar o estado por pin (M7).
- Desempenho de leitura sequencial: na M7, conteúdo por HTTP/1.1 e readahead adaptativo em paralelo levaram a leitura pelo cache de ~6 para 35–48 MB/s (ADR 0014). O Drive leva ~1 s para começar cada resposta, e o teto observado ficou em ~55 MB/s.
- Listagem de pastas grandes: o Google gasta ~1,9 ms por item; uma pasta de 5.000 itens leva ~9–10 s em páginas sequenciais (460 itens por página pedindo `parents`). Propostas para depois da v1: `readdir` progressivo ou consultas paralelas por `createdTime` (ADR 0014).
- Estratégia para arquivos > limite do cache (ex.: 30 GB com limite 10 GB): v1 permite exceder temporariamente enquanto aberto; registrar aviso na UI.
