# 07 — Google Drive API v3: o que o Zync usa

Base: `https://www.googleapis.com/drive/v3`. Upload: `https://www.googleapis.com/upload/drive/v3`. Autorização: `Authorization: Bearer <access_token>`. Todas as chamadas levam `supportsAllDrives=true`.

## Endpoints

| Uso | Chamada | Parâmetros/campos |
|---|---|---|
| Conta e cota | `GET /about` | `fields=user(emailAddress,displayName,photoLink),storageQuota(limit,usage,usageInDrive,usageInDriveTrash)` |
| Listar pasta | `GET /files` | `q='<folderId>' in parents and trashed=false`, `pageSize=1000`, `pageToken`, `orderBy=createdTime`, `includeItemsFromAllDrives=true`, `fields=nextPageToken,files(FILE_FIELDS)`; para shared drive: `corpora=drive&driveId=<id>` |
| Compartilhados comigo | `GET /files` | `q=sharedWithMe=true and trashed=false` |
| Shared drives | `GET /drives` | `pageSize=100`, `fields=nextPageToken,drives(id,name,createdTime,capabilities(canAddChildren))` |
| Metadata de um arquivo | `GET /files/{id}` | `fields=FILE_FIELDS` |
| Download por trecho | `GET /files/{id}?alt=media` | header `Range: bytes=<start>-<end>` → `206 Partial Content`; `acknowledgeAbuse=true` só se o Google devolver `cannotDownloadAbusiveFile` |
| Export de Google Docs | `GET /files/{id}/export?mimeType=<mime>` | limite 10 MB; sem `Range` |
| Criar pasta | `POST /files` | body `{name, mimeType:"application/vnd.google-apps.folder", parents:[id]}` |
| Criar arquivo (resumable) | `POST /upload/drive/v3/files?uploadType=resumable` | body JSON `{name, parents, modifiedTime}`; headers `X-Upload-Content-Type`, `X-Upload-Content-Length`; resposta `Location: <session_uri>` |
| Atualizar conteúdo (resumable) | `PATCH /upload/drive/v3/files/{id}?uploadType=resumable` | idem; body JSON opcional `{modifiedTime}` |
| Renomear / mover / lixeira | `PATCH /files/{id}` | query `addParents=<id>&removeParents=<id>`; body `{name}` ou `{trashed:true}` ou `{modifiedTime}` |
| Apagar permanente | `DELETE /files/{id}` | só quando `delete_mode = "permanent"` |
| Cursor inicial de mudanças | `GET /changes/startPageToken` | → `startPageToken` |
| Mudanças | `GET /changes` | `pageToken`, `pageSize=1000`, `includeRemoved=true`, `includeItemsFromAllDrives=true`, `restrictToMyDrive=false`, `fields=nextPageToken,newStartPageToken,changes(changeType,removed,fileId,driveId,time,file(FILE_FIELDS))` |

`FILE_FIELDS` = `id,name,mimeType,size,modifiedTime,createdTime,md5Checksum,version,parents,trashed,driveId,shortcutDetails(targetId,targetMimeType),capabilities(canEdit,canDownload,canAddChildren),webViewLink`. `canEdit` (arquivos) e `canAddChildren` (pastas) decidem se o mount deixa escrever (`nodes.writable`).

## Resumable upload (protocolo)

1. Inicia a sessão (POST/PATCH acima). Guarda `session_uri` no payload da fila (vale ~1 semana).
2. Envia chunks com `PUT <session_uri>`, `Content-Length: <n>`, `Content-Range: bytes <start>-<end>/<total>`. Tamanho do chunk múltiplo de 256 KiB; o Zync usa 8 MiB. Último chunk pode ser menor.
3. Resposta `308 Resume Incomplete` com header `Range: bytes=0-<último>` → continuar do byte seguinte. `200`/`201` com o JSON do arquivo → concluído (salvar `id`, `md5Checksum`, `version`).
4. Para retomar após falha/restart: `PUT <session_uri>` com `Content-Length: 0` e `Content-Range: bytes */<total>` → `308` com `Range` diz até onde chegou; `404`/`410` → sessão expirada, reiniciar do zero.
5. `5xx` ou erro de rede: backoff e repetir a consulta do passo 4.

