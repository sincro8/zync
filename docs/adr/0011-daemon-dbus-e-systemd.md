# ADR 0011 — Daemon D-Bus, CLI sobre o daemon e unit do systemd

**Data:** 2026-11-08 · **Status:** aceita

## Contexto
Na M5 o `zyncd` passa a ser o centro: a CLI agora, e a bandeja e a janela na M6, falam com ele por D-Bus, e o systemd o sobe na sessão. A interface estava desenhada no `02-arquitetura.md`. Faltava decidir:
- o que "pausar" quer dizer num mount de stream;
- o que fazer com uma conta sem credenciais;
- onde roda o login;
- como remover uma conta sem perder dados;
- o que muda na hora ao trocar a configuração;
- como testar sem ocupar o nome do serviço na sessão do usuário.

## Decisão
- **Contrato compartilhado.** O contrato fica em `zync-core::dbus`, usado pelo daemon, pela CLI e pela futura bandeja:
  - nomes, estados (`idle`, `syncing`, `paused`, `offline`, `error`, `needs_reauth`) e os códigos de erro, de ação e de estado;
  - os erros dos métodos (`org.zync.Daemon1.Error.*`);
  - o proxy do cliente.

  O daemon não manda texto de interface: quem exibe traduz pelos códigos. As descrições dos erros são técnicas, em inglês.
- **Daemon como biblioteca.** O daemon é uma lib (`zync-daemon`) mais o binário `zyncd`, para o serviço ser testado de ponta a ponta. O teste usa um `dbus-daemon` privado, o Drive simulado, tokens em arquivo e um mount FUSE real. `ZYNC_DBUS_ADDRESS` aponta daemon e clientes para outro barramento, sem tocar no `org.zync.Daemon1` da sessão.
- **Pausar** para a sincronização em segundo plano (poller, pastas offline, fila de upload). O mount continua: a leitura sob demanda funciona, e as escritas entram na fila e sobem ao retomar. `paused` fica gravado na configuração; uma conta pausada sobe montada e pausada.
- **Conta sem credenciais** (cofre limpo ou refresh recusado) monta assim mesmo, com um provider que sempre pede novo login: o que está em cache continua legível e o estado é `needs_reauth`. Entrar de novo (`AddAccount` para a mesma conta) reinicia a conta com as credenciais novas; se ela estava saudável, só as credenciais do cofre são atualizadas, sem desmontar.
- **Login no daemon.** `AddAccount` abre o listener loopback no daemon e devolve a URL; o cliente abre o navegador. O fim chega por `AccountAdded` ou por `ErrorRaised` com e-mail vazio e código `login_*`. A conta nova monta na hora, sem reiniciar nada. Sem o daemon, `zync login` faz o login sozinho, como na M1.
- **Remover conta** apaga DB, cache, staging, tokens e a entrada no `config.toml`, depois de desmontar. Se ainda há alterações na fila, a remoção é recusada (`UnsyncedChanges`), para nada local se perder.
- **Configuração.** `SetConfig` recebe só as chaves que mudam, valida e grava.
  - Valem na hora: limite do cache, intervalo do poller e `delete_mode`.
  - O modo dos Google Docs vale na próxima subida, porque muda os nomes dos arquivos montados.
  - Idioma e tema são lidos por quem exibe.
- **Assinaturas** ajustadas à tabela original:
  - `Pin` devolve `b` (se não estava offline antes);
  - `ClearCache` devolve `(tt)` (liberado, mantido offline);
  - a ação `restored` entrou na lista de atividade.
- **Atividade e transferências** ficam em memória. A atividade guarda até 500 itens, que se perdem ao reiniciar. As transferências são uploads e downloads de pastas offline; leituras de arquivos abertos não aparecem, por serem muitas e curtas.
- **Instância única** por duas travas: `flock` em `$XDG_RUNTIME_DIR/zync/daemon.lock` e o nome no barramento pedido sem fila.
- **Unit do systemd** (`packaging/zync.service`):
  - `Type=dbus`, `BusName=org.zync.Daemon1`;
  - `PartOf`/`WantedBy=graphical-session.target`, e não `default.target`: o KWallet (Secret Service) e o navegador do login só existem na sessão gráfica;
  - `Restart=on-failure`;
  - `TimeoutStopSec=45`. Ao parar, o upload em andamento tem até 20 s, abaixo do timeout de 25 s das chamadas D-Bus; o que for cortado retoma.
- **Logs** vão para o stderr. No journal saem sem horário e sem cores; o daemon só confia no `JOURNAL_STREAM` se ele bater com o stderr.
- **CLI.**
  - `status`, `pause`, `resume`, `logout` e `open` de um item comum precisam do daemon, e dizem como iniciá-lo quando ele não está rodando.
  - `pin`, `unpin`, `cache clear` e `config` usam o daemon quando ele roda, e o banco ou o arquivo quando não.
  - `accounts` sem o daemon lista a configuração.
  - `open` de um `.gdoc` lê o JSON e abre a URL, sem depender do daemon.

## Consequências
- Um `zyncd` antigo, sem a trava, que esteja rodando à mão ocupa o ponto de montagem: antes de habilitar a unit é preciso pará-lo.
- A atividade recente se perde ao reiniciar o daemon. Guardar em disco fica para quando a janela da M6 mostrar que faz falta.
- Uma conta com erro permanente na fila (sem permissão, cota) aparece como `error` até um envio dar certo. Depois de reiniciar, o erro volta na próxima tentativa.