No Zync (`zync-core::drive::upload` e `sync::upload`, ADR 0010):
- O `fields=FILE_FIELDS` vai na abertura da sessão, para a resposta final trazer `md5Checksum` e `version`.
- Os `PUT` de pedaço usam um cliente HTTP sem redirecionamento, que devolve o `308`, e uma tentativa só por pedaço. Depois de uma falha, o worker consulta o passo 4 antes de reenviar.
- Arquivo vazio: um `PUT` sem corpo com `Content-Range: bytes */0`.

Para arquivos ≤ 5 MB pode-se usar `uploadType=multipart` em uma chamada, mas o Zync usa resumable para tudo (um caminho só, retomável).

## Changes: como aplicar

- `changes.list` devolve `changes[]` por ordem; cada item tem `fileId`, `removed` (apagado permanentemente ou perdeu acesso), e `file` com `trashed`, `parents`, `name`, `md5Checksum`, `version`.
- Guardar `newStartPageToken` só após processar a última página.
- Um arquivo movido aparece com `parents` novo; renomeado com `name` novo; editado com `md5Checksum`/`version` novos; apagado para a lixeira com `trashed=true`; apagado de vez com `removed=true`.
- Se `parents` do change não é conhecido localmente (pasta nunca listada), ignorar; a pasta será listada sob demanda.
- Mudanças feitas pelo próprio Zync também voltam pelo `changes.list`; comparar `version` com o que a fila gravou para não re-invalidar o cache.

## Google Docs: tipos e export

| `mimeType` no Drive | Atalho | Export (mime) | Extensão |
|---|---|---|---|
| `application/vnd.google-apps.document` | `.gdoc` | `application/vnd.openxmlformats-officedocument.wordprocessingml.document` | `.docx` |
| `application/vnd.google-apps.spreadsheet` | `.gsheet` | `application/vnd.openxmlformats-officedocument.spreadsheetml.sheet` | `.xlsx` |
| `application/vnd.google-apps.presentation` | `.gslides` | `application/vnd.openxmlformats-officedocument.presentationml.presentation` | `.pptx` |
| `application/vnd.google-apps.drawing` | `.gdraw` | `image/png` | `.png` |
| `application/vnd.google-apps.form` | `.gform` | (sem export; sempre atalho) | |
| `application/vnd.google-apps.folder` | pasta | | |
| `application/vnd.google-apps.shortcut` | resolve `shortcutDetails.targetId` | | |

Conteúdo do atalho `.gdoc` (JSON, igual ao cliente oficial):
```json
{"url": "https://docs.google.com/document/d/<id>/edit", "doc_id": "<id>", "email": "<conta>", "resource_id": "document:<id>"}
```
Use `webViewLink` quando disponível. `zync open arquivo.gdoc` lê `url` e chama `xdg-open`.

## Limites, erros e retry

- Cota padrão do projeto na casa de 12.000 consultas/min (ver no console; pode pedir aumento). Uploads: ~750 GB/dia por usuário; arquivo até 5 TB.
- Erros a repetir com backoff exponencial + jitter (0,5 s → 32 s, 6 tentativas): `429`, `403` com `errors[0].reason` em `userRateLimitExceeded`, `rateLimitExceeded`, `dailyLimitExceeded` (este com espera maior), `500`, `502`, `503`, `504`, timeouts e erros de conexão.
- `401` → renovar token uma vez e repetir; se falhar de novo → `needs_reauth`.
- `403 storageQuotaExceeded` → `EDQUOT` no FS e erro visível na UI; não repetir.
- `403 insufficientFilePermissions` → `EACCES`. `404 notFound` → `ENOENT` e remover o nó.
- `403 cannotDownloadAbusiveFile` → repetir com `acknowledgeAbuse=true` (apenas se o usuário for dono).

## Particularidades

- O Drive permite nomes repetidos na mesma pasta e nomes com `/`. Ver regras de nome em `02-arquitetura.md`.
- `size` e `md5Checksum` não existem para Google Docs (só para arquivos binários).
- `modifiedTime` pode ser definido pelo cliente no upload (`modifiedTime` no metadata) para preservar o mtime local.
- Shared drives: itens têm `driveId`; a lixeira é por drive; `changes.list` com `includeItemsFromAllDrives=true` cobre todos.
- "Shared with me" não tem pasta pai: listar por `sharedWithMe=true`; os itens podem ter `parents` ausente.
